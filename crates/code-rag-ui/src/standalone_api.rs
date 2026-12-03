//! Standalone API — runs engine in-browser instead of calling /chat endpoint.

use std::collections::{HashMap, HashSet};

use code_rag_engine::comparison::fuse_comparator_lists;
use code_rag_engine::config::{RerankConfig, fetch_limits};
use code_rag_engine::context;
use code_rag_engine::graph;
use code_rag_engine::intent::{
    self, ClassificationResult, IntentClassifier, QueryIntent, RoutingTable, arm_policy,
};
use code_rag_engine::retriever::{self, RerankText, RetrievalResult, ScoredChunk, sigmoid};

use crate::api::{PreparedChat, SourceInfo};
use crate::data::ChunkIndex;
use crate::embedder::embed_query;
use crate::reranker;
use crate::search;
use crate::source_links::SourceRevisions;

mod source_files;

/// Build IntentClassifier from pre-computed prototype embeddings in the index.
pub fn build_classifier(index: &ChunkIndex) -> IntentClassifier {
    let mut prototypes: HashMap<QueryIntent, Vec<Vec<f32>>> = HashMap::new();

    for (key, embeddings) in &index.intent_prototypes {
        let intent = match key.as_str() {
            "overview" => QueryIntent::Overview,
            "implementation" => QueryIntent::Implementation,
            "relationship" => QueryIntent::Relationship,
            "comparison" => QueryIntent::Comparison,
            _ => continue,
        };
        prototypes.insert(intent, embeddings.clone());
    }

    IntentClassifier::from_prototypes(prototypes)
}

/// Retrieve the evidence and assemble the prompt for the answer generator.
pub async fn prepare_chat(
    request: &crate::ChatInput,
    query_embedding: &[f32],
    index: &ChunkIndex,
    classifier: &IntentClassifier,
    revisions: &SourceRevisions,
) -> Result<PreparedChat, String> {
    let mut result = run_retrieval(&request.query, query_embedding, index, classifier).await;
    if let Some(anchor) = &request.anchor {
        anchor_chunk(&mut result, index, anchor);
    }
    let anchor = request
        .anchor
        .as_ref()
        .map(|a| (a.project.as_str(), a.chunk_id.as_str()));
    // This first pass scopes the result and identifies the evidence with room
    // in the prompt. Downloads use only paths belonging to these returned rows.
    let indexed = context::pack_answer_context(&request.query, &mut result, anchor);
    let texts = source_files::read(&request.query, &result, &indexed, anchor, revisions).await;
    let packed = if texts.is_empty() {
        indexed
    } else {
        context::pack_answer_context_with_files(&request.query, &mut result, anchor, &texts)
    };
    Ok(finish_answer(request, &result, packed))
}

#[cfg(test)]
fn prepare_answer(request: &crate::ChatInput, mut result: RetrievalResult) -> PreparedChat {
    let anchor = request
        .anchor
        .as_ref()
        .map(|a| (a.project.as_str(), a.chunk_id.as_str()));
    let packed = context::pack_answer_context(&request.query, &mut result, anchor);
    finish_answer(request, &result, packed)
}

fn finish_answer(
    request: &crate::ChatInput,
    result: &RetrievalResult,
    packed: context::PackedContext,
) -> PreparedChat {
    let anchor = request
        .anchor
        .as_ref()
        .map(|a| (a.project.as_str(), a.chunk_id.as_str()));
    let prompt = context::build_prompt(&request.query, &packed.text);
    let mut sources = build_source_list(result, &packed.exact_keys);
    sources.retain(|s| {
        packed
            .source_keys
            .contains(&(s.project.clone(), s.chunk_id.clone()))
    });
    for source in &mut sources {
        if let Some(lines) = packed
            .file_line_ranges
            .get(&(source.project.clone(), source.chunk_id.clone()))
        {
            source.visible_lines = lines.clone();
        }
    }
    if let Some((project, chunk_id)) = anchor
        && let Some(i) = sources
            .iter()
            .position(|s| s.project == project && s.chunk_id == chunk_id)
    {
        let mut clicked = sources.remove(i);
        clicked.exact = true;
        sources.insert(0, clicked);
    }
    let intent_str = format_intent(result.intent);

    PreparedChat {
        prompt,
        sources,
        intent: intent_str,
    }
}

