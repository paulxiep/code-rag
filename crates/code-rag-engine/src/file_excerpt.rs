//! Read bounded, line-addressable excerpts from a retrieved file.
use std::cmp::Reverse;
use std::sync::LazyLock;

use regex::Regex;

static DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"^\s*(?:(?:export|default|pub(?:\([^)]*\))?|public|private|protected|abstract|async|static|unsafe|final|sealed|open)\s+)*(class|def|fn|function|interface|trait|struct|enum|type|module|const|let|func)(?:\s+\([^)]*\))?\s+([\pL_][\pL\pN_]*)"
).unwrap()
});

pub(crate) struct FileExcerpt {
    pub text: String,
    pub ranges: Vec<(usize, usize)>,
    pub names: Vec<String>,
}

struct Definition<'a> {
    line: usize,
    name: &'a str,
    interface: bool,
}

fn definitions<'a>(lines: &[&'a str], language: &str) -> Vec<Definition<'a>> {
    let mut result = Vec::new();
    if !matches!(
        language,
        "python"
            | "rust"
            | "go"
            | "javascript"
            | "typescript"
            | "tsx"
            | "jsx"
            | "ruby"
            | "java"
            | "c"
            | "cpp"
            | "csharp"
            | "kotlin"
            | "swift"
            | "php"
    ) {
        return result;
    }
    let mut multiline: Option<&str> = None;
    for (line, raw) in lines.iter().enumerate() {
        let text = raw.trim_start();
        if let Some(end) = multiline {
            if text.contains(end) {
                multiline = None;
            }
            continue;
        }
        if text.starts_with("//") || text.starts_with('#') {
            continue;
        }
        let delimiters: &[(&str, &str)] = if language == "python" {
            &[("\"\"\"", "\"\"\""), ("'''", "'''")]
        } else {
            &[("/*", "*/")]
        };
        for &(start, end) in delimiters {
            if let Some((_, remainder)) = text.split_once(start)
                && !remainder.contains(end)
            {
                multiline = Some(end);
                break;
            }
        }
        if let Some(caps) = DECLARATION.captures(raw) {
            let kind = caps.get(1).unwrap().as_str();
            result.push(Definition {
                line,
                name: caps.get(2).unwrap().as_str(),
                interface: matches!(kind, "trait" | "interface")
                    || kind == "type" && text.contains(" interface"),
            });
        }
    }
    result
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Choose actual declaration blocks before mentions elsewhere. Every numbered
/// range is contiguous and contains only complete lines copied from this file.
pub(crate) fn excerpt(
    text: &str,
    path: &str,
    language: &str,
    exports: &[String],
    names: &[String],
    terms: &[String],
    cap: usize,
) -> Option<FileExcerpt> {
    let lines: Vec<_> = text.lines().collect();
    if lines.is_empty() {
        return None;
    }
    let declarations = definitions(&lines, language);
    let mut ranked: Vec<_> = declarations.iter().collect();
    let named = |name: &str| names.iter().any(|term| term == name);
    let topic_hits = |line: &str| {
        let lower = line.to_lowercase();
        terms.iter().filter(|w| lower.contains(w.as_str())).count()
    };
    let topic = lines
        .iter()
        .enumerate()
        .max_by_key(|(i, s)| (topic_hits(s), Reverse(*i)))
        .map(|(i, s)| (i, topic_hits(s)))?;
    ranked.sort_by_cached_key(|d| {
        let words = crate::text::tokenize(&crate::text::split_camel_case(d.name));
        let hits = terms.iter().filter(|t| words.contains(t)).count();
        (
            !named(d.name),
            Reverse(hits),
            !d.interface,
            !exports.iter().any(|s| s == d.name),
            indent(lines[d.line]),
            d.line,
        )
    });
    let mut windows = Vec::new();
    if !ranked.first().is_some_and(|d| named(d.name)) && text.len() + path.len() + 80 <= cap {
        windows.push((0, lines.len()));
    } else {
        let exact = ranked.iter().take_while(|d| named(d.name)).count();
        if exact == 0
            && topic.1 > 0
            && !ranked.first().is_some_and(|d| {
                let words = crate::text::tokenize(&crate::text::split_camel_case(d.name));
                terms.iter().any(|w| words.contains(w))
            })
        {
            windows.push((topic.0.saturating_sub(2), (topic.0 + 18).min(lines.len())));
        }
        for d in ranked
            .into_iter()
            .take(if exact > 0 { exact.min(3) } else { 2 })
        {
            let mut start = d.line;
            while start > 0
                && ["//", "#[", "@"]
                    .iter()
                    .any(|p| lines[start - 1].trim_start().starts_with(*p))
            {
                start -= 1;
            }
            let level = indent(lines[d.line]);
            let mut end = if language == "python" {
                (d.line + 1..lines.len())
                    .find(|&i| !lines[i].trim().is_empty() && indent(lines[i]) <= level)
                    .unwrap_or(lines.len())
            } else {
                declarations
                    .iter()
                    .find(|next| next.line > d.line && indent(lines[next.line]) <= level)
                    .map_or(lines.len(), |next| next.line)
            };
            while end > d.line + 1 && lines[end - 1].trim().is_empty() {
                end -= 1;
            }
            if !windows.iter().any(|&(s, e)| s <= d.line && d.line < e) {
                windows.push((start, end));
            }
        }
    }
    if windows.is_empty() {
        windows.push((topic.0.saturating_sub(2), lines.len()));
    }
    let mut out = FileExcerpt {
        text: String::new(),
        ranges: vec![],
        names: vec![],
    };
    for (i, &(start, end)) in windows.iter().enumerate() {
        let limit = cap.saturating_sub(out.text.len()) / (windows.len() - i);
        let mut body = String::new();
        let mut last = start;
        for (offset, line) in lines[start..end].iter().enumerate() {
            let n = start + offset + 1;
            let header = format!(
                "### `{path}:{}` (lines {}–{n})\n```{language}\n",
                start + 1,
                start + 1
            );
            if 2 + header.len() + body.len() + line.len() + 1 + 3 > limit {
                break;
            }
            body.push_str(line);
            body.push('\n');
            last = n;
        }
        if body.trim().is_empty() {
            continue;
        }
        if !out.text.is_empty() {
            out.text.push_str("\n\n");
        }
        let target = declarations
            .iter()
            .find(|d| d.line >= start && d.line < last && named(d.name))
            .map_or(start + 1, |d| d.line + 1);
        out.text.push_str(&format!(
            "### `{path}:{target}` (lines {}–{last})\n```{language}\n{body}```",
            start + 1
        ));
        out.ranges.push((start + 1, last));
        out.names.extend(
            declarations
                .iter()
                .filter(|d| d.line >= start && d.line < last && named(d.name))
                .map(|d| d.name.to_owned()),
        );
    }
    (!out.ranges.is_empty()).then_some(out)
}
