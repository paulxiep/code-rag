use super::retriever::{RetrievalResult, ScoredChunk};
use code_rag_types::{
    ClusterChunk, CodeChunk, CrateChunk, FileChunk, FolderChunk, ModuleDocChunk, ReadmeChunk,
};

/// System prompt - instructs the LLM how to behave
pub const SYSTEM_PROMPT: &str = r#"You are a helpful assistant answering questions about a developer's portfolio of coding projects.

Guidelines:
- Use the provided code snippets and documentation to give accurate, specific answers
- Reference project names, file paths, and function names when relevant
- If the context doesn't contain enough information, say so honestly
- Be concise but thorough
- When explaining code, focus on what it does and why, not line-by-line narration"#;

// Bound retrieved input before tokenization so a large file cannot consume the
// local model's entire context. The question and system prompt are added later.
const MAX_EVIDENCE_BYTES: usize = 12_000;

/// Format retrieved chunks into context for the LLM
pub fn build_context(result: &RetrievalResult) -> String {
    let mut sections = Vec::new();

    // Crate overview (architecture-level context)
    if !result.crate_chunks.is_empty() {
        sections.push(format_crate_section(&result.crate_chunks));
    }

    // A2: folder summaries — top-down hierarchical context just under
    // crates, above module-doc/code. Empty when folder_limit=0 (A2 default).
    if !result.folder_chunks.is_empty() {
        sections.push(format_folder_section(&result.folder_chunks));
    }

    // R3: emergent-cluster summaries — subsystem granularity, between folder
    // and file in the coarse→fine ordering. Empty when the cluster arm is
    // gated off (cluster_limit=0, the R3 default), but whenever the arm
    // retrieves, its summaries must reach the prompt like every other type.
    if !result.cluster_chunks.is_empty() {
        sections.push(format_cluster_section(&result.cluster_chunks));
    }

    // A4: file-level summaries — between folder and module_doc to preserve
    // coarse→fine hierarchy ordering. Empty when file_limit=0.
    if !result.file_chunks.is_empty() {
        sections.push(format_file_section(&result.file_chunks));
    }

    // Module documentation (crate-level docs)
    if !result.module_doc_chunks.is_empty() {
        sections.push(format_module_doc_section(&result.module_doc_chunks));
    }

    // Code chunks
    if !result.code_chunks.is_empty() {
        sections.push(format_code_section(&result.code_chunks));
    }

    // README chunks
    if !result.readme_chunks.is_empty() {
        sections.push(format_readme_section(&result.readme_chunks));
    }

    if sections.is_empty() {
        return "No relevant code or documentation found.".into();
    }

    // Preserve each retrieved evidence type. Short sections lend unused space
    // to longer ones, without changing the ordering of any retrieval results.
    let mut lengths: Vec<_> = sections.iter().map(String::len).collect();
    lengths.sort_unstable();
    let mut remaining = MAX_EVIDENCE_BYTES - 2 * (sections.len() - 1);
    for (i, length) in lengths.into_iter().enumerate() {
        let cap = remaining / (sections.len() - i);
        if length > cap {
            for section in &mut sections {
                section.truncate(section.floor_char_boundary(cap));
            }
            break;
        }
        remaining -= length;
    }
    sections.join("\n\n")
}

fn format_code_section(chunks: &[ScoredChunk<CodeChunk>]) -> String {
    let mut out = String::from("## Relevant Code\n");

    for scored in chunks {
        let chunk = &scored.chunk;
        out.push_str(&format!(
            "\n### `{}` in {} ({}:{})\n",
            chunk.identifier, chunk.project_name, chunk.file_path, chunk.start_line,
        ));
        if let Some(ref doc) = chunk.docstring {
            out.push_str(&format!("**Docs:** {}\n", truncate(doc, 600)));
        }
        out.push_str(&format!(
            "```{}\n{}\n```\n",
            chunk.language,
            truncate(chunk.code_content.trim(), 2400)
        ));
    }

    out
}

fn format_readme_section(chunks: &[ScoredChunk<ReadmeChunk>]) -> String {
    let mut out = String::from("## Project Documentation\n");

    for scored in chunks {
        let chunk = &scored.chunk;
        out.push_str(&format!(
            "\n### {}\n{}\n",
            chunk.project_name,
            truncate(&chunk.content, 800)
        ));
    }

    out
}

fn format_crate_section(chunks: &[ScoredChunk<CrateChunk>]) -> String {
    let mut out = String::from("## Crate Structure\n");

    for scored in chunks {
        let chunk = &scored.chunk;
        let desc = chunk
            .description
            .as_deref()
            .unwrap_or("No description available");
        let deps = if chunk.dependencies.is_empty() {
            "none".to_string()
        } else {
            chunk.dependencies.join(", ")
        };

        out.push_str(&format!(
            "\n### Crate `{}` ({})\n**Description:** {}\n**Local dependencies:** {}\n",
            chunk.crate_name, chunk.project_name, desc, deps
        ));
    }

    out
}

