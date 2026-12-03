use std::collections::HashMap;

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
        let view = match kind {
            "code" | "module_doc" | "readme" | "file" => "blob",
            "folder" | "cluster" | "crate" => "tree",
            _ => return None,
        };
        let mut url = Url::parse("https://github.com").ok()?;
        {
            let mut parts = url.path_segments_mut().ok()?;
            parts.extend([owner, repo, view, &revision.commit]);
            if path.is_empty() {
                if view == "blob" {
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
        if line > 0 && view == "blob" {
            url.set_fragment(Some(&format!("L{line}")));
        }
        Some(url.into())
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
        assert!(
            sources
                .link("code-rag", "code", "../private.rs", 3)
                .is_none()
        );
    }
}
