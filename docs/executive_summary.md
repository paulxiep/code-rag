# Portfolio RAG Chat — Executive Summary

## What It Is

CodeRAG answers questions about code repositories. It parses Rust, Python, TypeScript/TSX and Go, retrieves code and documentation from a searchable index, and generates answers with Liquid LFM3-1.7B. The portfolio demo runs in the browser. The native HTTP service and stdio MCP server support local repositories. [Architecture](../architecture.md)

## Why It Matters

- **Portfolio showcase**: Demonstrates Rust, RAG architecture, and chatbot development skills
- **Meta-project**: Can answer questions about itself and other portfolio projects
- **Code understanding**: Semantic search over function-level code chunks
- The MCP executable gives a coding agent local retrieval, architecture overviews, community maps, cycle detection and call-path tracing. [MCP release and setup](release.md)

## Key Features

- **Multi-language parsing**: Rust, Python, TypeScript, and Go via tree-sitter AST queries
- **Docstring extraction**: `///` (Rust), `"""` (Python), `/** */` (TypeScript JSDoc), `//` (Go) — enriches embeddings and LLM context
- Folder summaries describe directory structure. File summaries capture source paths, exports, imports and an inferred purpose. Ingestion constructs these records from code metadata and import edges. [Folder and file templates](../crates/code-rag-engine/src/)
- **Single text module (A1)**: `code-rag-engine::text` is the sole home for `tokenize`, `IdfTable`, BM25 kernel, `build_searchable_text`, `split_camel_case`, and intent prototype texts — compiles to native + wasm32. No more drift between server / store / raptor / UI
- **Persistent call graph (Graph RAG)**: LanceDB scalar-only `call_edges` table, 3-tier resolver (same-file → import-based → unique-global), graph traversal (callers/callees/path) augments retrieval at query time. AST scoped-identifier (`module::function()`) extraction added
- **Typed relation topology (Track R)**: `graph_edges` persists imports / re_exports / contains / implements / extends / embeds / references / rationale_for edges, resolved per-language with anchored rules and a project-scoped identifier index — the graph never links sibling projects while retrieval stays corpus-wide
- **Emergent communities (Code Raptor)**: deterministic Louvain (fixed iteration order, no RNG — identical partition and community ids on every run) over the relation topology, with utility-hub exclusion, oversized/low-cohesion re-splits, and per-community cohesion scores persisted in `community_assignments`. Folder→file containment is excluded from the partition input so the emergent structure can be honestly compared against the folder layout
- **Architecture report + drift**: one byte-deterministic markdown artifact per project — "read these first" centrality ranking, cross-community bridges with relation provenance, surprising-connection ranking, import-cycle detection (Tarjan SCC + bounded canonical DFS), and an emergent-vs-folder **drift** section (community purity vs directory layout)
- **Interactive topology view**: demo tab rendering each project's community graph with d3-force (community-colored, degree-sized, relation-dashed, theme-aware); clicking a node auto-submits a code-rag query about it
- **Topology exports**: per-project viz JSON (browser artifact, capped) + full-graph GraphML (opens in Gephi/yEd), byte-identical across runs
- Ingestion excludes test directories, language-specific test filenames and Rust items inside test-only modules.
- Intent classification combines prototype embeddings, nearest-neighbor voting and a keyword prefilter. The dated evaluation below reports classifier accuracy.
- A shared routing table assigns retrieval limits for overview, implementation, relationship and comparison questions. [Intent policy](../crates/code-rag-engine/src/intent.rs)
- **Two-stage retrieval**: Hybrid BM25 (on `searchable_text`) + dense vector search fused with RRF → cross-encoder reranking (`ms-marco-MiniLM-L-6-v2`, ONNX)
- **Per-intent `ArmPolicy`**: `{body_vec, sig_vec, bm25, rerank, folder_vec, file_vec}` gates per intent — single source of truth shared server + browser. Folder arm gated off for Relationship after empirical regression (folder chunks of X displaced consumers of X — stratified retrieval pattern: file arm stays on for Relationship import-graph queries)
- Graph-confirmed results can retain ranking slots for call-relationship questions. Native and browser adapters apply the routing policy. [Native retriever](../crates/code-rag-core/src/retriever.rs) · [Standalone retriever](../crates/code-rag-ui/src/standalone_api.rs)
- **Comparison query decomposition**: Regex extracts ≥2 comparators → per-comparator body-vec sub-searches (comparator name prepended to original query) → vote-based dominant-project filter → RRF fusion → max-of-natural score rescoring (so RRF outputs compete on equal terms with distance-converted non-code arms). Pure-Rust, wasm32-compatible (`code-rag-engine::comparison`)
- **Declaration signatures**: Functions + structs/enums/traits/interfaces/classes extracted at ingest; power `searchable_text` (identifier 2× boost + camelCase split + signature + docstring) as the FTS target
- **Dual-vector schema**: Nullable `signature_vector` column (shipped OFF after empirical space sweep; column retained)
- Chat source cards identify the rows packed for an answer. On Pages, citations resolve to the ingested repository revision and the displayed source lines.
- **Quality harness**: 87-query test dataset (79 recall-scoreable, +48 B4 held-out classifier cases) with automated recall@K, **`recall@pool`** (introduced in A4 — recall over every chunk reaching `build_context`, no top-k truncation), MRR, intent accuracy, and latency measurement — dual-run mode isolates classifier vs. retrieval quality
- **Multi-binary crate**: `src/lib.rs` extraction enables `code-rag-harness` second binary alongside the main server — shared library, independent entry points
- The retrieval harness flattens ranked results for evaluation. Chat source cards are restricted to evidence represented in the packed prompt.
- **Incremental ingestion**: SHA256 file hashing skips unchanged files for fast re-indexing
- The index supports code, README, crate, module documentation, folder, file and topology-cluster records. Cluster retrieval is gated by policy.
- **Trait-based language abstraction**: Add new languages by implementing `LanguageHandler` trait
- **Vector search**: LanceDB with FastEmbed (BGE-small-en-v1.5, 384 dimensions)
- Liquid LFM3-1.7B runs in a WebGPU worker in both web interfaces. Headless `POST /chat` uses its CPU export through a reusable Node worker. Google adapters remain behind the `legacy-gemini` feature.
- **Web UI**: Leptos WASM SPA (Rust compiled to WebAssembly)
- Pages serves a static application and index. The browser fetches model assets from Hugging Face and a CDN and can read bounded excerpts from retrieved files at a pinned GitHub revision. Users can submit a question while the answer model loads.
- **Shared engine**: `code-rag-engine` crate compiles to both native and wasm32
- The MCP server exposes nine tools for search, overview, graph traversal, neighbors, reindexing, communities, central nodes, cycles and paths. The installer writes an MCP configuration and guidance file. A fresh index can be populated explicitly with `code_rag_reindex` in full mode. [Release guide](release.md)

