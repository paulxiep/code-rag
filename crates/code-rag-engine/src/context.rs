use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};

use super::grounding::GroundingQuery;
use super::intent::QueryIntent;
use super::retriever::RetrievalResult;
use super::text::{split_camel_case, tokenize};
use code_rag_types::{
    ClusterChunk, CodeChunk, CrateChunk, FileChunk, FolderChunk, ModuleDocChunk, ReadmeChunk,
};

pub const SYSTEM_PROMPT: &str = "Answer in one or two short sentences. Use only the retrieved excerpts. Cite a displayed path or symbol. If the excerpts do not answer part of the question, say so. Stop after the answer.";

const MAX_EVIDENCE_BYTES: usize = 12_000;

#[derive(Debug, Default)]
pub struct PackedContext {
    pub text: String,
    /// (project, chunk_id) pairs with a visible excerpt or inventory in the prompt.
    pub source_keys: HashSet<(String, String)>,
    /// Visible declaration/file matches and the explicit graph anchor.
    pub exact_keys: HashSet<(String, String)>,
    /// Inclusive, 1-based ranges copied from the immutable file behind this retrieved row.
    pub file_line_ranges: HashMap<(String, String), Vec<(usize, usize)>>,
}

#[derive(Clone, Copy)]
enum Source<'a> {
    Code(&'a CodeChunk),
    File(&'a FileChunk),
    Crate(&'a CrateChunk),
    Folder(&'a FolderChunk),
    Cluster(&'a ClusterChunk),
    Module(&'a ModuleDocChunk),
    Readme(&'a ReadmeChunk),
}

impl<'a> Source<'a> {
    fn key(self) -> (&'a str, &'a str) {
        match self {
            Self::Code(c) => (&c.project_name, &c.chunk_id),
            Self::File(c) => (&c.project_name, &c.chunk_id),
            Self::Crate(c) => (&c.project_name, &c.chunk_id),
            Self::Folder(c) => (&c.project_name, &c.chunk_id),
            Self::Cluster(c) => (&c.project_name, &c.chunk_id),
            Self::Module(c) => (&c.project_name, &c.chunk_id),
            Self::Readme(c) => (&c.project_name, &c.chunk_id),
        }
    }

    fn section(self) -> &'static str {
        match self {
            Self::Code(_) => "## Relevant Code",
            Self::File(_) => "## Relevant Files",
            Self::Crate(_) => "## Crate Structure",
            Self::Folder(_) => "## Relevant Folders",
            Self::Cluster(_) => "## Emergent Subsystems",
            Self::Module(_) => "## Module Documentation",
            Self::Readme(_) => "## Project Documentation",
        }
    }

    fn render(self, terms: &[String], cap: usize) -> Option<String> {
        if let Self::Code(c) = self {
            let mut out = format!(
                "### `{}` in {} ({}:{})\n```{}\n",
                c.identifier, c.project_name, c.file_path, c.start_line, c.language
            );
            let room = cap.checked_sub(out.len() + "\n```".len())?;
            let code = c.code_content.trim_end();
            if code.trim().is_empty() || room < code.len().min(96) {
                return None;
            }
            out.push_str(&code_excerpt(code, c.start_line, room, terms, &c.language));
            out.push_str("\n```");
            if let Some(doc) = &c.docstring {
                let label = "\n**Docs:** ";
                let allowance = cap.saturating_sub(out.len() + label.len()).min(350);
                if allowance >= doc.len().min(60) && !doc.trim().is_empty() {
                    out.push_str(label);
                    out.push_str(truncate(doc.trim(), allowance));
                }
            }
            return Some(out);
        }

        let (heading, body): (String, Cow<'_, str>) = match self {
            Self::File(c) => {
                let exports = if c.exports.is_empty() {
                    String::new()
                } else {
                    format!("Indexed exports: {}\n", c.exports.join(", "))
                };
                (
                    format!("`{}` ({})", c.file_path, c.project_name),
                    format!("{}{}", exports, truncate(&c.summary_text, cap)).into(),
                )
            }
            Self::Crate(c) => (
                format!("Crate `{}` ({})", c.crate_name, c.project_name),
                format!(
                    "**Description:** {}\n**Local dependencies:** {}",
                    c.description
                        .as_deref()
                        .unwrap_or("No description available"),
                    c.dependencies.join(", ")
                )
                .into(),
            ),
            Self::Folder(c) => (
                format!("`{}` ({})", c.folder_path, c.project_name),
                c.summary_text.as_str().into(),
            ),
            Self::Cluster(c) => (
                format!("`{}` ({})", c.path, c.project_name),
                c.summary_text.as_str().into(),
            ),
            Self::Module(c) => (
                format!(
                    "Module `{}` ({}, {})",
                    c.module_name, c.project_name, c.file_path
                ),
                c.doc_content.as_str().into(),
            ),
            Self::Readme(c) => (
                format!("{} ({})", c.project_name, c.file_path),
                c.content.as_str().into(),
            ),
            Self::Code(_) => unreachable!(),
        };
        let mut out = format!("### {heading}\n");
        let room = cap.checked_sub(out.len())?;
        if body.trim().is_empty() || room < body.len().min(48) {
            return None;
        }
        out.push_str(truncate(body.trim(), room));
        Some(out)
    }
}

/// Format context without a user query, for existing retrieval consumers.
pub fn build_context(result: &RetrievalResult) -> String {
    pack_context("", result, &GroundingQuery::default(), None).text
}

/// Prepare answer evidence from the completed retrieval, including any graph-selected row.
pub fn pack_answer_context(
    query: &str,
    result: &mut RetrievalResult,
    anchor: Option<(&str, &str)>,
) -> PackedContext {
    pack_answer_context_with_files(query, result, anchor, &HashMap::new())
}

pub fn pack_answer_context_with_files(
    query: &str,
    result: &mut RetrievalResult,
    anchor: Option<(&str, &str)>,
    files: &HashMap<(String, String), String>,
) -> PackedContext {
    let plan = GroundingQuery::from_retrieved(query, result);
    plan.scope_results(result);
    pack_with_files(query, result, &plan, anchor, files)
}

fn pack_context(
    query: &str,
    result: &RetrievalResult,
    plan: &GroundingQuery,
    anchor: Option<(&str, &str)>,
) -> PackedContext {
    pack_with_files(query, result, plan, anchor, &HashMap::new())
}

fn pack_with_files(
    query: &str,
    result: &RetrievalResult,
    plan: &GroundingQuery,
    anchor: Option<(&str, &str)>,
    files: &HashMap<(String, String), String>,
) -> PackedContext {
    let terms = query_terms(query);
    let mut packed = PackedContext::default();
    let mut seen = HashSet::new();
    let mut shown = BTreeSet::new();
    // Read only files backed by this scoped retrieval. A code-row owner keeps
    // its original snippet as well as any additional lines read from its file.
    if !files.is_empty() {
        let mut candidates: Vec<_> = result
            .file_chunks
            .iter()
            .map(|s| Source::File(&s.chunk))
            .chain(result.code_chunks.iter().map(|s| Source::Code(&s.chunk)))
            .collect();
        candidates.sort_by_key(|s| Some(s.key()) != anchor);
        let mut paths = HashSet::new();
        for source in candidates {
            let (project, id) = source.key();
            let key = (project.to_owned(), id.to_owned());
            let Some(body) = files.get(&key) else {
                continue;
            };
            let (path, language, exports) = match source {
                Source::File(f) => (
                    f.file_path.as_str(),
                    f.language.as_str(),
                    f.exports.as_slice(),
                ),
                Source::Code(c) => (c.file_path.as_str(), c.language.as_str(), &[][..]),
                _ => unreachable!(),
            };
            if paths.contains(&(project, path)) {
                continue;
            }
            let Some(read) = crate::file_excerpt::excerpt(
                body,
                path,
                language,
                exports,
                plan.requested_names(),
                &terms,
                3100,
            ) else {
                continue;
            };
            let mut entry = format!("## Retrieved File Contents ({project})\n\n{}", read.text);
            if let Source::Code(c) = source
                && !read
                    .ranges
                    .iter()
                    .any(|&(a, b)| a <= c.start_line && c.start_line <= b)
            {
                let Some(original) = source.render(&terms, 1050) else {
                    continue;
                };
                entry.push_str("\n\n");
                entry.push_str(&original);
            }
            if let Source::File(f) = source {
                if !f.exports.is_empty() {
                    entry.push_str("\nIndexed exports: ");
                    entry.push_str(truncate(&f.exports.join(", "), 220));
                }
                let mut imports: Vec<_> = f.imports.iter().map(String::as_str).collect();
                imports.sort_by_key(|item| {
                    let symbol = item.split_once(" from ").map_or(*item, |(name, _)| name);
                    !plan.requested_names().iter().any(|name| name == symbol)
                });
                let mut listed = Vec::new();
                let mut remaining = 260usize;
                for item in imports {
                    if item.len() + 2 <= remaining {
                        remaining -= item.len() + 2;
                        listed.push(item);
                    }
                }
                if !listed.is_empty() {
                    entry.push_str("\nIndexed imports into this file: ");
                    entry.push_str(&listed.join(", "));
                }
            }
            if packed.text.len() + entry.len() + 2 > MAX_EVIDENCE_BYTES - 2500 {
                continue;
            }
            if !packed.text.is_empty() {
                packed.text.push_str("\n\n");
            }
            packed.text.push_str(&entry);
            shown.extend(
                read.names
                    .into_iter()
                    .map(|name| (project.to_owned(), name)),
            );
            packed.file_line_ranges.insert(key.clone(), read.ranges);
            seen.insert(key);
            paths.insert((project, path));
            if paths.len() == 2 {
                break;
            }
        }
    }
    let grounding = if shown.is_empty() {
        plan.ground_retrieved(result)
    } else {
        plan.ground_with_file_lines(result, &shown)
    };
    let exact: Vec<_> = grounding
        .code
        .iter()
        .map(Source::Code)
        .chain(grounding.files.iter().map(Source::File))
        .collect();
    let code: Vec<_> = result
        .code_chunks
        .iter()
        .map(|s| Source::Code(&s.chunk))
        .collect();
    // Keep the coarse-to-fine overview order for architecture questions.
    let docs: Vec<_> = result
        .crate_chunks
        .iter()
        .map(|s| Source::Crate(&s.chunk))
        .chain(
            result
                .folder_chunks
                .iter()
                .map(|s| Source::Folder(&s.chunk)),
        )
        .chain(
            result
                .cluster_chunks
                .iter()
                .map(|s| Source::Cluster(&s.chunk)),
        )
        .chain(result.file_chunks.iter().map(|s| Source::File(&s.chunk)))
        .chain(
            result
                .module_doc_chunks
                .iter()
                .map(|s| Source::Module(&s.chunk)),
        )
        .chain(
            result
                .readme_chunks
                .iter()
                .map(|s| Source::Readme(&s.chunk)),
        )
        .collect();

    let mut section = "";
    let mut append = |source: Source<'_>, cap: usize, limit: usize, packed: &mut PackedContext| {
        let (project, id) = source.key();
        let key = (project.to_owned(), id.to_owned());
        if seen.contains(&key) {
            return;
        }
        let next = source.section();
        let prefix = if section == next {
            "\n\n".to_string()
        } else if packed.text.is_empty() {
            format!("{next}\n\n")
        } else {
            format!("\n\n{next}\n\n")
        };
        let available = limit
            .saturating_sub(packed.text.len() + prefix.len())
            .min(cap);
        if let Some(entry) = source.render(&terms, available) {
            packed.text.push_str(&prefix);
            packed.text.push_str(&entry);
            section = next;
            seen.insert(key);
        }
    };

    let mut notes = String::new();
    for note in &grounding.notes {
        if note.is_empty() || notes.len() + note.len() + 1 > 900 {
            continue;
        }
        if !notes.is_empty() {
            notes.push('\n');
        }
        notes.push_str(note);
    }
    if !notes.is_empty() {
        if !packed.text.is_empty() {
            notes.push_str("\n\n");
        }
        packed.text.insert_str(0, &notes);
    }
    if let Some(key) = anchor
        && let Some(source) = code.iter().chain(&docs).find(|s| s.key() == key)
    {
        append(*source, 3400, MAX_EVIDENCE_BYTES, &mut packed);
    }
    for (index, source) in exact.iter().enumerate() {
        // Reserve space for each exact declaration/file, including the second side of a comparison.
        let cap =
            MAX_EVIDENCE_BYTES.saturating_sub(packed.text.len() + 1500) / (exact.len() - index);
        append(*source, cap.min(3200), MAX_EVIDENCE_BYTES, &mut packed);
    }

    // A file inventory says which names exist. Add their actual implementation if retrieved.
    let matched_files: HashSet<_> = grounding
        .files
        .iter()
        .map(|f| (&f.project_name, &f.file_path))
        .collect();
    for scored in &result.code_chunks {
        let c = &scored.chunk;
        if matched_files.contains(&(&c.project_name, &c.file_path)) {
            append(Source::Code(c), 2300, MAX_EVIDENCE_BYTES, &mut packed);
        }
    }

    let implementation = result.intent != QueryIntent::Overview
        || !exact.is_empty()
        || anchor.is_some()
        || query.to_lowercase().starts_with("how ")
        || query.to_lowercase().starts_with("why ");
    if implementation {
        let limit = if docs.is_empty() {
            MAX_EVIDENCE_BYTES
        } else {
            MAX_EVIDENCE_BYTES - 1200
        };
        for source in &code {
            append(*source, 2400, limit, &mut packed);
        }
    }
    let doc_limit = if implementation || code.is_empty() {
        MAX_EVIDENCE_BYTES
    } else {
        MAX_EVIDENCE_BYTES - 2400
    };
    for source in docs {
        append(source, 850, doc_limit, &mut packed);
    }
    // Use any space left by short summaries for ranked code.
    for source in code {
        append(source, 2400, MAX_EVIDENCE_BYTES, &mut packed);
    }
    packed.exact_keys = exact
        .iter()
        .map(|s| s.key())
        .chain(anchor)
        .map(|(project, id)| (project.to_owned(), id.to_owned()))
        .filter(|key| seen.contains(key))
        .collect();
    packed.source_keys = seen;
    if packed.text.is_empty() {
        packed.text = "No relevant code or documentation found.".into();
    }
    packed
}

fn query_terms(query: &str) -> Vec<String> {
    let mut words = tokenize(&split_camel_case(query));
    words.retain(|w| {
        w.len() >= 3
            && !matches!(
                w.as_str(),
                "how"
                    | "what"
                    | "which"
                    | "why"
                    | "does"
                    | "the"
                    | "and"
                    | "are"
                    | "for"
                    | "with"
                    | "from"
                    | "into"
                    | "instead"
                    | "explain"
            )
    });
    words.sort();
    words.dedup();
    words
}

// Long declarations often start with setup. Retain the signature and distinct source windows
// around query matches, with actual line numbers at each discontinuity.
fn code_excerpt(
    code: &str,
    first_line: usize,
    cap: usize,
    terms: &[String],
    language: &str,
) -> String {
    if code.len() <= cap {
        return code.to_owned();
    }
    let lines: Vec<_> = code.split_inclusive('\n').collect();
    if let Some(complete) = compact_implementation(&lines, first_line, cap, terms, language) {
        return complete;
    }
    let mut offsets = vec![0];
    for line in &lines {
        offsets.push(offsets.last().copied().unwrap() + line.len());
    }
    let mut ranked: Vec<_> = lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let text = line.trim_start();
            let comment = text.starts_with("//") || text.starts_with('#') || text.starts_with('*');
            let lower = text.to_lowercase();
            let hits = terms.iter().filter(|w| lower.contains(w.as_str())).count();
            let branch = text.contains("=>")
                || text.starts_with("if ")
                || text.starts_with("match ")
                || text.starts_with("return ");
            (
                if comment {
                    0
                } else {
                    hits * 4 + usize::from(branch)
                },
                i,
            )
        })
        .collect();
    ranked.sort_by_key(|&(score, i)| (std::cmp::Reverse(score), i));

    let start_cap = (cap / 5).min(240);
    let head_end = offsets
        .iter()
        .copied()
        .take_while(|&p| p <= start_cap)
        .last()
        .filter(|&p| p > 0)
        .unwrap_or(code.floor_char_boundary(start_cap));
    let mut out = code[..head_end].trim_end().to_owned();
    let window = cap.saturating_sub(out.len()) / 3;
    let mut windows = Vec::new();
    for (score, i) in ranked {
        if score == 0 {
            break;
        }
        if offsets[i + 1] <= head_end {
            continue;
        }
        let mut start = offsets[i];
        if i > 0 && lines[i - 1].len() < window / 4 {
            start = offsets[i - 1];
        }
        if lines[i].len() > window {
            // ASCII folding preserves byte positions even in a line containing Unicode.
            let line = lines[i].to_ascii_lowercase();
            let after = head_end.saturating_sub(offsets[i]).min(line.len());
            if let Some(hit) = terms
                .iter()
                .filter_map(|term| line[after..].find(term))
                .min()
            {
                start =
                    code.floor_char_boundary((offsets[i] + after + hit).saturating_sub(window / 5));
            }
        }
        let start = start.max(head_end);
        let first = offsets.partition_point(|&offset| offset <= start) - 1;
        let marker = format!("\n… (line {})\n", first_line.saturating_add(first));
        let end_limit =
            code.floor_char_boundary((start + window.saturating_sub(marker.len())).min(code.len()));
        if start >= end_limit || offsets[i] >= end_limit {
            continue;
        }
        let end = offsets
            .partition_point(|&o| o <= end_limit)
            .saturating_sub(1);
        let end = if offsets[end] > offsets[i] {
            offsets[end]
        } else {
            end_limit
        };
        if windows.iter().any(|&(a, b, _)| start < b && end > a) {
            continue;
        }
        windows.push((start, end, marker));
        if windows.len() == 3 {
            break;
        }
    }
    if windows.is_empty() {
        // Queries sometimes name only the routine. Keep its setup and final return/dispatch.
        let head = code.floor_char_boundary(cap * 2 / 3);
        out = code[..head].trim_end().to_owned();
    }
    if windows.len() < 3 {
        let tail_bytes = window.saturating_sub(40);
        let target = code.len().saturating_sub(tail_bytes);
        let line = offsets
            .partition_point(|&p| p < target)
            .min(lines.len() - 1);
        let start = offsets[line].max(code.ceil_char_boundary(target));
        if start > head_end && start < code.len() && windows.iter().all(|&(_, end, _)| end <= start)
        {
            windows.push((
                start,
                code.len(),
                format!("\n… (line {})\n", first_line.saturating_add(line)),
            ));
        }
    }
    windows.sort_by_key(|w| w.0);
    for (start, end, marker) in windows {
        out.push_str(&marker);
        out.push_str(code[start..end].trim_end());
    }
    out
}

/// If eliding standalone comments suffices, keep every executable line and spend
/// spare space on the most relevant whole comment blocks. Mark source discontinuities.
fn compact_implementation(
    lines: &[&str],
    first_line: usize,
    cap: usize,
    terms: &[String],
    language: &str,
) -> Option<String> {
    let prefix = match language {
        "rust" | "javascript" | "typescript" | "go" | "java" | "c" | "cpp" => "//",
        "python" | "ruby" | "bash" | "shell" => "#",
        _ => return None,
    };
    let mut keep: Vec<_> = lines
        .iter()
        .map(|l| !l.trim_start().starts_with(prefix))
        .collect();
    let render = |included: &[bool]| {
        let mut out = String::new();
        for (i, line) in lines.iter().enumerate() {
            if included[i] {
                if i > 0 && !included[i - 1] {
                    out.push_str(&format!("… (line {})\n", first_line.saturating_add(i)));
                }
                out.push_str(line);
            }
        }
        out
    };
    // Reject large implementations before allocating an additional copy of the source.
    let body_len: usize = lines
        .iter()
        .zip(&keep)
        .filter(|(_, included)| **included)
        .map(|(l, _)| l.len())
        .sum();
    if body_len == 0 || body_len > cap {
        return None;
    }
    let base = render(&keep);
    let mut remaining = cap.checked_sub(base.len())?;
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if keep[i] {
            i += 1;
            continue;
        }
        let start = i;
        let mut size = 0;
        let mut hits = 0;
        while i < lines.len() && !keep[i] {
            let lower = lines[i].to_lowercase();
            hits += terms.iter().filter(|t| lower.contains(t.as_str())).count();
            size += lines[i].len();
            i += 1;
        }
        blocks.push((std::cmp::Reverse(hits), start, i, size));
    }
    blocks.sort_unstable();
    for (_, start, end, size) in blocks {
        if size <= remaining {
            keep[start..end].fill(true);
            remaining -= size;
        }
    }
    Some(render(&keep))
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
    use crate::retriever::ScoredChunk;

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

    fn empty_result() -> RetrievalResult {
        RetrievalResult {
            code_chunks: vec![],
            readme_chunks: vec![],
            crate_chunks: vec![],
            module_doc_chunks: vec![],
            folder_chunks: vec![],
            file_chunks: vec![],
            cluster_chunks: vec![],
            intent: QueryIntent::Implementation,
        }
    }

    #[test]
    fn governing_match_arm_after_setup_precedes_documentation() {
        let mut c = sample_code_chunk();
        c.code_content = format!(
            "fn route(intent: Intent) {{\n{}match intent {{\nIntent::Comparison => {{\n    protect_graph_edges();\n    rerank_independently();\n}}\n}}\n}}",
            "    initialize_表();\n".repeat(220)
        );
        let mut readme = sample_readme_chunk();
        readme.content = "Old plan: use the same policy everywhere.".into();
        let result = RetrievalResult {
            code_chunks: vec![scored(c, 0.7)],
            readme_chunks: vec![scored(readme, 0.99)],
            ..empty_result()
        };
        let packed = pack_context(
            "How does comparison protect graph edges?",
            &result,
            &GroundingQuery::default(),
            None,
        );
        assert!(
            packed.text.find("protect_graph_edges()").unwrap()
                < packed.text.find("Old plan").unwrap()
        );
        assert!(
            packed.text.contains("Intent::Comparison")
                && packed.text.contains("rerank_independently")
        );
        assert!(packed.text.contains("… (line "));
        assert!(packed.text.len() <= MAX_EVIDENCE_BYTES);
    }

    #[test]
    fn long_lines_keep_utf8_and_the_matching_expression() {
        let code = format!(
            "fn decide() {{ /* {} */ enable_wildcard(); {} }}",
            "界".repeat(2000),
            "文".repeat(500)
        );
        let excerpt = code_excerpt(&code, 14, 850, &query_terms("enable wildcard"), "rust");
        assert!(excerpt.contains("enable_wildcard()"));
        assert!(excerpt.contains("… (line 14)"));
        assert!(excerpt.len() <= 850);
    }

    #[test]
    fn routine_only_question_keeps_final_expression() {
        let code = format!(
            "fn compute() {{\n{}    normalized_value\n}}",
            "    accumulate();\n".repeat(250)
        );
        let excerpt = code_excerpt(&code, 1, 850, &query_terms("compute"), "rust");
        assert!(excerpt.contains("normalized_value") && excerpt.starts_with("fn compute"));
        assert!(excerpt.len() <= 850);
    }

    #[test]
    fn comment_heavy_policy_retains_all_executable_arms_and_their_values() {
        let source = include_str!("intent.rs");
        let from_signature = &source[source.find("pub fn arm_policy(").unwrap()..];
        let function = &from_signature[..from_signature.find("\n}").unwrap() + 2];
        let excerpt = code_excerpt(
            function,
            1,
            1800,
            &query_terms("How does intent classification gate which retrieval arms run?"),
            "rust",
        );
        for line in function
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
        {
            assert!(
                excerpt.lines().any(|actual| actual == line),
                "missing source line: {line}"
            );
        }
        assert_eq!(excerpt.matches("=> ArmPolicy {").count(), 4);
        assert!(excerpt.contains("… (line ") && excerpt.len() <= 1800);
    }

    #[test]
    fn matched_file_promotes_only_code_at_the_same_project_and_path() {
        let mut here = sample_code_chunk();
        here.project_name = "requested".into();
        here.file_path = "src/elements.rs".into();
        here.identifier = "requested_implementation".into();
        let mut sibling = here.clone();
        sibling.project_name = "sibling".into();
        sibling.identifier = "sibling_implementation".into();
        let file = FileChunk {
            file_path: here.file_path.clone(),
            project_name: here.project_name.clone(),
            language: "rust".into(),
            imports: vec![],
            exports: vec!["Card".into()],
            purpose: None,
            summary_text: "Contains Card.".into(),
            chunk_id: "file".into(),
            content_hash: "hash".into(),
            embedding_model_version: "model".into(),
        };
        let result = RetrievalResult {
            code_chunks: vec![scored(sibling, 0.99), scored(here, 0.1)],
            file_chunks: vec![scored(file, 0.8)],
            ..empty_result()
        };
        let query = "Explain Element in requested";
        let plan = GroundingQuery::from_retrieved(query, &result);
        let packed = pack_context(query, &result, &plan, None);
        assert!(packed.text.contains("Indexed exports: Card"));
        assert!(packed.text.contains(
            "The retrieved code chunks for requested do not include an exact declaration of `Element`."
        ));
        assert!(
            packed.text.find("requested_implementation").unwrap()
                < packed.text.find("sibling_implementation").unwrap()
        );
        assert_eq!(packed.source_keys.len(), 3);
        assert_eq!(
            packed.exact_keys,
            HashSet::from([("requested".into(), "file".into())])
        );
    }

    #[test]
    fn read_retrieved_file_without_a_class_row_and_keep_only_visible_provenance() {
        let path = "7_wonders/effects.py";
        let source = concat!(
            "\"\"\"Example input, not a declaration:\nclass Element:\n\"\"\"\n\n@dataclass\n",
            "class Effect:\n",
            "    @staticmethod\n    def translate_production(tokens):\n        return tokens.replace('C', 'B')\n",
            "    @classmethod\n    def from_dict(cls, payload):\n        label, value = next(iter(payload.items()))\n",
            "        return globals()[label.capitalize()](value)\n",
            "    def apply(self, board):\n        raise NotImplementedError\n\n"
        );
        let body = format!(
            "{source}{}",
            "# incidental mention of Effect and Element\n".repeat(140)
        );
        let query = "Explain the classes `Effect` and `Element` in 7 wonders";
        let file = FileChunk {
            project_name: "7_wonders".into(),
            file_path: path.into(),
            language: "python".into(),
            exports: vec![],
            imports: vec![],
            purpose: None,
            summary_text: "Inventory only".into(),
            chunk_id: "retrieved".into(),
            content_hash: String::new(),
            embedding_model_version: String::new(),
        };
        let key = (file.project_name.clone(), file.chunk_id.clone());
        let files = HashMap::from([
            (key.clone(), body.clone()),
            (
                ("other".into(), "retrieved".into()),
                "class Element:\n    POISON = True".into(),
            ),
        ]);
        let mut retrieval = RetrievalResult {
            file_chunks: vec![scored(file, 0.8)],
            ..empty_result()
        };
        let packed = pack_answer_context_with_files(query, &mut retrieval, None, &files);
        assert_eq!(packed.source_keys, HashSet::from([key.clone()]));
        assert_eq!(packed.file_line_ranges[&key], [(5, 15)]);
        for text in [
            "effects.py:6",
            "class Effect:",
            "translate_production",
            "from_dict",
            "label.capitalize()",
            "def apply(",
            "raise NotImplementedError",
        ] {
            assert!(packed.text.contains(text), "missing {text}");
        }
        assert!(packed.text.contains("declaration of `Element`"));
        assert!(
            !packed.text.contains("declaration of `Effect`") && !packed.text.contains("POISON")
        );
        assert!(
            !packed.text.contains("incidental mention") && packed.text.len() <= MAX_EVIDENCE_BYTES
        );

        // A method row can authorize reading its source file, but its own
        // original label/start line must also have a visible excerpt.
        let mut code = sample_code_chunk();
        code.project_name = key.0.clone();
        code.chunk_id = key.1.clone();
        code.file_path = path.into();
        code.language = "python".into();
        code.identifier = "apply".into();
        code.start_line = 113;
        code.code_content = "def apply(self, board):\n    board.enabled = True".into();
        let mut read_from_code = RetrievalResult {
            code_chunks: vec![scored(code, 0.8)],
            ..empty_result()
        };
        let backed = pack_answer_context_with_files(query, &mut read_from_code, None, &files);
        assert_eq!(backed.file_line_ranges[&key], [(5, 15)]);
        assert!(
            backed.text.contains("effects.py:113") && backed.text.contains("board.enabled = True")
        );
        assert!(!backed.text.contains("declaration of `Effect`"));
        assert_eq!(backed.source_keys, HashSet::from([key]));
    }

    #[test]
    fn ordinary_question_reads_relevant_lines_late_in_a_returned_configuration_file() {
        let file = FileChunk {
            file_path: "settings.toml".into(),
            project_name: "app".into(),
            language: "toml".into(),
            exports: vec![],
            imports: vec![],
            purpose: None,
            summary_text: "Settings".into(),
            chunk_id: "config".into(),
            content_hash: String::new(),
            embedding_model_version: String::new(),
        };
        let key = (file.project_name.clone(), file.chunk_id.clone());
        let raw = format!(
            "{}request_timeout_seconds = 30\n",
            "# setting documentation\n".repeat(210)
        );
        let mut result = RetrievalResult {
            file_chunks: vec![scored(file, 0.7)],
            ..empty_result()
        };
        let packed = pack_answer_context_with_files(
            "How long is the request timeout?",
            &mut result,
            None,
            &HashMap::from([(key.clone(), raw)]),
        );
        assert!(packed.text.contains("request_timeout_seconds = 30"));
        assert!(
            packed.file_line_ranges[&key]
                .iter()
                .any(|&(a, b)| a <= 211 && 211 <= b)
        );
        assert!(
            !packed.file_line_ranges[&key]
                .iter()
                .any(|&(a, b)| a <= 1 && 1 <= b)
        );
    }

    #[test]
    fn hydrated_file_lists_imported_symbols_separately_from_its_declarations() {
        let file = FileChunk {
            file_path: "7_wonders/elements.py".into(),
            project_name: "7_wonders".into(),
            language: "python".into(),
            exports: vec!["Stage".into(), "BuildOption".into()],
            imports: vec![
                "dataclass from dataclasses".into(),
                "Effect from effects".into(),
            ],
            purpose: None,
            summary_text: "Elements inventory".into(),
            chunk_id: "elements".into(),
            content_hash: String::new(),
            embedding_model_version: String::new(),
        };
        let key = (file.project_name.clone(), file.chunk_id.clone());
        let raw = "from dataclasses import dataclass\nfrom effects import Effect\n\nclass Stage:\n    pass\n\nclass BuildOption:\n    pass";
        let mut result = RetrievalResult {
            file_chunks: vec![scored(file, 0.8)],
            ..empty_result()
        };
        let packed = pack_answer_context_with_files(
            "Explain Effect and Element in 7 wonders",
            &mut result,
            None,
            &HashMap::from([(key, raw.into())]),
        );
        assert!(packed.text.contains(
            "Indexed imports into this file: Effect from effects, dataclass from dataclasses"
        ));
        assert!(packed.text.contains("Indexed exports: Stage, BuildOption"));
        assert!(!packed.text.contains("class Effect"));
    }

    #[test]
    fn earlier_lookup_and_unretrieved_anchor_cannot_supply_evidence() {
        let mut old = sample_code_chunk();
        old.identifier = "PreviousDefinition".into();
        old.code_content = "class PreviousDefinition { old_payload() }".into();
        let mut elsewhere = old.clone();
        elsewhere.chunk_id = "outside".into();
        elsewhere.file_path = "outside.rs".into();
        let old_result = RetrievalResult {
            code_chunks: vec![scored(old.clone(), 1.0), scored(elsewhere, 0.9)],
            ..empty_result()
        };
        let query = "Explain the class PreviousDefinition in my_project";
        let plan = GroundingQuery::from_retrieved(query, &old_result);

        // The same project and ID now refer to a different payload in the actual result.
        let mut current = old;
        current.identifier = "CurrentDefinition".into();
        current.code_content = "class CurrentDefinition { current_payload() }".into();
        let current_key = (current.project_name.clone(), current.chunk_id.clone());
        let result = RetrievalResult {
            code_chunks: vec![scored(current, 0.9)],
            ..empty_result()
        };
        let packed = pack_context(query, &result, &plan, Some(("my_project", "outside")));
        assert!(packed.text.contains("current_payload()"));
        assert!(!packed.text.contains("old_payload") && !packed.text.contains("outside.rs"));
        assert!(packed.text.contains("retrieved code chunks for my_project"));
        assert_eq!(packed.source_keys, HashSet::from([current_key]));
        assert!(packed.exact_keys.is_empty());
    }

    #[test]
    fn anchor_and_reported_keys_agree_with_evidence_under_pressure() {
        let code_chunks = (0..18)
            .map(|i| {
                let mut c = sample_code_chunk();
                c.chunk_id = format!("id_{i:02}");
                c.identifier = format!("symbol_{i:02}");
                c.code_content = format!(
                    "fn {}() {{\n{}\n}}",
                    c.identifier,
                    "    consume_値();\n".repeat(105)
                );
                scored(c, 0.9)
            })
            .collect::<Vec<_>>();
        let anchor = code_chunks.last().unwrap().chunk.clone();
        let result = RetrievalResult {
            code_chunks,
            ..empty_result()
        };
        let packed = pack_context(
            "How does this work?",
            &result,
            &GroundingQuery::default(),
            Some((&anchor.project_name, &anchor.chunk_id)),
        );
        assert!(packed.text.find("symbol_17").unwrap() < packed.text.find("symbol_00").unwrap());
        assert_eq!(packed.text.matches("### `symbol_17`").count(), 1);
        assert_eq!(
            packed.exact_keys,
            HashSet::from([(anchor.project_name, anchor.chunk_id)])
        );
        assert!(packed.source_keys.len() < result.code_chunks.len());
        for entry in &result.code_chunks {
            let c = &entry.chunk;
            assert_eq!(
                packed.text.contains(&format!("### `{}`", c.identifier)),
                packed
                    .source_keys
                    .contains(&(c.project_name.clone(), c.chunk_id.clone()))
            );
        }
        assert!(packed.text.len() <= MAX_EVIDENCE_BYTES);
    }
}