/// Optional browser adapter for callers supplying their own Gemini credentials.
#[cfg(feature = "legacy-gemini")]
pub async fn send_chat_standalone(
    request: &crate::ChatInput,
    query_embedding: &[f32],
    index: &ChunkIndex,
    classifier: &IntentClassifier,
    auth: &crate::auth::AuthMethod,
) -> Result<crate::api::ChatResponse, String> {
    let revisions = SourceRevisions::load().await.unwrap_or_default();
    let prepared = prepare_chat(request, query_embedding, index, classifier, &revisions).await?;
    let answer = crate::gemini::generate(&prepared.prompt, auth).await?;
    Ok(crate::api::ChatResponse {
        answer,
        sources: prepared.sources,
        intent: prepared.intent,
    })
}

// --- Internal helpers ---

/// Relevance stamped on an anchored chunk: above the sigmoid range typical
/// reranked chunks land in, matching the C2 tier-score treatment of
/// graph-confirmed hits (the click IS structural confirmation).
const ANCHOR_RELEVANCE: f32 = 0.9;

/// R5: guarantee the topology-clicked chunk reaches the context. The click
/// carries the exact `chunk_id`, so no identifier resolution is involved —
/// generic names (`Player` in two projects) defeat resolution-based
/// augmentation, but the clicked definition is ground truth by construction.
fn anchor_chunk(result: &mut RetrievalResult, index: &ChunkIndex, anchor: &crate::GraphAnchor) {
    // Only a graph click scans the index. Match the project too: separately
    // ingested repos can contain identical chunk IDs at the same relative path.
    let matches = |project: &str, id: &str| project == anchor.project && id == anchor.chunk_id;
    if let Some(entry) = index
        .code_chunks
        .iter()
        .find(|e| matches(&e.chunk.project_name, &e.chunk.chunk_id))
    {
        result
            .code_chunks
            .retain(|sc| !matches(&sc.chunk.project_name, &sc.chunk.chunk_id));
        result.code_chunks.insert(
            0,
            ScoredChunk {
                chunk: entry.chunk.clone(),
                score: ANCHOR_RELEVANCE,
            },
        );
    } else if let Some(entry) = index
        .file_chunks
        .iter()
        .find(|e| matches(&e.chunk.project_name, &e.chunk.chunk_id))
    {
        scope_graph_file(result, &entry.chunk);
    }
}

/// The automatic file-summary question is about this exact indexed path.
fn scope_graph_file(result: &mut RetrievalResult, file: &code_rag_types::FileChunk) {
    let same_file =
        |project: &str, path: &str| project == file.project_name && path == file.file_path;
    result.file_chunks = vec![ScoredChunk {
        chunk: file.clone(),
        score: ANCHOR_RELEVANCE,
    }];
    result
        .code_chunks
        .retain(|s| same_file(&s.chunk.project_name, &s.chunk.file_path));
    result
        .readme_chunks
        .retain(|s| same_file(&s.chunk.project_name, &s.chunk.file_path));
    result
        .module_doc_chunks
        .retain(|s| same_file(&s.chunk.project_name, &s.chunk.file_path));
    result.crate_chunks.clear();
    result.folder_chunks.clear();
    result.cluster_chunks.clear();
}