fn format_module_doc_section(chunks: &[ScoredChunk<ModuleDocChunk>]) -> String {
    let mut out = String::from("## Module Documentation\n");

    for scored in chunks {
        let chunk = &scored.chunk;
        out.push_str(&format!(
            "\n### Module `{}` ({})\n{}\n",
            chunk.module_name,
            chunk.project_name,
            truncate(&chunk.doc_content, 600)
        ));
    }

    out
}

fn format_folder_section(chunks: &[ScoredChunk<FolderChunk>]) -> String {
    let mut out = String::from("## Relevant Folders\n");

    for scored in chunks {
        let chunk = &scored.chunk;
        // `summary_text` is already a complete 5-line synopsis — drop it in
        // as-is rather than redundantly listing each field.
        out.push_str(&format!(
            "\n### `{}` ({})\n{}\n",
            chunk.folder_path, chunk.project_name, chunk.summary_text
        ));
    }

    out
}

fn format_cluster_section(chunks: &[ScoredChunk<ClusterChunk>]) -> String {
    let mut out = String::from("## Emergent Subsystems\n");

    for scored in chunks {
        let chunk = &scored.chunk;
        // `summary_text` is already a complete template synopsis (size, key
        // types/functions, files, cohesion, likely concern) — drop it in
        // as-is, same as the folder section.
        out.push_str(&format!(
            "\n### `{}` ({})\n{}\n",
            chunk.path, chunk.project_name, chunk.summary_text
        ));
    }

    out
}

fn format_file_section(chunks: &[ScoredChunk<FileChunk>]) -> String {
    let mut out = String::from("## Relevant Files\n");

    for scored in chunks {
        let chunk = &scored.chunk;
        out.push_str(&format!(
            "\n### `{}` ({})\n{}\n",
            chunk.file_path, chunk.project_name, chunk.summary_text
        ));
    }

    out
}

/// Build the complete prompt sent to the LLM
pub fn build_prompt(query: &str, context: &str) -> String {
    format!(
        "{system}\n\n---\n\n{context}\n\n---\n\n**Question:** {query}",
        system = SYSTEM_PROMPT,
        context = context,
        query = query
    )
}