## Local chat

```bash
# 1. Ingest repositories
docker compose -f docker-compose-ingest.yaml up

# 2. Run query server
docker compose up
```

The Compose server exposes the chat interface on port 3000. Its UI uses `POST /chat/prepare` and the browser model; API clients can use `POST /chat` for CPU generation. [Local setup](../README.md)

## August 2026 retrieval benchmark on the six-project corpus

Measured with the composite per-intent `ArmPolicy`, hybrid + rerank, classifier routing (label `post_rationale_anchor`, commit 8064e31):

| Metric | Classifier |
|--------|:---------:|
| recall@5 (aggregate) | 0.60 |
| recall@10 (aggregate) | 0.69 |
| **recall@pool** (aggregate) | **0.72** |
| Intent accuracy (97-case held-out corpus) | 74% |

Per-intent recall@5 / @10 / @pool: overview 0.70/0.77/0.81, implementation 0.61/0.67/0.67, relationship 0.47/0.61/0.61, comparison 0.62/0.73/0.75.

**Corpus note — not comparable to the earlier post-A4 0.72@5**: two portfolio projects were purged (source repos deleted), the cross-project resolution leak was fixed (edges that once resolved into other projects inflated recall with wrong answers), and the corpus grew to include code-rag's own Track R code. The drop is a measurement-context change, not a quality regression — the leak fix itself moved per-intent numbers only within noise (comparison identical, others ±2–3pp), and the rest tracks months of corpus drift against a frozen test dataset.

