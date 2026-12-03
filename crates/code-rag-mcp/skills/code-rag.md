---
name: code-rag
description: Search this repository with the code-rag MCP server for implementation questions, callers, call paths, architecture, dependency communities and cycles. Read the retrieved files to verify answers.
---

# Use code-rag to investigate a repository

Use the MCP tools for conceptual searches and structural questions. Use exact text search for a known identifier, error string or import, and read the current checkout when the question concerns a recent edit. The index reflects the last completed ingest.

## Find evidence and read it

1. For “How does this work?”, call `code_rag_search` with a nonempty `query`. You can supply `intent` as `implementation`, `overview`, `relationship` or `comparison` to override automatic classification. Use `code_rag_overview` with an optional `topic` for a project tour.
2. Search and overview return ranked metadata, including `project`, `path`, `type` and `chunk_id`. Read the relevant file in that project. A file hit can contain the requested class or function even if search returned no separate declaration hit. For directory or community hits, locate a concrete source file first.
3. For a `code` hit, call `code_rag_neighbors` with its `chunk_id` to read numbered source around the indexed start line. The optional `window` defaults to 20 (up to ten lines on each side) and is capped at 500. If the excerpt ends before the governing condition or return, read more of the file. Cite the lines you actually checked. When evidence is insufficient, say what you searched and what remains unresolved.

For example, to investigate “How does the cache key change after a file edit?”, call `code_rag_search` with `{"query":"cache key after a file edit","intent":"implementation"}`. Open the returned cache implementation and check which inputs the key uses before answering.

## Follow calls and dependencies

| Question | Tool and arguments | How to interpret the result |
|---|---|---|
| Who calls this function? What does it call? | `code_rag_graph`, e.g. `{"identifier":"retrieve","direction":"callers"}` | `direction` accepts `callers`, `callees` or `both` (default). An endpoint includes its file and code ID. Verify the call in the file when reporting a call site. |
| How does a call get from one function to another? | `code_rag_path` with `from` and `to` identifiers | Inspect `direction`, `steps` and the Mermaid diagram. The server tries the requested direction first, then the reverse. `found: false` means neither chain was found among indexed calls. |
| What subsystems emerge from the dependencies? | `code_rag_communities` with optional `project` | Read the communities and the `drift` comparison with the folder layout. |
| Which definitions should I read first? | `code_rag_central_nodes` with optional `project` and `limit` | Rank is weighted degree. Default 10, range 1–50 per project. Open a returned definition using its code ID. |
| Which files form circular dependencies? | `code_rag_cycles` with optional `project` | Reports up to 50 file-level import/re-export cycles of length up to 12. Interpret its empty-result note within those bounds. |

Graph and path lookups require identifiers that resolve to a single endpoint in the indexed call graph across all projects. If an identifier is missing or ambiguous, use exact text search in the relevant project's files. For the three project-scoped topology tools, use the exact indexed project name or omit `project` for all.

## Keep the index current

For a new checkout or a batch of edits that affects the question, call `code_rag_reindex` with `{}`. This ingests incrementally by default. Use `{"mode":"full"}` when a full project rebuild is intended. A single empty result can also mean the query found no relevant hits. Check the project, spelling and source before deciding to rebuild.

The MCP tool names above are the registered names. An MCP client may qualify them with its server name. In Claude Code, `/code-rag` invokes this skill once it is installed in the standard skill directory.
