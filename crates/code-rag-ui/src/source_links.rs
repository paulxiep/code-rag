use std::collections::HashMap;

use crate::api::SourceInfo;
use gloo_net::http::Request;
use serde::Deserialize;
use url::Url;

#[derive(Clone, Default, Deserialize)]
pub struct SourceRevisions(HashMap<String, Revision>);

#[derive(Clone, Deserialize)]
struct Revision {
    repository: String,
    commit: String,
}

impl SourceRevisions {
    pub async fn load() -> Option<Self> {
        let response = Request::get("static/source-revisions.json")
            .send()
            .await
            .ok()?;
        if !response.ok() {
            return None;
        }
        response.json().await.ok()
    }

    pub fn link(&self, project: &str, kind: &str, path: &str, line: usize) -> Option<String> {
        let view = match kind {
            "code" | "module_doc" | "readme" | "file" => "blob",
            "folder" | "cluster" | "crate" => "tree",
            _ => return None,
        };
        let mut url = self.source_url(project, path, Some(view))?;
        if line > 0 && view == "blob" {
            url.set_fragment(Some(&format!("L{line}")));
        }
        Some(url.into())
    }

    pub fn raw_file(&self, project: &str, path: &str) -> Option<String> {
        self.source_url(project, path, None).map(String::from)
    }

    fn source_url(&self, project: &str, path: &str, view: Option<&str>) -> Option<Url> {
        let revision = self.0.get(project)?;
        let (owner, repo) = revision.repository.split_once('/')?;
        for part in [owner, repo] {
            if part.is_empty()
                || part == "."
                || part == ".."
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            {
                return None;
            }
        }
        if revision.commit.len() != 40 || !revision.commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let host = if view.is_some() {
            "https://github.com"
        } else {
            "https://raw.githubusercontent.com"
        };
        let mut url = Url::parse(host).ok()?;
        {
            let mut parts = url.path_segments_mut().ok()?;
            parts.extend([owner, repo]);
            parts.extend(view);
            parts.push(&revision.commit);
            if path.is_empty() {
                if view != Some("tree") {
                    return None;
                }
            } else {
                for component in path.split('/') {
                    if matches!(component, "" | "." | "..") || component.contains('\\') {
                        return None;
                    }
                    parts.push(component);
                }
            }
        }
        Some(url)
    }

