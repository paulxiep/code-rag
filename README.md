# Code RAG

Test it by asking questions about my portfolio at [paulxie.com/demos/code-rag/](https://paulxie.com/demos/code-rag/)

A RAG chatbot for questions about the code in this portfolio. It parses Rust, Python, TypeScript/JavaScript, and Go with tree-sitter, stores embeddings and a persistent call graph, and routes questions by intent. The chat shows the excerpts selected for each answer. Liquid LFM3-1.7B generates the answer on the visitor’s device.

- [Executive Summary](docs/executive_summary.md)
- [Technical Summary](docs/technical_summary.md)

## Use as MCP server with Claude Code

The retrieval brain ships as `code-rag-mcp`, a single-binary MCP server you can drop into any of your own repos to give Claude Code intent-routed retrieval, call-graph traversal, architecture overviews, and topology insight — emergent-module maps with folder-drift comparison, "read these first" rankings, dependency-cycle detection, and call-path tracing with Mermaid output (nine tools). No API keys, no cloud.

Install is three steps, no terminal commands once the exe is on disk:

1. **Download** the zip for your platform from the [GitHub Releases page](https://github.com/paulxiep/code-rag/releases) and extract it. You get one binary plus a `code-rag-mcp.config.yaml` template.
2. **Edit** the YAML — set `target_path` to your repo (or a parent folder with `workspace: true` for many sub-projects).
3. **Run** the exe (double-click works). It writes `.claude/skills/code-rag.md`, `.mcp.json`, and a `.gitignore` entry into your target dir, then exits.

Open Claude Code in the target directory and ask it to call `code_rag_reindex` with `mode: "full"` for the first ingest. For automatic skill discovery, copy the installed instructions to `.claude/skills/code-rag/SKILL.md`.

Full walkthrough: [crates/code-rag-mcp/README.md](crates/code-rag-mcp/README.md). Release process: [docs/release.md](docs/release.md).

## Usage

Place this repo alongside the projects you want to index:

```
any-parent-folder/
├── code-rag/          ← this repo
├── project-a/
├── project-b/
└── ...
```

Ingestion walks all sibling directories — each becomes a separate project. The parent folder name doesn't matter.

1. `docker compose -f docker-compose-ingest.yaml up --build`
2. `docker compose up --build`

Open the chat at [localhost:3000](http://localhost:3000). Both this UI and GitHub Pages render before starting Liquid LFM3-1.7B in a worker. You can submit a question while the model loads, inspect the retrieved sources as soon as they are ready, and follow prompt reading and generation progress. Browser generation needs WebGPU with `shader-f16`. The first load downloads about 1.43 GB and caches the verified assets when browser storage permits.

The server-backed UI gets its evidence through `POST /chat/prepare`. On Pages, BGE-small-en-v1.5 embeds the question and MS MARCO MiniLM reranks candidates for eligible intents. Each retrieval model tries WebGPU and can fall back to WASM. Source cards and recognized citations link to the indexed GitHub revision. For up to two retrieved paths, the demo can read excerpts from that revision. If the file read fails, the indexed evidence is still available.

Headless `POST /chat` runs Liquid’s CPU Q4 export in a Node.js worker, loaded on the first request and reused across requests. The chat image includes the dependencies. For a source checkout with Node.js 22 or newer, run `npm ci --prefix native-generation --ignore-scripts`. Set `LOCAL_MODEL_CACHE_DIR` to choose where to store native weights. To enable the MS MARCO reranker on the native chat server, set `ENABLE_RERANKER=true` in its environment.

The local UI, GitHub Pages and headless route use the provider selected in `crates/code-rag-ui/public/liquid/model.mjs`. Switching that selector to a provider with browser and Node adapters and rebuilding updates all three. MCP search returns retrieved evidence to the calling agent.

The `legacy-gemini` Cargo feature exposes the previous native adapter and browser Google sign-in components for integrations that call them explicitly. The shipped app uses local inference.

The Liquid browser trial used the eight built-in questions and the published portfolio index. [Read the stock answers and source checks](data/reports/liquid_pages_stock_questions.md).

To stop the chat container, run `docker compose down`. The index and model cache live in the bind-mounted `data/` and `cache/` directories.

## Development Roadmap

- [Development Log](development_log.md)
- [Development Plan](development_plan.md)
- [Project Vision](project-vision.md)

| Version | Date | Focus |
|---------|------|-------|
| **V0.1** | 2025-12-23 | MVP - Core engine |
| **V0.2** | 2026-01-01 | Docker deployment |
| **V0.3** | 2026-01-31 | Workspace restructuring |
| **V1.1** | 2026-02-04 | Schema foundation (UUID, content_hash, delete API) |
| **V1.2** | 2026-02-06 | LanguageHandler trait refactor |
| **V1.3** | 2026-02-06 | Incremental ingestion (SHA256, three-layer architecture) |
| **V1.4** | 2026-02-07 | TypeScript support (TSX grammar, JSDoc) |
| **V1.5** | 2026-02-07 | Docstring extraction (Rust, Python, TypeScript) |
| **V2.1** | 2026-02-07 | Inline call context (AST-based call extraction) |
| **V2.2** | 2026-02-08 | Intent classification + query routing (cosine similarity) |
| **V2.3** | 2026-02-08 | Retrieval traces (scored sources, cross-type ranking) |
| **Leptos Migration** | 2026-03-25 | WASM frontend (replace htmx/Askama with Leptos) |
| **GitHub Pages Demo** | 2026-03-25 | Shared engine crate + standalone WASM deployment |
| **V3.1** | 2026-04-02 | Retrieval test dataset (43 queries, 4 intent categories) |
| **V3.2** | 2026-04-02 | Recall measurement harness (recall@K, MRR, intent accuracy) |
| **V3.3** | 2026-04-03 | Baseline quality metrics (dual-run, per-intent breakdown) |
| **B1** | 2026-04-04 | Cross-encoder reranking (ms-marco-MiniLM-L-6-v2) |
| **B2** | 2026-04-04 | Hybrid BM25+semantic search infrastructure (disabled pending B3) |
| **B3** | 2026-04-05 | Declaration signatures + searchable_text + per-intent gating (recall@5 0.70→0.75) |
| **B4** | 2026-04-05 | Intent classifier 58%→74% (prototypes + k-NN + keyword pre-filter) |
| **B5** | 2026-04-06 | Dual-vector schema + per-intent ArmPolicy (bm25/rerank gating) |
| **C1** | 2026-04-09 | Graph RAG — call graph edges + 3-tier resolution + traversal (relationship 0.50→0.57) |
| **C2** | 2026-04-09 | Graph result protection — SOTA routing + soft reserve (relationship 0.57→0.60) |
| **C3** | 2026-04-09 | Comparison query decomposition — per-comparator RRF + project filter (comparison 0.62→0.65, aggregate 0.71→0.72) |
| **A1** | 2026-04-17 | Text module consolidation — single `code-rag-engine::text` for tokenize/IDF/BM25/searchable_text (WASM/native single source) |
| **A2** | 2026-04-17 | Folder-level embeddings — `FolderChunk` (5-line template, 118 chunks) shipped dark for A3 activation |
| **A3** | 2026-04-17 | Collapsed-tree routing — folder arm activated for Overview/Implementation/Comparison (comparison 0.31→0.67 +36pp) |
| **A4** | 2026-04-18 | File-level embeddings — `FileChunk` (4-line template, 247 chunks) + stratified relationship retrieval (`recall@pool` metric introduced) |
| **MCP** | 2026-04-24 | Claude Code MCP server (`code-rag-mcp`) — five tools (`search`, `graph`, `overview`, `neighbors`, `reindex`) on rmcp 1.5; bundled Skill; single-binary install (download → edit `code-rag-mcp.config.yaml` → run exe); subsumes `code-rag-ingest` via internal `ingest` subcommand; manually-triggered cross-platform release pipeline; agent-driven first ingest |
| **Caravan** | 2026-05-21 | [Caravan](https://github.com/paulxiep/caravan) adoption (B0p → M5). Four `#[wagon]` seams (`Embedder` / `Reranker` / `VectorReader` / `LlmClient`); `RigGeminiImpl` extracted to `code-rag-llm`; chat-side core (`AppState`, `retrieve`) extracted to `code-rag-core` (MCP no longer transitively depends on chat binary); four mix-and-match `caravan.yaml` targets (`dev-monolith` / `dev-split-light` / `dev-split-mixed` / `dev-split-heavy`) exercise per-seam independent dispatch. caravan-rpc 0.1.0 published to crates.io |
| **R0** | 2026-06-08 | Crate split — parser/ingester renamed `code-rag-ingest`; `code-raptor` reclaimed as the topology engine (Track R home) |
| **R1** | 2026-06-08 | RelationGraph + typed relation edges (`graph_edges`: imports/re_exports/contains/implements/extends/embeds/references/rationale_for) with per-language anchored resolution. Hardened 2026-08: project-scoped identifier index (graph never links projects) + documented per-language import matching |
| **R2** | 2026-06-10 | Emergent communities — deterministic Louvain (no RNG) + hub exclusion + cohesion scoring, persisted to additive `community_assignments` table; folder→file `contains` excluded from partition input by design |
| **R3** | 2026-06-10 | ClusterChunk summaries (template tier, `cluster_chunks` table, retrieval arm) — arm **gated OFF by measurement** (displaced code/folder chunks on Overview; machinery stays wired for a slot-protection/LLM-tier revisit) |
| **R4** | 2026-08-06 | Structural analytics + per-project architecture report — degree centrality (wasm-safe), Brandes edge-betweenness bridges, surprise ranking, import-cycle detection (Tarjan SCC + bounded canonical DFS), byte-deterministic markdown artifact |
| **R5** | 2026-08-10 | Track R capstone — emergent-vs-folder **drift** comparison (report section), interactive **topology view** in the demo (d3-force, click-a-node → chat query), **GraphML + viz JSON** exports, four MCP topology tools (`communities` / `central_nodes` / `cycles` / `path` with Mermaid call-flow) via revived `find_path` |
| **Local answers and source grounding** | 2026-12-03 | Browser chat runs Liquid on WebGPU. On GitHub Pages, retrieved file matches can supply source excerpts from the indexed Git revision and answers can link to those lines. See the [browser QC report](data/reports/liquid_pages_stock_questions.md). |

## Purpose

- To practice and demonstrate familiarity with
  - Rust
  - RAG
  - Chatbot Application
- To function as meta-project
  - To answer questions about sibling code repositories

## Tech Stack

- **Backend**: Rust + Axum
- **LLM**: Liquid LFM3-1.7B (browser WebGPU or native CPU)
- **Vector DB**: LanceDB
- **Retrieval models** use BGE-small-en-v1.5 for 384-dimensional embeddings and MS MARCO MiniLM-L-6-v2 for reranking. Native runs use FastEmbed and Pages uses Transformers.js.
- **Frontend**: Leptos (Rust WASM, CSR)
- **Deployment topology**: [Caravan](https://github.com/paulxiep/caravan) — one yaml flips per-seam dispatch (inproc / container / lambda) without source edits

---

## Deployment flexibility via Caravan

code-rag uses [Caravan](https://github.com/paulxiep/caravan) to place five application interfaces in-process or in separate services. The declared interfaces are `Embedder`, `Reranker`, `VectorReader`, `LlmClient`, and `IntentClassifier`. A target in `caravan.yaml` selects how calls reach each implementation.

```yaml
# caravan.yaml (excerpt)
targets:
  dev-monolith:           # all five interfaces in-process
    runtime: docker-compose
    entries: { code-rag-chat: container }

  dev-split-mixed:        # 2 seams flipped to separate compose services
    runtime: docker-compose
    entries: { code-rag-chat: container }
    seams:
      Embedder: container
      Reranker: container
      # VectorReader, LlmClient and IntentClassifier default to inproc
```

```bash
caravan compile --target=dev-split-mixed
docker compose \
  -f docker-compose.yaml \
  -f infra/dev-split-mixed/generated/docker-compose.override.generated.yaml \
  up
```

Caravan emits a Compose override that adds peer services for the selected interfaces and provides each service with its `CARAVAN_RPC_PEERS` table. Chat and its peers use the same image.

The native application wires Caravan in four places.

- `#[wagon]` on each seam trait (declares the wire surface, [crates/code-rag-store/src/seams.rs](crates/code-rag-store/src/seams.rs))
- `caravan_rpc::provide::<dyn I>(Arc::new(impl_))` at startup ([crates/code-rag-core/src/state.rs](crates/code-rag-core/src/state.rs))
- `caravan_rpc::client::<dyn I>().method(...)` at call sites
- `caravan_rpc::run_or_serve(user_main)` once in [src/main.rs](src/main.rs) so the same binary can detour into peer-server mode based on `CARAVAN_RPC_ROLE`

With `CARAVAN_RPC_PEERS` unset, clients use the locally registered implementations. The standalone Pages UI runs its own browser retrieval and generation adapters.

The four Compose targets are `dev-monolith`, `dev-split-light`, `dev-split-mixed`, and `dev-split-heavy`. Three more targets describe Fargate deployments. In `prod-mixed`, the intent classifier runs on Lambda. [Target definitions](caravan.yaml)

---

## Guiding Principles

> **"Vertical slices, retrieval quality, code understanding"**

| Principle | Meaning |
|-----------|---------|
| **Vertical** | Build working end-to-end first, then deepen |
| **Retrieval** | Quality of retrieved context determines answer quality |
| **Understanding** | Goal is semantic code understanding, not just text search |

## Architecture

| Crate | Single Responsibility |
|-------|----------------------|
| `code-rag-ingest` | Ingestion CLI — parsing, chunk extraction, data export |
| `code-raptor` | Topology engine (Track R) — derives architectural structure from persisted relation edges |
| `code-rag-engine` | Shared algorithms — intent, context, scoring (pure, no I/O) |
| `code-rag-store` | Storage seams + LanceDB-backed impls; fastembed Embedder + Reranker |
| `code-rag-llm` | Native answer provider adapter for the HTTP API and Caravan peers |
| `code-rag-core` | Chat-side core shared between the chat binary and the MCP server — `AppState`, `retrieve()`, `EngineError`, `SourceInfo`. Extracted at M5 to break `code-rag-mcp`'s transitive dep on `code-rag-chat` |
| `code-rag-types` | Shared types — no logic |
| `code-rag-chat` | Axum JSON API and static hosting for the compiled Leptos UI. Also ships the retrieval quality harness. |
| `code-rag-mcp` | MCP stdio server (single-binary release) — depends on `code-rag-core` directly, no chat-binary transitive |
| `code-rag-ui` | Leptos WASM SPA — chat interface (backend or standalone mode) |

## Current State

- BGE-small-en-v1.5 produces a 384-dimensional body embedding for each code declaration. The store can also hold a separately embedded declaration signature.
- Supports Rust, Python, TypeScript, and Go via tree-sitter AST parsing
- Docstrings extracted: `///` (Rust), `"""` (Python), `/** */` (TypeScript JSDoc), `//` (Go)
- Declaration signatures extracted: functions + structs/enums/traits/interfaces/classes
- **Hierarchy chunks (Track A)**: `FolderChunk` (1 per directory, 5-line template — folder/files+languages/key types/key functions/subfolders) and `FileChunk` (1 per source file, 4-line template — file/exports/imports/purpose). Built deterministically at ingest from existing CodeChunk metadata + C1 imports map — no LLM. Both render through pure `code-rag-engine::{folder,file}` functions, so server-embedded bytes and browser BM25 bytes are byte-identical
- **Persistent call graph (Graph RAG)** stores caller/callee edges in LanceDB. Targets resolve first in the same file, then through imports, then by a unique name within the project.
- **Typed relation topology (Track R)**: `graph_edges` table persists imports / re_exports / contains / implements / extends / embeds / references / rationale_for edges with per-language anchored resolution, project-scoped so the graph never links sibling projects (retrieval stays corpus-wide)
- **Emergent communities (Code Raptor)**: deterministic Louvain (fixed order, no RNG — identical partition every run) over calls ∪ imports ∪ type relations ∪ file-level containment, with hub exclusion + cohesion scoring; persisted per-chunk in `community_assignments`. Folder→file edges are deliberately excluded from the partition input so the emergent-vs-folder comparison is earned, not self-fulfilling
- **Architecture report + drift**: per-project byte-deterministic markdown artifact — "read these first" degree centrality, cross-community bridges (Brandes edge-betweenness) with relation provenance, surprising-connection ranking, import cycles (Tarjan SCC + bounded canonical DFS), and an **emergent-vs-folder drift** section (community purity vs directory layout — e.g. it flags the `vector_store.rs` monolith splitting into 15 communities)
- **Topology exports**: per-project `graph_viz_<project>.json` (browser artifact, capped 5000 nodes / 15 000 edges) + full-graph GraphML for Gephi/yEd — both byte-deterministic across runs
- **Test code exclusion at ingest** (3-level): directory `tests/`, filename `test_*.py` / `*.test.ts`, AST-walked `#[cfg(test)]` enclosing-mod detection (~24% chunk reduction)
- Query routing uses per-intent limits for code, folders, files, READMEs, crates, and module docs. A seventh type, community summaries, is stored with its retrieval limit set to zero.
- **Two-stage retrieval** combines code vector and BM25 results by reciprocal rank fusion, then applies the MS MARCO cross-encoder when enabled for the intent and runtime.
- **Per-intent search policy.** All four intents search body vectors and file summaries. Overview and relationship permit BM25. Overview, implementation and relationship permit reranking. Relationship skips folder summaries. Signature-vector and cluster-summary search are disabled for every intent.
- **Graph-augmented retrieval**: shared `code-rag-engine::graph` (`graph_augment`, `merge_graph_chunks`, `reserve_graph_slots`, `detect_direction`). Two protection paths: SOTA routing for explicit-direction queries ("what calls X / called by") partitions graph chunks **out** of the reranker entirely; soft reserve for ambiguous-direction over-retains the code arm by `+5` and rescues demoted graph chunks. The standalone UI applies the same protection rules
- **Comparison query decomposition** (`code-rag-engine::comparison`): regex extracts ≥2 comparators → per-comparator body-vec sub-searches (comparator name prepended to original query) → vote-based dominant-project filter → RRF fusion → max-of-natural rescoring so RRF outputs compete with non-code arms. Mirrored in WASM standalone
- **Shared text primitives** live in `code-rag-engine::text`, including tokenization, IDF, BM25, and `build_searchable_text`. Intent prototype texts live in `code-rag-engine::intent`.
- **Dual-vector schema**: nullable `signature_vector` column populated at ingest (shipped OFF after 8-config space sweep; column retained for future experiments)
- Intent classification uses weighted k-nearest-prototype voting (k=3) and a guarded keyword prefilter for comparisons. The B4 run reached 74% intent accuracy. [B4 report](data/reports/post_b4_final_f492b06.md)
- Chat shows the retrieved sources admitted to the answer prompt, with named declaration and file matches first. The MCP search and retrieval harness expose the ranked candidate set.
- The quality harness measures recall@K, recall@pool over all retrieved candidates, MRR, intent accuracy, and latency. The 97-query dataset includes 89 recall-scoreable queries in the August baseline.
- On the August 2026 six-project corpus with classifier routing, aggregate recall@5 was **0.60**, recall@10 **0.69**, recall@pool **0.72**, and intent accuracy **66%**. Per-intent recall@5 was 0.67 for overview, 0.61 for implementation, 0.47 for relationship, and 0.62 for comparison. Two project removals and a fix to cross-project graph resolution changed the corpus since the post-A4 run. [August baseline](data/reports/post_rationale_anchor_8064e31.md)
- Incremental ingestion reconciles changed, removed, and renamed source files. The code-chunk hash includes source content, the derivation version, signatures, and docstrings.
- Shared `code-rag-engine` crate: pure algorithms compile to native + wasm32
- On GitHub Pages the Topology tab shows each project’s communities, dependencies and call edges. Clicking a node sends Chat a question anchored to that project and chunk. Later typed questions search independently.

## Known Limitations

- **Granularity**: File and folder levels covered by Track A (`FileChunk`, `FolderChunk`). Repo-level summary considered and retired by measurement (existing READMEs + project-root FolderChunks already covered the 3 hero queries at recall@10=1.0)
- **Comparison short-identifier ceiling**: Two stubborn pre-C3 failures (`comp-retriever-generator`, `b4-comp-retriever-api`) remain — BGE-small produces noisy vectors for bare hyphenated identifiers (`retriever`, `generator`), and the C3 regex extracts comparators only from explicit "compare X and Y / X vs Y" phrasings. Gated on a future embedder upgrade (BGE-base / jina-code) or MMR fallback
- **Classifier accuracy depends on the intent.** In the August run, it identified 62% of implementation queries and 48% of relationship queries. [Per-intent results](data/reports/post_rationale_anchor_8064e31.md)

## Planned Features

See [project-vision.md](project-vision.md) and [development_plan.md](development_plan.md) for roadmap.

---

### Keywords

- **Language:** `Rust`
- **Architecture & Patterns:** `Layered Architecture (API/Store/Ingestion)` · `Trait-Based Abstraction (LanguageHandler)` · `Registry Pattern (OnceLock)` · `Three-Layer Pipeline (Parse→Reconcile→Orchestrate)` · `Router Pattern` · `Handler Pattern` · `Shared State (Arc)` · `Repository Pattern` · `DTO Pattern` · `Modular Design` · `Pipeline Pattern (Ingest→Embed→Store)` · `Visitor Pattern (WalkDir)` · `Error Propagation (thiserror)` · `Ephemeral Side-Channel Pattern` · `Declarative Routing Table` · `Scored Search API` · `ScoredChunk<T> (Generic Wrapper)` · `Retrieval Traces` · `Multi-Binary Crate (lib.rs extraction)` · `FlatChunk Centralization`
- **LLM & RAG:** `RAG (Retrieval-Augmented Generation)` · `Graph RAG` · `Call Graph Augmentation` · `Graph-Augmented Retrieval` · `SOTA Routing (Reranker Bypass)` · `Soft Reserve` · `Comparison Query Decomposition` · `Per-Comparator RRF Fusion` · `Sub-Query Expansion` · `Vote-Based Project Filter` · `Max-of-Natural Rescoring` · `LLM Integration` · `Liquid LFM3-1.7B` · `Semantic Search` · `Chatbot` · `Intent Classification (Cosine Similarity)` · `Prototype Query Embeddings` · `k-NN Prototype Voting` · `Keyword Pre-Filter (adversarial-guarded)` · `Intent-Aware Retrieval` · `Per-Intent Gating (ArmPolicy)` · `Two-Stage Retrieval` · `Cross-Encoder Reranking` · `Hybrid Search (BM25 + Dense)` · `RRF Fusion` · `Dual-Vector Schema` · `Declaration Signatures` · `searchable_text (IR field boosting)` · `camelCase Splitting (index-time)` · `Cross-Type Source Ranking` · `Distance-to-Relevance Scoring` · `Retrieval Transparency`
- **Quality & Evaluation:** `Recall@K` · `MRR (Mean Reciprocal Rank)` · `Intent Accuracy` · `Latency Percentiles (p50/p95)` · `Dual-Run Evaluation (Classifier vs Ground-Truth)` · `Per-Intent Breakdown` · `Declarative Test Dataset` · `Substring File Matching` · `Dataset Freeze Policy` · `Baseline Regression Tracking` · `Space Search (per-intent ArmPolicy sweep)` · `Adversarial Test Cases` · `Held-out Classifier Eval`
- **Vector Database:** `LanceDB` · `LanceDB FTS` · `Scalar-Only LanceDB Table (call_edges)` · `BM25` · `FastEmbed` · `BGE Embeddings` · `ms-marco-MiniLM-L-6-v2 (ONNX)`
- **Code Analysis:** `Tree-sitter` · `AST Parsing` · `Code Chunking` · `Docstring Extraction` · `JSDoc Parsing` · `Multi-Language (Rust, Python, TypeScript, Go)` · `Incremental Ingestion (SHA256)` · `Call Graph Extraction (AST-based)` · `Function Call Detection (Direct + Method)` · `Call Edge Resolution (3-tier)` · `Import-Based Symbol Resolution` · `Scoped Identifier Extraction` · `Test Code Exclusion (cfg(test) AST walk)`
- **Graph & Topology (Track R):** `Community Detection (Louvain)` · `Modularity Maximization` · `Cohesion Scoring` · `Edge Betweenness (Brandes)` · `Tarjan SCC` · `Dependency Cycle Detection` · `Emergent Architecture` · `Architecture Drift (Emergent vs Folder)` · `Typed Relation Edges` · `Degree Centrality` · `GraphML Export` · `Mermaid Call-Flow` · `Force-Directed Layout (d3-force)` · `Deterministic Graph Algorithms`
- **Web Framework:** `Axum` · `Leptos (WASM CSR)` · `Tower HTTP` · `CORS`
- **Async & Runtime:** `Tokio Runtime` · `Async Programming`
- **DevOps:** `Docker` · `Docker Compose` · `GitHub Pages (WASM)`
- **Rust Ecosystem:** `tracing` · `Error Handling (anyhow/thiserror)` · `Serde` · `clap (CLI)` · `chrono`