/// Truncate to a UTF-8 byte budget, preferring a preceding word break.
fn truncate(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }

    // Find last space before limit
    let prefix = &s[..s.floor_char_boundary(max_bytes)];
    prefix.rfind(' ').map(|idx| &s[..idx]).unwrap_or(prefix)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intent::QueryIntent;

    fn scored<T>(chunk: T, score: f32) -> ScoredChunk<T> {
        ScoredChunk { chunk, score }
    }

    fn sample_code_chunk() -> CodeChunk {
        CodeChunk {
            file_path: "my_project/src/lib.rs".into(),
            language: "rust".into(),
            identifier: "process_data".into(),
            node_type: "function_item".into(),
            code_content: "fn process_data(input: &str) -> Result<Output, Error> {\n    // ...\n}"
                .into(),
            start_line: 42,
            project_name: "my_project".into(),
            docstring: None,
            signature: None,
            chunk_id: "test-uuid-1".into(),
            content_hash: "test-hash-1".into(),
            embedding_model_version: "BGESmallENV15_384".into(),
        }
    }

    fn sample_readme_chunk() -> ReadmeChunk {
        ReadmeChunk {
            file_path: "my_project/README.md".into(),
            project_name: "my_project".into(),
            content: "# My Project\n\nA data processing library.".into(),
            chunk_id: "test-uuid-2".into(),
            content_hash: "test-hash-2".into(),
            embedding_model_version: "BGESmallENV15_384".into(),
        }
    }

    fn sample_crate_chunk() -> CrateChunk {
        CrateChunk {
            crate_name: "my-crate".into(),
            crate_path: "my_project/crates/my-crate".into(),
            description: Some("A utility crate".into()),
            dependencies: vec!["types".into(), "utils".into()],
            project_name: "my_project".into(),
            chunk_id: "test-uuid-3".into(),
            content_hash: "test-hash-3".into(),
            embedding_model_version: "BGESmallENV15_384".into(),
        }
    }

    fn sample_module_doc_chunk() -> ModuleDocChunk {
        ModuleDocChunk {
            file_path: "my_project/src/lib.rs".into(),
            module_name: "my_module".into(),
            doc_content: "This module provides core functionality.".into(),
            project_name: "my_project".into(),
            chunk_id: "test-uuid-4".into(),
            content_hash: "test-hash-4".into(),
            embedding_model_version: "BGESmallENV15_384".into(),
        }
    }

    #[test]
    fn test_build_context_with_code() {
        let result = RetrievalResult {
            code_chunks: vec![scored(sample_code_chunk(), 0.9)],
            readme_chunks: vec![],
            crate_chunks: vec![],
            module_doc_chunks: vec![],
            folder_chunks: vec![],
            file_chunks: vec![],
            cluster_chunks: vec![],
            intent: QueryIntent::Implementation,
        };

        let context = build_context(&result);

        assert!(context.contains("## Relevant Code"));
        assert!(context.contains("process_data"));
        assert!(context.contains("my_project"));
        assert!(context.contains("```rust"));
    }

    #[test]
    fn test_build_context_with_readme() {
        let result = RetrievalResult {
            code_chunks: vec![],
            readme_chunks: vec![scored(sample_readme_chunk(), 0.8)],
            crate_chunks: vec![],
            module_doc_chunks: vec![],
            folder_chunks: vec![],
            file_chunks: vec![],
            cluster_chunks: vec![],
            intent: QueryIntent::Overview,
        };

        let context = build_context(&result);

        assert!(context.contains("## Project Documentation"));
        assert!(context.contains("My Project"));
    }

    #[test]
    fn test_build_context_with_crates() {
        let result = RetrievalResult {
            code_chunks: vec![],
            readme_chunks: vec![],
            crate_chunks: vec![scored(sample_crate_chunk(), 0.7)],
            module_doc_chunks: vec![],
            folder_chunks: vec![],
            file_chunks: vec![],
            cluster_chunks: vec![],
            intent: QueryIntent::Overview,
        };

        let context = build_context(&result);

        assert!(context.contains("## Crate Structure"));
        assert!(context.contains("my-crate"));
        assert!(context.contains("types, utils"));
    }

    #[test]
    fn test_build_context_with_module_docs() {
        let result = RetrievalResult {
            code_chunks: vec![],
            readme_chunks: vec![],
            crate_chunks: vec![],
            module_doc_chunks: vec![scored(sample_module_doc_chunk(), 0.6)],
            folder_chunks: vec![],
            file_chunks: vec![],
            cluster_chunks: vec![],
            intent: QueryIntent::Implementation,
        };

        let context = build_context(&result);

        assert!(context.contains("## Module Documentation"));
        assert!(context.contains("my_module"));
        assert!(context.contains("core functionality"));
    }

    fn sample_folder_chunk() -> FolderChunk {
        FolderChunk {
            folder_path: "my_project/crates/engine/src".into(),
            project_name: "my_project".into(),
            file_count: 3,
            languages: vec!["rust".into()],
            key_types: vec!["Retriever".into()],
            key_functions: vec!["retrieve".into()],
            subfolders: vec![],
            summary_text: "Folder: my_project/crates/engine/src (module: src)\nContains: 3 files (rust)\nKey types: Retriever\nKey functions: retrieve\nSubfolders: none".into(),
            chunk_id: "folder-id".into(),
            content_hash: "folder-hash".into(),
            embedding_model_version: "BGESmallENV15_384".into(),
        }
    }

    #[test]
    fn test_build_context_with_folders() {
        let result = RetrievalResult {
            code_chunks: vec![],
            readme_chunks: vec![],
            crate_chunks: vec![],
            module_doc_chunks: vec![],
            folder_chunks: vec![scored(sample_folder_chunk(), 0.5)],
            file_chunks: vec![],
            cluster_chunks: vec![],
            intent: QueryIntent::Overview,
        };
        let context = build_context(&result);
        assert!(context.contains("## Relevant Folders"));
        assert!(context.contains("my_project/crates/engine/src"));
        assert!(context.contains("Retriever"));
        assert!(context.contains("(module: src)"));
    }

    fn sample_cluster_chunk() -> ClusterChunk {
        ClusterChunk {
            cluster_id: 0,
            project_name: "my_project".into(),
            path: "my_project/crates/engine/src".into(),
            member_chunk_ids: vec!["a".into(), "b".into()],
            files: vec!["my_project/crates/engine/src/lib.rs".into()],
            key_types: vec!["Retriever".into()],
            key_functions: vec!["retrieve".into()],
            dominant_relation: "calls".into(),
            cohesion: 0.4,
            summary_text: "Cluster 0 (2 functions across 1 file): key types Retriever; key functions retrieve; dominant relation calls; cohesion 0.40; likely concern: retrieve".into(),
            chunk_id: "cluster-id".into(),
            content_hash: "cluster-hash".into(),
            embedding_model_version: "BGESmallENV15_384".into(),
        }
    }

    #[test]
    fn test_build_context_with_clusters() {
        let result = RetrievalResult {
            code_chunks: vec![],
            readme_chunks: vec![],
            crate_chunks: vec![],
            module_doc_chunks: vec![],
            folder_chunks: vec![],
            file_chunks: vec![],
            cluster_chunks: vec![scored(sample_cluster_chunk(), 0.5)],
            intent: QueryIntent::Overview,
        };
        let context = build_context(&result);
        assert!(context.contains("## Emergent Subsystems"));
        assert!(context.contains("my_project/crates/engine/src"));
        assert!(context.contains("likely concern: retrieve"));
    }

    #[test]
    fn test_build_context_cluster_between_folder_and_file() {
        // Coarse→fine ordering: folder section before cluster, cluster before file.
        let result = RetrievalResult {
            code_chunks: vec![],
            readme_chunks: vec![],
            crate_chunks: vec![],
            module_doc_chunks: vec![],
            folder_chunks: vec![scored(sample_folder_chunk(), 0.5)],
            file_chunks: vec![],
            cluster_chunks: vec![scored(sample_cluster_chunk(), 0.5)],
            intent: QueryIntent::Overview,
        };
        let context = build_context(&result);
        let folder_at = context.find("## Relevant Folders").unwrap();
        let cluster_at = context.find("## Emergent Subsystems").unwrap();
        assert!(folder_at < cluster_at);
    }

    #[test]
    fn test_build_context_empty_clusters_omit_section() {
        let result = RetrievalResult {
            code_chunks: vec![],
            readme_chunks: vec![scored(sample_readme_chunk(), 0.8)],
            crate_chunks: vec![],
            module_doc_chunks: vec![],
            folder_chunks: vec![],
            file_chunks: vec![],
            cluster_chunks: vec![],
            intent: QueryIntent::Overview,
        };
        let context = build_context(&result);
        assert!(!context.contains("## Emergent Subsystems"));
    }

    #[test]
    fn test_build_context_empty_folder_vec_omits_section() {
        // Ensure empty folder_chunks does NOT produce a dangling header.
        let result = RetrievalResult {
            code_chunks: vec![],
            readme_chunks: vec![scored(sample_readme_chunk(), 0.8)],
            crate_chunks: vec![],
            module_doc_chunks: vec![],
            folder_chunks: vec![],
            file_chunks: vec![],
            cluster_chunks: vec![],
            intent: QueryIntent::Overview,
        };
        let context = build_context(&result);
        assert!(!context.contains("## Relevant Folders"));
    }

    #[test]
    fn test_build_context_empty() {
        let result = RetrievalResult {
            code_chunks: vec![],
            readme_chunks: vec![],
            crate_chunks: vec![],
            module_doc_chunks: vec![],
            folder_chunks: vec![],
            file_chunks: vec![],
            cluster_chunks: vec![],
            intent: QueryIntent::Implementation,
        };

        let context = build_context(&result);

        assert!(context.contains("No relevant"));
    }

    #[test]
    fn test_build_prompt_structure() {
        let prompt = build_prompt("What does process_data do?", "## Code\n...");

        assert!(prompt.contains(SYSTEM_PROMPT));
        assert!(prompt.contains("## Code"));
        assert!(prompt.contains("What does process_data do?"));
    }

    #[test]
    fn test_build_context_with_docstring() {
        let mut chunk = sample_code_chunk();
        chunk.docstring = Some("Processes input data and returns results.".into());

        let result = RetrievalResult {
            code_chunks: vec![scored(chunk, 0.9)],
            readme_chunks: vec![],
            crate_chunks: vec![],
            module_doc_chunks: vec![],
            folder_chunks: vec![],
            file_chunks: vec![],
            cluster_chunks: vec![],
            intent: QueryIntent::Implementation,
        };

        let context = build_context(&result);

        assert!(context.contains("**Docs:** Processes input data and returns results."));
        assert!(context.contains("```rust"));
    }

    #[test]
    fn test_truncate_short_string() {
        assert_eq!(truncate("hello", 100), "hello");
    }

    #[test]
    fn test_truncate_at_word_boundary() {
        let result = truncate("hello world foo bar", 12);
        assert_eq!(result, "hello world");
    }

    #[test]
    fn oversized_evidence_keeps_other_sections_and_valid_utf8() {
        let mut folder = sample_folder_chunk();
        folder.summary_text = "界".repeat(MAX_EVIDENCE_BYTES);
        let result = RetrievalResult {
            folder_chunks: vec![scored(folder, 1.0)],
            code_chunks: vec![scored(sample_code_chunk(), 0.9)],
            readme_chunks: vec![],
            crate_chunks: vec![],
            module_doc_chunks: vec![],
            file_chunks: vec![],
            cluster_chunks: vec![],
            intent: QueryIntent::Implementation,
        };
        let context = build_context(&result);
        assert!(context.len() <= MAX_EVIDENCE_BYTES);
        assert!(context.contains("process_data"));
        assert_eq!(truncate("文書", 4), "文");
    }
}