async fn run_retrieval(
    query: &str,
    query_embedding: &[f32],
    index: &ChunkIndex,
    classifier: &IntentClassifier,
) -> RetrievalResult {
    let routing = RoutingTable::default();
    // Keyword pre-filter for unambiguous comparison cues (hard override).
    let classification = if let Some(pre) = intent::pre_classify_comparison(query) {
        ClassificationResult {
            intent: pre,
            confidence: 1.0,
            margin: 0.0,
        }
    } else {
        intent::classify(query_embedding, classifier)
    };
    let rerank_config = RerankConfig {
        enabled: true,
        ..Default::default()
    };

    // B5: per-intent arm policy + bundle capability checks.
    let policy = arm_policy(classification.intent);
    let should_rerank = policy.rerank;
    let use_hybrid = policy.bm25 && index.code_idf.is_some();
    let sig_vec_available = index
        .code_chunks
        .iter()
        .any(|c| c.signature_embedding.is_some());
    let use_sig_vec = policy.sig_vec && sig_vec_available;

    let final_config = intent::route(classification.intent, &routing);
    let search_config = if should_rerank {
        fetch_limits(&final_config, &rerank_config)
    } else {
        final_config.clone()
    };

    // C3: For Comparison intent with extractable comparators, run one search per
    // comparator (with the comparator name prepended to the original query) and
    // RRF-fuse the results so both halves of the comparison get representation in
    // the final top-K. Project enforcement: post-filter every comparator's
    // candidate list on the project_name of the original-query top-1 result, so
    // augmented sub-queries can never pull chunks from a sibling project (the
    // demo bundle is multi-project; cross-project comparisons are nonsense).
    // Falls through to the standard single-arm path when extraction fails.
    let comparison_fused: Option<Vec<(code_rag_types::CodeChunk, f32)>> = if classification.intent
        == QueryIntent::Comparison
    {
        let comparators = intent::extract_comparators(query);
        if comparators.len() >= 2 {
            // 1. Original-query search — establishes target project AND
            //    contributes its own ranking to the fused result.
            // SOTA NOTE: see server retriever for the empirical record on
            // bare-comparator + BM25 sub-searches. Both regressed on this
            // BGE-small + multi-project corpus; sticking with body-vec-only
            // sub-searches.
            let (original_hits, _) =
                search::search_code_arm(query, query_embedding, index, 12, false, false);
            // Vote-based project detection across the top-5 of the
            // original results: top-1 alone is too brittle when the query
            // matches a comparison-shaped function in an unrelated project.
            let target_project: Option<String> = {
                let mut counts: std::collections::HashMap<&str, usize> =
                    std::collections::HashMap::new();
                for (c, _) in original_hits.iter().take(5) {
                    *counts.entry(c.project_name.as_str()).or_insert(0) += 1;
                }
                counts
                    .into_iter()
                    .max_by_key(|(_, n)| *n)
                    .map(|(p, _)| p.to_string())
            };

            // 2. Per-comparator: await embed_query, then sync search.
            let mut lists: Vec<Vec<(code_rag_types::CodeChunk, f32)>> =
                Vec::with_capacity(comparators.len() + 1);
            for comp in &comparators {
                // Concatenated augmentation `{comparator} {original query}`
                // — bare comparators embed poorly with BGE-small. Keep
                // the full query as context and let the leading
                // comparator token steer the embedding.
                let sub_query = format!("{} {}", comp, query);
                let emb = match embed_query(&sub_query).await {
                    Ok(e) if !e.is_empty() => e,
                    _ => continue,
                };
                let (raw, _is_rel) =
                    search::search_code_arm(&sub_query, &emb, index, 12, false, false);
                let filtered: Vec<_> = raw
                    .into_iter()
                    .filter(|(c, _)| target_project.as_ref().is_none_or(|p| &c.project_name == p))
                    .take(8)
                    .collect();
                lists.push(filtered);
            }
            let original_filtered: Vec<_> = original_hits
                .into_iter()
                .filter(|(c, _)| target_project.as_ref().is_none_or(|p| &c.project_name == p))
                .take(8)
                .collect();
            lists.push(original_filtered);

            // Build a max-score lookup from the natural per-list scores,
            // then assign each fused survivor its best natural score so
            // the global flatten/sort across code+readme+crate+module_doc
            // remains score-comparable. RRF decides ordering; max-of-
            // natural keeps the magnitude in the same range as the
            // distance-converted non-code arms. See server retriever for
            // the full rationale.
            let mut max_score: std::collections::HashMap<String, f32> =
                std::collections::HashMap::new();
            for list in &lists {
                for (c, s) in list {
                    let entry = max_score.entry(c.chunk_id.clone()).or_insert(f32::MIN);
                    if *s > *entry {
                        *entry = *s;
                    }
                }
            }
            let fused = fuse_comparator_lists(lists, final_config.code_limit);
            let rescored: Vec<(code_rag_types::CodeChunk, f32)> = fused
                .into_iter()
                .map(|(c, _rrf)| {
                    let s = max_score.get(&c.chunk_id).copied().unwrap_or(0.5);
                    (c, s)
                })
                .collect();
            Some(rescored)
        } else {
            None
        }
    } else {
        None
    };

    let (code_raw, code_is_relevance) = if let Some(fused) = comparison_fused.as_ref() {
        // Synthetic rank-based scores (higher = better) — caller must use
        // `to_scored_relevance`, not the distance-converting `to_scored`.
        (fused.clone(), true)
    } else {
        search::search_code_arm(
            query,
            query_embedding,
            index,
            search_config.code_limit,
            use_hybrid,
            use_sig_vec,
        )
    };
    let non_code = if use_hybrid {
        search::hybrid_search_non_code(query, query_embedding, index, &search_config)
    } else {
        search::brute_force_non_code(query_embedding, index, &search_config)
    };
    let (readme_raw, crate_raw, module_doc_raw, folder_raw, file_raw, cluster_raw) = (
        non_code.readme,
        non_code.crates,
        non_code.module_docs,
        non_code.folders,
        non_code.files,
        non_code.clusters,
    );

    // Normalize all four arms to ScoredChunk. Code uses relevance or distance
    // based on whether fusion happened; non-code uses relevance (hybrid) or
    // distance (brute-force).
    let code_scored = if code_is_relevance {
        retriever::to_scored_relevance(code_raw)
    } else {
        retriever::to_scored(code_raw)
    };

    // C1: Graph augmentation for Relationship + Implementation intents.
    // C2: augment_with_graph_wasm returns (merged, graph_ids). graph_ids is
    // threaded to reserve_graph_slots post-rerank (Relationship only).
    let (code_scored, graph_ids) = if !index.call_edges.is_empty()
        && (classification.intent == QueryIntent::Relationship
            || classification.intent == QueryIntent::Implementation)
    {
        augment_with_graph_wasm(query, code_scored, index)
    } else {
        (code_scored, std::collections::HashSet::new())
    };

    let (
        readme_scored,
        crate_scored,
        module_doc_scored,
        folder_scored,
        file_scored,
        cluster_scored,
    ) = if use_hybrid {
        (
            retriever::to_scored_relevance(readme_raw),
            retriever::to_scored_relevance(crate_raw),
            retriever::to_scored_relevance(module_doc_raw),
            retriever::to_scored_relevance(folder_raw),
            retriever::to_scored_relevance(file_raw),
            retriever::to_scored_relevance(cluster_raw),
        )
    } else {
        (
            retriever::to_scored(readme_raw),
            retriever::to_scored(crate_raw),
            retriever::to_scored(module_doc_raw),
            retriever::to_scored(folder_raw),
            retriever::to_scored(file_raw),
            retriever::to_scored(cluster_raw),
        )
    };

    // C2: SOTA routing for explicit-direction queries. See the server path
    // (src/engine/retriever.rs) for the full rationale. Summary: when the
    // query has explicit "what calls X / called by / uses" keywords, we
    // partition graph-confirmed chunks OUT of the rerank pipeline entirely
    // and prepend them (sorted by tier score) to the reranked non-graph
    // chunks. The reranker never had authority over structural hits, so
    // they cannot be demoted. Matches Cody/LocAgent/GraphCoder routing.
    let direction = graph::detect_direction(query);
    let explicit_structural = !graph_ids.is_empty() && direction != graph::GraphDirection::Both;

    let (graph_reserved, code_for_rerank): (
        Vec<ScoredChunk<code_rag_types::CodeChunk>>,
        Vec<ScoredChunk<code_rag_types::CodeChunk>>,
    ) = if explicit_structural && should_rerank {
        let (mut g, c): (Vec<_>, Vec<_>) = code_scored
            .iter()
            .cloned()
            .partition(|sc| graph_ids.contains(&sc.chunk.chunk_id));
        g.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let max_graph_slots = final_config.code_limit.saturating_sub(1);
        g.truncate(max_graph_slots);
        (g, c)
    } else {
        (Vec::new(), code_scored.clone())
    };

    // Soft-reserve only applies when we're NOT routing (direction == Both).
    let soft_reserve_active = !explicit_structural
        && !graph_ids.is_empty()
        && (classification.intent == QueryIntent::Relationship
            || classification.intent == QueryIntent::Implementation);
    let code_keep_override = if soft_reserve_active {
        Some(final_config.code_limit + 5)
    } else {
        None
    };

    let mut result = if should_rerank {
        let bundle = RetrievalResult {
            code_chunks: code_for_rerank.clone(),
            readme_chunks: readme_scored.clone(),
            crate_chunks: crate_scored.clone(),
            module_doc_chunks: module_doc_scored.clone(),
            folder_chunks: folder_scored.clone(),
            file_chunks: file_scored.clone(),
            cluster_chunks: cluster_scored.clone(),
            intent: classification.intent,
        };
        match rerank_all(query, bundle, &final_config, code_keep_override).await {
            Ok(result) => result,
            Err(e) => {
                web_sys::console::warn_1(
                    &format!("Reranking failed, using search scores: {e}").into(),
                );
                // Fallback: re-run searches with the non-over-retrieved config.
                let (c_raw, c_is_rel) = search::search_code_arm(
                    query,
                    query_embedding,
                    index,
                    final_config.code_limit,
                    use_hybrid,
                    use_sig_vec,
                );
                let nc = if use_hybrid {
                    search::hybrid_search_non_code(query, query_embedding, index, &final_config)
                } else {
                    search::brute_force_non_code(query_embedding, index, &final_config)
                };
                let code_chunks = if c_is_rel {
                    retriever::to_scored_relevance(c_raw)
                } else {
                    retriever::to_scored(c_raw)
                };
                if use_hybrid {
                    RetrievalResult {
                        code_chunks,
                        readme_chunks: retriever::to_scored_relevance(nc.readme),
                        crate_chunks: retriever::to_scored_relevance(nc.crates),
                        module_doc_chunks: retriever::to_scored_relevance(nc.module_docs),
                        folder_chunks: retriever::to_scored_relevance(nc.folders),
                        file_chunks: retriever::to_scored_relevance(nc.files),
                        cluster_chunks: retriever::to_scored_relevance(nc.clusters),
                        intent: classification.intent,
                    }
                } else {
                    RetrievalResult {
                        code_chunks,
                        readme_chunks: retriever::to_scored(nc.readme),
                        crate_chunks: retriever::to_scored(nc.crates),
                        module_doc_chunks: retriever::to_scored(nc.module_docs),
                        folder_chunks: retriever::to_scored(nc.folders),
                        file_chunks: retriever::to_scored(nc.files),
                        cluster_chunks: retriever::to_scored(nc.clusters),
                        intent: classification.intent,
                    }
                }
            }
        }
    } else {
        RetrievalResult {
            code_chunks: code_scored,
            readme_chunks: readme_scored,
            crate_chunks: crate_scored,
            module_doc_chunks: module_doc_scored,
            folder_chunks: folder_scored,
            file_chunks: file_scored,
            cluster_chunks: cluster_scored,
            intent: classification.intent,
        }
    };

    // C2: stitch graph_reserved back in (explicit routing) or apply soft
    // reserve (ambiguous direction). Same logic as server path.
    if explicit_structural {
        let semantic_slots = final_config.code_limit.saturating_sub(graph_reserved.len());
        let mut combined: Vec<ScoredChunk<code_rag_types::CodeChunk>> = graph_reserved;
        combined.extend(
            std::mem::take(&mut result.code_chunks)
                .into_iter()
                .take(semantic_slots),
        );
        result.code_chunks = combined;
    } else if soft_reserve_active {
        let min_slots = if classification.intent == QueryIntent::Relationship {
            2
        } else {
            1
        };
        result.code_chunks = graph::reserve_graph_slots(
            std::mem::take(&mut result.code_chunks),
            &graph_ids,
            final_config.code_limit,
            min_slots,
        );
    }

    result
}

