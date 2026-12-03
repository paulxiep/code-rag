# Cutting a code-rag-mcp release

The Release workflow builds the retrieval and topology MCP server. GitHub Pages has its own deployment workflow and model assets. [Release workflow](../.github/workflows/release.yml) · [Pages workflow](../.github/workflows/gh-pages.yml)

## Prepare the release

1. Set the MCP crate version, update the corresponding entry in `Cargo.lock`, and record the changes in the development log. Push the release commit to the intended branch. [MCP manifest](../crates/code-rag-mcp/Cargo.toml) · [Development log](../development_log.md)
2. In GitHub Actions, select **Release → Run workflow** on the intended ref. Enter the version tag (for example `v0.1.0` for crate version `0.1.0`) and select **Create as draft**. The version input supplies the artifact names and release tag. Check the manifest and tag agree before dispatching.
3. Wait for all three builds and the release job. The release job attaches the archives and their `.sha256` files and includes the checksum values in its release notes. [Repository releases](https://github.com/paulxiep/code-rag/releases)

## Verify a draft

1. Download the archive for your platform and its `.sha256` file. Compare the archive's SHA-256 with the recorded value, then extract it to a persistent directory.
2. Edit `code-rag-mcp.config.yaml` next to the executable. Set `target_path` to a scratch checkout and use `workspace: true` for a parent directory containing several projects. Run the executable with no arguments. If the template was missing, the first run creates it for editing.
3. Inspect the target checkout. Setup merges a `code-rag` entry into `.mcp.json`, records the absolute executable path and index arguments, writes `.claude/skills/code-rag.md`, and adds `.code-rag-mcp/` to `.gitignore`. Rerun setup from the new location if the executable moves. [Setup implementation](../crates/code-rag-mcp/src/main.rs)
4. Open the target in an MCP client, verify the `code-rag` tools are available and explicitly invoke `code_rag_reindex` with `mode: "full"` for the first ingest. Then call `code_rag_overview` and `code_rag_search` and check results reference that checkout. Setup writes the guidance as a flat Markdown file. Claude Code's directory-based skill layout uses `.claude/skills/code-rag/SKILL.md`.
5. Publish the draft after the smoke tests pass.

## Artifacts and runtime dependencies

Each archive contains `code-rag-mcp` (or `.exe`), a setup YAML template, a generated `README.txt` and the repository license when present. The executable serves stdio requests, handles setup and includes the `ingest` subcommand. The bundled guidance is embedded at build time. [Guidance source](../crates/code-rag-mcp/skills/code-rag.md) · [License](../LICENSE)

| Platform | Release target |
| --- | --- |
| Linux x86-64 | `x86_64-unknown-linux-gnu` |
| macOS Apple silicon | `aarch64-apple-darwin` |
| Windows x86-64 | `x86_64-pc-windows-msvc` |

Retrieval model weights are fetched or loaded from cache separately. Serving initializes BGE-small-en-v1.5 and, by default, the MS MARCO MiniLM cross-encoder. For offline use, prepare the BGE cache and either provide the reranker with `CODE_RAG_RERANKER_DIR` or add `--no-rerank` to the server arguments. MCP returns evidence to its client and does not load the chat answer model. [Embedding adapter](../crates/code-rag-store/src/embedder.rs) · [Reranker](../crates/code-rag-store/src/reranker.rs)