    /// Resolve only citations backed by this answer's packed source rows.
    pub fn citation(&self, sources: &[SourceInfo], text: &str, code_name: bool) -> Option<String> {
        if text.is_empty() {
            return None;
        }
        let text = text.strip_prefix("./").unwrap_or(text);
        let explicit_url = text.starts_with("https://github.com/");
        let line_suffix = text
            .rsplit_once("#L")
            .or_else(|| (!explicit_url).then(|| text.rsplit_once(':')).flatten());
        let (path, lines) = match line_suffix {
            Some((path, suffix)) if suffix.starts_with(|ch: char| ch.is_ascii_digit()) => {
                let (start, end) = suffix.split_once('-').map_or((suffix, suffix), |(a, b)| {
                    (a, b.strip_prefix('L').unwrap_or(b))
                });
                let (start, end) = (start.parse::<usize>().ok()?, end.parse::<usize>().ok()?);
                if start == 0 || end < start {
                    return None;
                }
                (path, Some((start, end)))
            }
            _ => (text, None),
        };
        let path_like = lines.is_some() || path.contains(['/', '.']);
        let symbol = text.strip_suffix("()").unwrap_or(text);
        let named_symbol = (code_name
            || text != symbol
            || symbol.contains(['_', ':', '.'])
            || symbol.chars().skip(1).any(char::is_uppercase))
            && symbol
                .split("::")
                .flat_map(|part| part.split('.'))
                .all(|part| {
                    part.starts_with(|c: char| c.is_alphabetic() || c == '_')
                        && part.chars().all(|c| c.is_alphanumeric() || c == '_')
                });
        let mut destination = None;
        for source in sources {
            let file = matches!(
                source.chunk_type.as_str(),
                "code" | "file" | "module_doc" | "readme"
            );
            let path_match = if explicit_url {
                self.link(&source.project, &source.chunk_type, &source.path, 0)
                    .as_deref()
                    == Some(path)
            } else {
                source.path == path
                    || (file
                        && path_like
                        && source
                            .path
                            .strip_suffix(path)
                            .is_some_and(|prefix| prefix.ends_with('/')))
            };
            let target_line = if path_match
                && lines.is_none_or(|(a, b)| {
                    file && ((a == b && a == source.line)
                        || source
                            .visible_lines
                            .iter()
                            .any(|&(first, last)| first <= a && b <= last))
                }) {
                lines.map_or(0, |(a, _)| a)
            } else if named_symbol
                && source.chunk_type == "code"
                && source.label == symbol
                && source.line > 0
            {
                source.line
            } else {
                continue;
            };
            let mut url = self.link(
                &source.project,
                &source.chunk_type,
                &source.path,
                target_line,
            )?;
            if let Some((a, b)) = lines
                && a != b
            {
                url.push_str(&format!("-L{b}"));
            }
            if destination
                .as_ref()
                .is_some_and(|existing| existing != &url)
            {
                return None;
            }
            destination = Some(url);
        }
        destination
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_use_the_ingested_tree_and_its_path_layout() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let sources: SourceRevisions = serde_json::from_value(serde_json::json!({
            "code-rag": {"repository": "paulxiep/code-rag", "commit": commit},
            "7_wonders": {"repository":"paulxiep/portfolio", "commit":commit}
        }))
        .unwrap();
        assert_eq!(
            sources.link("code-rag", "code", "src/a #1.rs", 42),
            Some(format!(
                "https://github.com/paulxiep/code-rag/blob/{commit}/src/a%20%231.rs#L42"
            ))
        );
        assert_eq!(
            sources.link("7_wonders", "folder", "7_wonders/src", 0),
            Some(format!(
                "https://github.com/paulxiep/portfolio/tree/{commit}/7_wonders/src"
            ))
        );
        assert_eq!(
            sources.link("code-rag", "crate", "", 0),
            Some(format!(
                "https://github.com/paulxiep/code-rag/tree/{commit}"
            ))
        );
        assert!(sources.link("private", "file", "src/lib.rs", 0).is_none());
        assert_eq!(
            sources.raw_file("7_wonders", "7_wonders/effects.py"),
            Some(format!(
                "https://raw.githubusercontent.com/paulxiep/portfolio/{commit}/7_wonders/effects.py"
            ))
        );
        assert!(sources.raw_file("private", "src/lib.rs").is_none());
        assert!(sources.raw_file("code-rag", "../src/lib.rs").is_none());
        assert!(
            sources
                .link("code-rag", "code", "../private.rs", 3)
                .is_none()
        );
    }

    #[test]
    fn citations_to_read_files_require_lines_present_in_the_excerpts() {
        let sha = "0123456789abcdef0123456789abcdef01234567";
        let revisions: SourceRevisions = serde_json::from_value(serde_json::json!({
            "7_wonders":{"repository":"paulxiep/portfolio","commit":sha}
        }))
        .unwrap();
        let file: SourceInfo = serde_json::from_value(serde_json::json!({
            "type":"file","project":"7_wonders","path":"7_wonders/effects.py","label":"effects.py",
            "line":0,"relevance":0.9,"relevance_pct":90,"visible_lines":[[6,35],[103,109]]
        }))
        .unwrap();
        let url = format!("https://github.com/paulxiep/portfolio/blob/{sha}/7_wonders/effects.py");
        let resolve = |s: &str| revisions.citation(std::slice::from_ref(&file), s, true);
        assert_eq!(resolve("effects.py:6"), Some(format!("{url}#L6")));
        assert_eq!(
            resolve("7_wonders/effects.py:22-28"),
            Some(format!("{url}#L22-L28"))
        );
        assert_eq!(
            resolve(&format!("{url}#L22-L28")),
            Some(format!("{url}#L22-L28"))
        );
        assert!(resolve("effects.py:36").is_none());
        assert!(resolve("effects.py:28-105").is_none());
        assert!(resolve("elsewhere/effects.py:22").is_none());
        assert!(resolve(&format!("{url}#L99")).is_none());
        let mut nested = file;
        nested.path = "crates/demo/src/deep/effects.py".into();
        let cited = |token: &str| revisions.citation(std::slice::from_ref(&nested), token, true);
        assert!(cited("demo/src/deep/effects.py:22").is_some());
        assert!(cited("emo/src/deep/effects.py:22").is_none());
        assert!(cited("other/src/deep/effects.py:22").is_none());
    }
}