/// C1: Graph augmentation for Relationship intent (WASM path).
/// Uses the same shared `graph::graph_augment` and `graph::merge_graph_chunks` as the server.
///
/// Returns `(merged_chunks, graph_ids)` — identical contract to the server-side
/// `augment_with_graph`. `graph_ids` includes vector/graph collisions so that
/// `reserve_graph_slots` can protect them post-rerank (C2).
fn augment_with_graph_wasm(
    query: &str,
    code_scored: Vec<ScoredChunk<code_rag_types::CodeChunk>>,
    index: &ChunkIndex,
) -> (
    Vec<ScoredChunk<code_rag_types::CodeChunk>>,
    std::collections::HashSet<String>,
) {
    // Extract top-5 candidates
    let candidates: Vec<(String, String)> = code_scored
        .iter()
        .take(5)
        .map(|sc| (sc.chunk.chunk_id.clone(), sc.chunk.identifier.clone()))
        .collect();

    if candidates.is_empty() {
        return (code_scored, std::collections::HashSet::new());
    }

    // Build CallGraph from ExportEdge data + register identifiers from chunk index
    let mut call_graph = graph::CallGraph::from_edges(
        index
            .call_edges
            .iter()
            .map(|e| (e.caller.clone(), e.callee.clone())),
    );
    // Register identifier → chunk_id pairs from all code chunks that appear in edges
    call_graph.register_identifiers(
        index
            .code_chunks
            .iter()
            .map(|ec| (ec.chunk.identifier.clone(), ec.chunk.chunk_id.clone())),
    );

    // Run shared graph augmentation logic (same as server)
    let augment_result = match graph::graph_augment(query, &candidates, &call_graph) {
        Some(r) => r,
        None => return (code_scored, std::collections::HashSet::new()),
    };

    // Look up full chunks via chunk_id index (WASM-specific: in-memory lookup)
    let graph_scored: Vec<ScoredChunk<code_rag_types::CodeChunk>> = augment_result
        .resolved_chunk_ids
        .iter()
        .filter_map(|cid| {
            let idx = index.chunk_id_index.get(cid)?;
            let ec = index.code_chunks.get(*idx)?;
            // Find the tier for this edge
            let tier = index
                .call_edges
                .iter()
                .find(|e| e.caller == *cid || e.callee == *cid)
                .map(|e| e.tier)
                .unwrap_or(3);
            Some(ScoredChunk {
                chunk: ec.chunk.clone(),
                score: graph::tier_score(tier),
            })
        })
        .collect();

    // Merge using shared collision-safe logic (same as server)
    graph::merge_graph_chunks(code_scored, graph_scored)
}

