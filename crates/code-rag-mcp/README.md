# code-rag-mcp

A local stdio MCP server for searching a repository, reading source around a hit and exploring its indexed call and dependency graphs. Search classifies the question and combines semantic, lexical and graph retrieval according to intent. The nine tools supply evidence for your MCP client to use in its answer. They work without a generation model or an API key. The embedder and reranker need model files on the machine.

## Install for Claude Code

1. Download the ZIP and matching `.sha256` for Windows x64, Linux x64 or Apple Silicon macOS. Extract the ZIP into a directory where the binary can stay. [GitHub Releases](https://github.com/paulxiep/code-rag/releases)
2. Edit `code-rag-mcp.config.yaml` beside the binary. Set `target_path` to the absolute path of an existing repository. For a parent folder containing several projects, point it at the parent and set `workspace: true`.

   ```yaml
   target_path: C:/Projects/my-repo
   workspace: false
   ```

3. Run the binary with no arguments. If the YAML file is missing, the first run writes a template beside the binary and exits. Edit it and run the binary again. A relative `target_path` uses the working directory where the process starts.
4. For Claude Code skill discovery, copy the installed `.claude/skills/code-rag.md` into `.claude/skills/code-rag/SKILL.md` inside the target repository, creating the `code-rag` directory first. Refresh that copy after installing an updated binary. Claude Code can then select the skill for repository questions, or you can invoke `/code-rag`. [Claude Code skill locations](https://code.claude.com/docs/en/skills#choose-where-skills-load)
5. Open Claude Code in the target directory. Check `/mcp` for the `code-rag` server and approve the project configuration if prompted. For a new, empty index, ask Claude to run `code_rag_reindex` with `{"mode":"full"}`. When it completes, ask a question such as “Where is the configuration loaded? Read the implementation before explaining it.” [Claude Code project-scoped MCP servers](https://code.claude.com/docs/en/mcp#project-scope)

Setup merges the `code-rag` server entry into `.mcp.json` with the **absolute path** to the executable and adds `.code-rag-mcp/` to `.gitignore`. Run setup again if you move the executable. To use a different MCP client, register that executable as a stdio server with the arguments below. Set its working directory to the target repository or supply absolute paths.

### Build from source

Install the workspace's pinned Rust toolchain and the Protocol Buffers compiler (`protoc`). From a source checkout, build the MCP crate. Move the resulting `target/release/code-rag-mcp` (`.exe` on Windows) to its installation directory before running setup. [Rust toolchain pin](../../rust-toolchain.toml) · [Release build](../../.github/workflows/release.yml)

```sh
cargo build --release -p code-rag-mcp
```

## Tool reference

Use the exact MCP names below and pass a JSON object with the named arguments. A trailing `?` in this table marks an optional argument. For example, call `code_rag_graph` with `{"identifier":"retrieve","direction":"callers"}`. Clients can display a server-qualified name such as `mcp__code-rag__code_rag_graph`. [Server tool definitions](src/main.rs) · [Bundled Claude Code skill](skills/code-rag.md)

| MCP tool | Arguments | What you get |
|---|---|---|
| `code_rag_search` | `query`, `intent?` | Ranked hit metadata and the chosen intent. Supply a nonempty query. The optional intent is `implementation`, `overview`, `relationship` or `comparison`. |
| `code_rag_overview` | `topic?` | Ranked hits using overview routing. Omit the topic for a general architecture search. |
| `code_rag_neighbors` | `chunk_id`, `window?` | Numbered source lines read from the checkout around a **code** chunk's indexed start line. Window defaults to 20 and is capped at 500. The default includes up to 10 lines on either side of the anchor. |
| `code_rag_graph` | `identifier`, `direction?` | Direct `callers`, `callees` or `both` (default). Each endpoint includes `chunk_id`, `identifier`, `file` and `resolution_tier`. |
| `code_rag_path` | `from`, `to` | Shortest indexed call chain and Mermaid diagram. Check `direction` because the server tries the reverse direction if it finds no forward path. If the endpoints resolve but neither direction connects, `found` is `false`. |
| `code_rag_communities` | `project?` | Detected dependency communities and `drift` against the directory layout. |
| `code_rag_central_nodes` | `project?`, `limit?` | Definitions ranked by weighted degree with their code IDs. Default 10 per project, clamped to 1–50. |
| `code_rag_cycles` | `project?` | File-level import and re-export cycles. Enumeration reports up to 50 cycles, each at most 12 files long. |
| `code_rag_reindex` | `mode?` | Ingest status, elapsed time, paths and log tails. `incremental` (default) indexes new and changed content. `full` clears and rebuilds project chunks. |

**Reading a search result.** Search and overview return JSON text with `intent` and `hits`. Each hit has `type`, `chunk_id`, `path`, `label`, `project`, `relevance` and `line`. Open the matching file in the returned project for its contents, or use `code_rag_neighbors` for a code hit. Folder and community paths point to places to explore. A file hit can lead to the declaration you need even when the ranked hits omit that declaration.

**Graph scope.** Both `code_rag_graph` and `code_rag_path` resolve exact identifiers among endpoints in the combined indexed call graph. Unknown or ambiguous names return an error. A tier 1 edge matched within the same file, tier 2 matched an import and tier 3 matched a name unique within the caller's project. Read the returned file to verify a call site. [Edge resolution](../code-rag-ingest/src/edge_resolution.rs)

The three tools accepting `project` use exact indexed project names and default to all projects. One selected project returns its object directly. Other project counts return an array under `projects`. An empty cycle response currently includes the word “acyclic.” It means the search found no cycle of up to 12 files in the indexed imports and re-exports. Longer cycles can still exist. [Topology responses](src/topology_tools.rs) · [Cycle bounds](../code-raptor/src/cycles.rs)

## Running the server and refreshing the index

The client starts the server **with arguments**, for example:

```sh
code-rag-mcp --repo-path . --db-path ./.code-rag-mcp/index.lance
```

| Server option | Effect |
|---|---|
| `--repo-path <PATH>` | Source checkout used by neighbors and reindex. Defaults to `.`. |
| `--db-path <PATH>` | LanceDB directory. Defaults to `./.code-rag-mcp/index.lance`. |
| `--workspace` | Reindex each top-level project under the source root. Default setup treats the target as one repository. |
| `--no-rerank` | Skip the cross-encoder at startup. Search still needs the embedder. |

The hidden `--model <NAME>` option is accepted for compatibility and has no effect on MCP queries. For a direct ingest from the target repository, use the installed binary's `ingest` subcommand:

```sh
code-rag-mcp ingest . --db-path ./.code-rag-mcp/index.lance --single-repo
```

The command examples assume the executable is on your shell's `PATH`. You can also invoke it by its path. For an umbrella directory, omit `--single-repo`. Use `--project-name <NAME>` to assign one explicit project name and `--full` to rebuild. The index reflects the last completed ingest. After edits, use `code_rag_reindex` with `{}` to refresh it, or read a recently changed file directly. A search with zero hits alone does not establish that the index is empty.

Ingest parses Rust, Python, Go, TypeScript/TSX and JavaScript/JSX. With the default database path, topology generation also writes `.code-rag-mcp/reports/architecture_<project>.md` and `.code-rag-mcp/viz/{graph_viz_<project>.json,topology_<project>.graphml}`. [Language registry](../code-rag-ingest/src/ingestion/languages/mod.rs) · [Topology output paths](../code-raptor/src/lib.rs)

## Startup and troubleshooting

- **Model download or startup failure.** Server startup initializes BGE-small-en-v1.5 (384-dimensional embeddings) and, by default, `cross-encoder/ms-marco-MiniLM-L-6-v2`. An uncached first start needs network access to obtain weights. For offline use, prepopulate the embedding model cache. For reranking, either cache its weights, pass `--no-rerank`, or set `CODE_RAG_RERANKER_DIR` in the server's environment. That directory accepts `model.onnx` or `onnx/model.onnx`, plus `tokenizer.json`, `config.json`, `special_tokens_map.json` and an optional `tokenizer_config.json`. [Embedder](../code-rag-store/src/embedder.rs) · [Reranker loader](../code-rag-store/src/reranker.rs)
- **Missing index or tables.** Use `code_rag_reindex` when the server is connected. If startup itself fails, inspect the client's server log, check that the configured index path is writable and run the direct ingest command above to initialize that path.
- **A source lookup fails.** `code_rag_neighbors` takes code IDs only. For a file or document hit, open its path under the indicated project. After files move, reindex to refresh the stored locations.

## License

[Apache-2.0](../../LICENSE).
