use std::collections::{HashMap, HashSet};

use code_rag_engine::{context::PackedContext, file::module_name_of, retriever::RetrievalResult};
use wasm_bindgen::prelude::*;

use crate::source_links::SourceRevisions;

#[wasm_bindgen(module = "/static/read-source.mjs")]
extern "C" {
    #[wasm_bindgen(catch, js_name = readRetrievedFiles)]
    async fn read_retrieved_files(urls: js_sys::Array) -> Result<JsValue, JsValue>;
}

fn candidates<'a>(
    query: &str,
    result: &'a RetrievalResult,
    packed: &PackedContext,
    anchor: Option<(&str, &str)>,
) -> Vec<(&'a str, &'a str, &'a str)> {
    let words: HashSet<_> = query
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|term| !term.is_empty())
        .map(str::to_lowercase)
        .collect();
    let named_path = |path: &str| {
        let stem = module_name_of(path).to_lowercase();
        words.contains(&stem)
            || stem
                .strip_suffix('s')
                .is_some_and(|singular| words.contains(singular))
    };
    let mut rows = Vec::new();
    for row in &result.file_chunks {
        let f = &row.chunk;
        let key = (f.project_name.clone(), f.chunk_id.clone());
        let project = f.project_name.as_str();
        let id = f.chunk_id.as_str();
        let priority = if anchor == Some((project, id)) {
            0
        } else if packed.exact_keys.contains(&key) || named_path(&f.file_path) {
            1
        } else if packed.source_keys.contains(&key) {
            2
        } else {
            3
        };
        rows.push((priority, project, id, f.file_path.as_str()));
    }
    for row in &result.code_chunks {
        let c = &row.chunk;
        let key = (c.project_name.clone(), c.chunk_id.clone());
        let project = c.project_name.as_str();
        let id = c.chunk_id.as_str();
        let anchored = anchor == Some((project, id));
        // A named source path can also arrive as a retrieved code excerpt.
        // Prefer its file row when both are present. Keep the actual chunk identity.
        if anchored
            || packed.source_keys.contains(&key)
                && (named_path(&c.file_path) || packed.exact_keys.contains(&key))
        {
            let priority = if anchored { 0 } else { 1 };
            if let Some(i) = result.file_chunks.iter().position(|f| {
                f.chunk.project_name == c.project_name && f.chunk.file_path == c.file_path
            }) {
                rows[i].0 = rows[i].0.min(priority);
            } else {
                rows.push((priority, project, id, c.file_path.as_str()));
            }
        }
    }
    rows.sort_by_key(|(priority, ..)| *priority);
    let mut paths = HashSet::new();
    rows.into_iter()
        .filter_map(|(_, project, id, path)| {
            paths.insert((project, path)).then_some((project, id, path))
        })
        .collect()
}

pub(super) async fn read(
    query: &str,
    result: &RetrievalResult,
    packed: &PackedContext,
    anchor: Option<(&str, &str)>,
    revisions: &SourceRevisions,
) -> HashMap<(String, String), String> {
    let requests: Vec<_> = candidates(query, result, packed, anchor)
        .into_iter()
        .filter_map(|(project, id, path)| {
            Some((
                (project.to_owned(), id.to_owned()),
                revisions.raw_file(project, path)?,
            ))
        })
        .take(2)
        .collect();
    if requests.is_empty() {
        return HashMap::new();
    }
    let urls = requests
        .iter()
        .map(|(_, url)| JsValue::from_str(url))
        .collect();
    let Ok(texts) = read_retrieved_files(urls).await else {
        return HashMap::new();
    };
    requests
        .into_iter()
        .zip(js_sys::Array::from(&texts).iter())
        .filter_map(|((key, _), text)| Some((key, text.as_string()?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use code_rag_engine::{context, intent::QueryIntent, retriever::ScoredChunk};
    use serde_json::json;

    fn file(project: &str, id: &str, path: &str) -> ScoredChunk<code_rag_types::FileChunk> {
        ScoredChunk {
            score: 0.8,
            chunk: serde_json::from_value(json!({
                "project_name": project, "chunk_id": id, "file_path": path, "language": "python",
                "exports": [], "imports": [], "purpose": null, "summary_text": "A retrieved module",
                "content_hash": "", "embedding_model_version": ""
            }))
            .unwrap(),
        }
    }

    #[test]
    fn reads_only_scoped_paths_and_keeps_the_actual_code_or_file_key() {
        let query = "Explain Effect and Element in game";
        let mut result =
            RetrievalResult {
                code_chunks: vec![ScoredChunk { score: 0.9, chunk: serde_json::from_value(json!({
                "project_name": "game", "file_path": "src/effects.py", "chunk_id": "apply",
                "identifier": "apply", "language": "python", "node_type": "function_definition",
                "code_content": "def apply(): pass", "start_line": 113, "docstring": null,
                "content_hash": "", "embedding_model_version": ""
            })).unwrap() }],
                file_chunks: vec![
                    file("other", "same", "src/elements.py"),
                    file("game", "unrelated", "src/reader.py"),
                    file("game", "same", "src/elements.py"),
                ],
                readme_chunks: vec![],
                crate_chunks: vec![],
                folder_chunks: vec![],
                module_doc_chunks: vec![],
                cluster_chunks: vec![],
                intent: QueryIntent::Implementation,
            };
        let packed = context::pack_answer_context(query, &mut result, None);
        let picks = candidates(query, &result, &packed, None);
        assert_eq!(
            &picks[..2],
            &[
                ("game", "same", "src/elements.py"),
                ("game", "apply", "src/effects.py")
            ]
        );
        assert!(picks.iter().all(|p| p.0 == "game"));
        result
            .file_chunks
            .push(file("game", "effects-module", "src/effects.py"));
        let packed = context::pack_answer_context(query, &mut result, None);
        let picks = candidates(query, &result, &packed, None);
        assert_eq!(
            picks
                .iter()
                .filter(|p| p.2 == "src/effects.py")
                .copied()
                .collect::<Vec<_>>(),
            [("game", "effects-module", "src/effects.py")]
        );
    }
}