async fn rerank_chunks<T: RerankText + Clone>(
    query: &str,
    chunks: Vec<ScoredChunk<T>>,
    limit: usize,
) -> Result<Vec<ScoredChunk<T>>, String> {
    if chunks.is_empty() {
        return Ok(chunks);
    }

    let documents: Vec<String> = chunks.iter().map(|sc| sc.chunk.rerank_text()).collect();
    let rerank_results = reranker::rerank(query, documents).await?;

    let mut reranked: Vec<ScoredChunk<T>> = rerank_results
        .into_iter()
        .filter_map(|(index, score)| {
            chunks.get(index).map(|original| ScoredChunk {
                chunk: original.chunk.clone(),
                score: sigmoid(score),
            })
        })
        .collect();

    reranked.truncate(limit);
    Ok(reranked)
}

async fn rerank_all(
    query: &str,
    bundle: RetrievalResult,
    config: &code_rag_engine::config::RetrievalConfig,
    code_keep_override: Option<usize>,
) -> Result<RetrievalResult, String> {
    let code_limit = code_keep_override.unwrap_or(config.code_limit);
    Ok(RetrievalResult {
        code_chunks: rerank_chunks(query, bundle.code_chunks, code_limit).await?,
        readme_chunks: rerank_chunks(query, bundle.readme_chunks, config.readme_limit).await?,
        crate_chunks: rerank_chunks(query, bundle.crate_chunks, config.crate_limit).await?,
        module_doc_chunks: rerank_chunks(query, bundle.module_doc_chunks, config.module_doc_limit)
            .await?,
        folder_chunks: rerank_chunks(query, bundle.folder_chunks, config.folder_limit).await?,
        file_chunks: rerank_chunks(query, bundle.file_chunks, config.file_limit).await?,
        // R3: standalone demo carries no cluster chunks yet (see above).
        cluster_chunks: rerank_chunks(query, bundle.cluster_chunks, config.cluster_limit).await?,
        intent: bundle.intent,
    })
}