The lifts came from the retrieval infrastructure: cross-encoder reranking (B1), hybrid BM25+dense with RRF (B2), signature-aware `searchable_text` (B3), and a tuned per-intent `ArmPolicy` (B5). B4 raised classifier accuracy 58%→74%, closing the classifier-vs-GT retrieval gap to ~2pp — classification is no longer the dominant bottleneck. Track C added Graph RAG (C1), graph result protection (C2), and comparison query decomposition (C3). Track A consolidated text primitives into one wasm-pure module (A1) and added the folder/file hierarchy arms (A2–A4; `recall@pool` introduced as the more faithful RAG-pipeline metric). Track R is retrieval-neutral by design — its one retrieval experiment (R3 cluster-summary arm) was measured, found net-negative, and gated OFF per the project's empirical-gating standard, with the machinery left wired for a revisit.

The browser answer trial evaluates generated answers and supporting sources separately from retrieval recall. [Stock questions and answer checks](../data/reports/liquid_pages_stock_questions.md)

## Workspace components

The workspace separates native I/O, shared algorithms, the browser UI and MCP tooling. [Workspace manifest](../Cargo.toml)

- `code-rag-ingest`: Ingestion CLI — trait-based language handlers (Rust, Python, TypeScript, Go), incremental ingestion, docstring + signature + call extraction, **3-tier call edge resolution** (project-scoped identifier index), **typed relation-edge extraction** (imports/type relations/containment/rationale), **3-level test code exclusion**, **folder + file chunk builders**, data export (incl. IDF tables + call edges + folder/file/cluster IDFs)
- `code-raptor`: **Topology engine (Track R)** — builds the relation topology from persisted edges, deterministic Louvain community detection + cohesion, ClusterChunk summaries, structural analytics (centrality / betweenness bridges / surprise ranking / import cycles / **emergent-vs-folder drift**), byte-deterministic architecture report + viz JSON + GraphML writers, `insights` facade backing the MCP topology tools
- `code-rag-engine`: Shared algorithms — intent classification (k-NN + pre-filter + comparator extraction), context building, scoring, N-ary `rrf_fuse`, `ArmPolicy`, **`graph` (`graph_augment`, `path_augment`, `merge_graph_chunks`, `reserve_graph_slots`, `detect_direction`, `RelationGraph`)**, **`centrality` (degree ranking, browser-identical)**, **`mermaid` (call-path flowcharts)**, **`comparison`**, **`text` (single-source tokenize/IDF/BM25/searchable_text — A1)**, **`folder` / `file` / `cluster` summary templates** (compiles to native + wasm32)
- `code-rag-store`: Embedder + VectorStore + Reranker — scored search API, hybrid BM25+vector search via LanceDB FTS, 7 vector tables + 3 scalar tables (`call_edges`, `graph_edges`, `community_assignments`), `VectorReader`/`VectorWriter` Caravan seams incl. topology reads
- `code-rag-types`: Shared types — deterministic chunk/edge IDs, content hashes, **`CallEdge` + `GraphEdge` (typed relations) + `CommunityAssignment` + `ClusterChunk`**, **`FolderChunk` + `FileChunk`**
- `code-rag-core` / `code-rag-llm`: chat-side core (`AppState`, `retrieve`) and LLM-provider impls, extracted at Caravan M5
- `code-rag-chat`: Query API — retrieval (graph augmentation + comparison decomposition pre-branch + folder/file arms), LLM, quality harness (with **`recall@pool` metric**), serves WASM UI
- `code-rag-mcp`: MCP stdio server — nine tools (five retrieval + four topology), bundled Claude Code skill, single-binary release
- `code-rag-ui`: Leptos WASM SPA — chat + **topology tabs**; standalone mode runs the full RAG pipeline in-browser and renders each project's community graph (d3-force, click-a-node → query); back-compat with older `index.json` bundles via `#[serde(default)]`

## Technology

- **Language**: Rust
- **Web Framework**: Axum 0.8
- **Answer model** — Liquid LFM3-1.7B, Q4F16 WebGPU and Q4 native CPU. [Provider](../crates/code-rag-ui/public/liquid/liquid.mjs)
- **Vector Database**: LanceDB
- **Embeddings**: FastEmbed (BGE-small-en-v1.5)
- **Code Parsing**: tree-sitter (Rust, Python, TypeScript/TSX, Go)
- **Frontend**: Leptos 0.8 (Rust WASM, CSR)
- **Distribution** — Docker Compose, static GitHub Pages, MCP release archives and Caravan deployment descriptors.