fn format_intent(intent: QueryIntent) -> String {
    serde_json::to_string(&intent)
        .unwrap_or_else(|_| "\"unknown\"".to_string())
        .trim_matches('"')
        .to_string()
}

fn build_source_list(
    result: &RetrievalResult,
    exact_keys: &HashSet<(String, String)>,
) -> Vec<SourceInfo> {
    let mut sources: Vec<SourceInfo> = Vec::new();
    sources.extend(result.code_chunks.iter().map(|s| SourceInfo {
        visible_lines: Vec::new(),
        exact: false,
        chunk_type: "code".into(),
        chunk_id: s.chunk.chunk_id.clone(),
        path: s.chunk.file_path.clone(),
        label: s.chunk.identifier.clone(),
        project: s.chunk.project_name.clone(),
        relevance: s.score,
        relevance_pct: (s.score * 100.0).round() as u8,
        line: s.chunk.start_line,
    }));
    sources.extend(result.readme_chunks.iter().map(|s| SourceInfo {
        visible_lines: Vec::new(),
        exact: false,
        chunk_type: "readme".into(),
        chunk_id: s.chunk.chunk_id.clone(),
        path: s.chunk.file_path.clone(),
        label: s.chunk.project_name.clone(),
        project: s.chunk.project_name.clone(),
        relevance: s.score,
        relevance_pct: (s.score * 100.0).round() as u8,
        line: 0,
    }));
    sources.extend(result.crate_chunks.iter().map(|s| SourceInfo {
        visible_lines: Vec::new(),
        exact: false,
        chunk_type: "crate".into(),
        chunk_id: s.chunk.chunk_id.clone(),
        path: s.chunk.crate_path.clone(),
        label: s.chunk.crate_name.clone(),
        project: s.chunk.project_name.clone(),
        relevance: s.score,
        relevance_pct: (s.score * 100.0).round() as u8,
        line: 0,
    }));
    sources.extend(result.module_doc_chunks.iter().map(|s| SourceInfo {
        visible_lines: Vec::new(),
        exact: false,
        chunk_type: "module_doc".into(),
        chunk_id: s.chunk.chunk_id.clone(),
        path: s.chunk.file_path.clone(),
        label: s.chunk.module_name.clone(),
        project: s.chunk.project_name.clone(),
        relevance: s.score,
        relevance_pct: (s.score * 100.0).round() as u8,
        line: 0,
    }));
    sources.extend(result.folder_chunks.iter().map(|s| SourceInfo {
        visible_lines: Vec::new(),
        exact: false,
        chunk_type: "folder".into(),
        chunk_id: s.chunk.chunk_id.clone(),
        path: s.chunk.folder_path.clone(),
        // Label with just the basename for UI brevity; full path goes in `path`.
        label: basename(&s.chunk.folder_path),
        project: s.chunk.project_name.clone(),
        relevance: s.score,
        relevance_pct: (s.score * 100.0).round() as u8,
        line: 0,
    }));
    sources.extend(result.file_chunks.iter().map(|s| SourceInfo {
        visible_lines: Vec::new(),
        exact: false,
        chunk_type: "file".into(),
        chunk_id: s.chunk.chunk_id.clone(),
        path: s.chunk.file_path.clone(),
        label: basename(&s.chunk.file_path),
        project: s.chunk.project_name.clone(),
        relevance: s.score,
        relevance_pct: (s.score * 100.0).round() as u8,
        line: 0,
    }));
    sources.extend(result.cluster_chunks.iter().map(|s| SourceInfo {
        visible_lines: Vec::new(),
        exact: false,
        chunk_type: "cluster".into(),
        chunk_id: s.chunk.chunk_id.clone(),
        path: s.chunk.path.clone(),
        label: format!("cluster {}", s.chunk.cluster_id),
        project: s.chunk.project_name.clone(),
        relevance: s.score,
        relevance_pct: (s.score * 100.0).round() as u8,
        line: 0,
    }));

    sources.sort_by(|a, b| {
        b.relevance
            .partial_cmp(&a.relevance)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    for source in &mut sources {
        source.exact = exact_keys.contains(&(source.project.clone(), source.chunk_id.clone()));
    }
    sources.sort_by_key(|s| !s.exact);
    sources
}

fn basename(path: &str) -> String {
    path.rsplit('/')
        .find(|s| !s.is_empty())
        .unwrap_or(path)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn grounding_cannot_resurrect_a_source_outside_retrieval() {
        let chunk = |project: &str, symbol: &str, vector: f32| {
            json!({
                "project_name": project, "file_path": format!("{project}/items.py"),
                "chunk_id": symbol, "identifier": symbol, "node_type": "class_definition",
                "language": "python", "code_content": format!("class {symbol}: pass"),
                "start_line": 3, "docstring": null, "content_hash": "", "embedding_model_version": "",
                "embedding": [vector]
            })
        };
        let index: ChunkIndex = serde_json::from_value(json!({
            "code_chunks": [chunk("game", "Item", 1.0), chunk("game", "HiddenItem", 2.0), chunk("other", "Item", 0.0)],
            "readme_chunks": [], "crate_chunks": [], "module_doc_chunks": [],
            "intent_prototypes": {}, "projects": ["game","other"]
        }))
        .unwrap();
        let request = crate::ChatInput::typed("Explain the Item and HiddenItem classes in game");
        let result = RetrievalResult {
            code_chunks: [0, 2]
                .into_iter()
                .map(|i| ScoredChunk {
                    chunk: index.code_chunks[i].chunk.clone(),
                    score: 0.75,
                })
                .collect(),
            readme_chunks: vec![],
            crate_chunks: vec![],
            module_doc_chunks: vec![],
            folder_chunks: vec![],
            cluster_chunks: vec![],
            file_chunks: vec![],
            intent: QueryIntent::Implementation,
        };
        let prepared = prepare_answer(&request, result);
        assert!(!prepared.prompt.contains("class HiddenItem: pass"));
        assert!(prepared.prompt.contains("class Item: pass"));
        assert_eq!(prepared.sources.len(), 1);
        assert_eq!(prepared.sources[0].path, "game/items.py");
        assert!(prepared.sources[0].exact);
    }

    #[test]
    fn graph_file_anchor_is_exact_and_cannot_change_the_next_typed_retrieval() {
        // Both separately indexed projects contain the very same module.
        let file = |project| {
            json!({
                "file_path": "src/lib.rs", "project_name": project, "language": "rust",
                "exports": ["QueuePort", "Error", "Adapter"], "imports": [], "purpose": null, "summary_text": "Shared module.",
                "chunk_id": "same-file", "content_hash": "same", "embedding_model_version": "bge",
                "embedding": []
            })
        };
        let code = |project: &str, path: &str, label: &str, kind: &str, line: usize| {
            json!({
                "project_name": project, "file_path": path, "identifier": label, "node_type": kind,
                "language": "rust", "code_content": format!("{kind} {label} {{}}"),
                "chunk_id": format!("{label}-{line}"), "start_line": line,
                "content_hash": "", "embedding_model_version":"bge", "embedding": []
            })
        };
        let module = |path: &str, text: &str| {
            json!({
                "file_path":path, "project_name":"selected", "module_name":"lib", "doc_content":text,
                "chunk_id":path, "content_hash":"", "embedding_model_version":"bge", "embedding":[]
            })
        };
        let index: ChunkIndex = serde_json::from_value(json!({
            "code_chunks": [
                code("other", "src/lib.rs", "Foreign", "trait_item", 1),
                code("selected", "elsewhere/lib.rs", "Unrelated", "trait_item", 1),
                code("selected", "src/lib.rs", "internal", "function_item", 2),
                code("selected", "src/lib.rs", "QueuePort", "impl_item", 11),
                code("selected", "src/lib.rs", "Error", "enum_item", 3),
                code("selected", "src/lib.rs", "QueuePort", "trait_item", 9),
                code("selected", "src/lib.rs", "Adapter", "struct_item", 14)
            ], "readme_chunks": [], "crate_chunks": [], "module_doc_chunks": [
                module("elsewhere/lib.rs","A different module."), module("src/lib.rs","The selected module's own docs.")
            ],
            "file_chunks": [file("other"), file("selected")], "intent_prototypes": {},
            "projects": ["selected", "other"]
        }))
        .unwrap();
        let retrieved = || RetrievalResult {
            code_chunks: vec![],
            readme_chunks: vec![],
            crate_chunks: vec![],
            module_doc_chunks: vec![],
            folder_chunks: vec![],
            cluster_chunks: vec![],
            file_chunks: vec![ScoredChunk {
                chunk: index.file_chunks[0].chunk.clone(),
                score: 0.5,
            }],
            intent: QueryIntent::Overview,
        };
        let manual = || {
            prepare_answer(
                &crate::ChatInput::typed("What does the library do?"),
                retrieved(),
            )
        };
        let before = manual();
        let click = crate::ChatInput {
            query: "What is the role of `src/lib.rs` in the `selected` project?".into(),
            anchor: Some(crate::GraphAnchor {
                project: "selected".into(),
                chunk_id: "same-file".into(),
            }),
        };
        let mut click_result = retrieved();
        click_result.code_chunks.push(ScoredChunk {
            chunk: index.code_chunks[4].chunk.clone(),
            score: 0.71,
        });
        click_result.code_chunks.push(ScoredChunk {
            chunk: index.code_chunks[1].chunk.clone(),
            score: 0.95,
        });
        anchor_chunk(&mut click_result, &index, click.anchor.as_ref().unwrap());
        assert_eq!(
            click_result
                .code_chunks
                .iter()
                .map(|s| (s.chunk.identifier.as_str(), s.chunk.start_line))
                .collect::<Vec<_>>(),
            [("Error", 3)]
        );
        assert_eq!(click_result.code_chunks[0].score, 0.71);
        let clicked = prepare_answer(&click, click_result);
        let source = &clicked.sources[0];
        assert_eq!(
            (
                source.project.as_str(),
                source.path.as_str(),
                source.chunk_type.as_str()
            ),
            ("selected", "src/lib.rs", "file")
        );
        assert!(!clicked.prompt.contains("trait_item QueuePort {}"));
        assert!(!clicked.prompt.contains("The selected module's own docs."));
        assert!(
            !clicked.prompt.contains("A different module.")
                && !clicked.prompt.contains("Unrelated")
        );
        assert!(
            clicked
                .sources
                .iter()
                .any(|s| s.label == "Error" && s.line == 3)
        );
        let after = manual();
        assert_eq!(before.prompt, after.prompt);
        assert_eq!(after.sources.len(), 1);
        assert_eq!(after.sources[0].project, "other");
        assert_eq!(after.sources[0].path, "src/lib.rs");
        assert!(!after.prompt.contains("selected"));
    }
}
