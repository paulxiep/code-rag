//! Project scoping and named source matches within a single retrieval result.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use code_rag_types::{CodeChunk, FileChunk};
use regex::Regex;

use crate::retriever::RetrievalResult;

#[derive(Debug, Default)]
pub struct Grounding {
    pub code: Vec<CodeChunk>,
    pub files: Vec<FileChunk>,
    pub notes: Vec<String>,
}

#[derive(Debug, Default)]
pub struct GroundingQuery {
    projects: Vec<String>,
    terms: Vec<String>,
    /// Names explicitly requested as symbols, distinct from potential prose terms.
    explicit_symbols: BTreeSet<String>,
    /// Languages used as declaration modifiers, used to order homonyms.
    languages: BTreeSet<String>,
}

static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\pL\pN]+").unwrap());
static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z0-9_]+(?:(?:::|[./\\-])[A-Za-z0-9_]+)*").unwrap());

fn project_mentions<'a>(
    query: &str,
    projects: impl IntoIterator<Item = &'a str>,
) -> Vec<(usize, usize, String)> {
    let words: Vec<_> = WORD.find_iter(query).collect();
    let mut matches: BTreeMap<(usize, usize), BTreeSet<&str>> = BTreeMap::new();
    for project in projects {
        let name: Vec<_> = WORD.find_iter(project).collect();
        if name.is_empty() {
            continue;
        }
        for window in words.windows(name.len()) {
            if !window
                .iter()
                .zip(&name)
                .all(|(a, b)| a.as_str().eq_ignore_ascii_case(b.as_str()))
            {
                continue;
            }
            let start = window[0].start();
            let end = window[window.len() - 1].end();
            let is_joiner = |c: char| c == '_' || c == '-';
            if query[..start].ends_with(is_joiner)
                || query[end..].starts_with(is_joiner)
                || !window.windows(2).all(|w| {
                    query[w[0].end()..w[1].start()]
                        .chars()
                        .all(|c| c.is_whitespace() || is_joiner(c))
                })
            {
                continue;
            }
            matches.entry((start, end)).or_default().insert(project);
        }
    }
    // A longer project name owns its phrase. If two projects share a normalized
    // alias, only their actual spelling resolves the ambiguity.
    let mut result = Vec::new();
    for (&(s, e), names) in &matches {
        if matches
            .keys()
            .any(|&(a, b)| a <= s && e <= b && (a, b) != (s, e))
        {
            continue;
        }
        let exact: Vec<_> = names
            .iter()
            .filter(|n| n.eq_ignore_ascii_case(&query[s..e]))
            .collect();
        let project = if exact.len() == 1 {
            Some(*exact[0])
        } else if names.len() == 1 {
            names.first().copied()
        } else {
            None
        };
        if let Some(p) = project {
            result.push((s, e, p.to_owned()));
        }
    }
    result
}

fn declaration_cue(s: &str) -> bool {
    matches!(
        s,
        "class"
            | "struct"
            | "enum"
            | "trait"
            | "interface"
            | "function"
            | "method"
            | "symbol"
            | "identifier"
            | "type"
            | "constant"
            | "macro"
    )
}

fn prose(s: &str) -> bool {
    const WORDS: &str = "a an the is are was and or as of on for from by into with in to at i it me this that these those what which who why how where does do can show explain find compare describe tell when between work works used defined named called";
    WORDS
        .split_ascii_whitespace()
        .any(|word| s.eq_ignore_ascii_case(word))
}

fn file_term(s: &str) -> bool {
    const EXTENSIONS: &str =
        "rs py js jsx ts tsx go c cpp h hpp cs java rb sh json yaml yml toml md";
    s.contains(['/', '\\'])
        || s.rsplit_once('.')
            .is_some_and(|(_, ext)| EXTENSIONS.split_ascii_whitespace().any(|x| x == ext))
}

fn language_name(term: &str) -> bool {
    const LANGUAGES: &str = "rust python go ruby javascript typescript java kotlin swift scala c cpp csharp php lua bash shell dart elixir julia haskell sql";
    LANGUAGES
        .split_ascii_whitespace()
        .any(|name| term.eq_ignore_ascii_case(name))
}

impl GroundingQuery {
    /// Only names present among the returned rows can constrain this request.
    pub fn from_retrieved(query: &str, result: &RetrievalResult) -> Self {
        let mut projects = BTreeSet::new();
        macro_rules! collect_projects {
            ($($arm:ident),+) => {
                $(projects.extend(result.$arm.iter().map(|s| s.chunk.project_name.as_str()));)+
            };
        }
        collect_projects!(
            code_chunks,
            file_chunks,
            readme_chunks,
            crate_chunks,
            module_doc_chunks,
            folder_chunks,
            cluster_chunks
        );
        Self::new(query, projects)
    }

    fn new<'a>(query: &str, projects: impl IntoIterator<Item = &'a str>) -> Self {
        let mentions = project_mentions(query, projects);
        let mut plan = Self::default();
        for (_, _, name) in &mentions {
            if !plan.projects.contains(name) {
                plan.projects.push(name.clone());
            }
        }
        let tokens: Vec<_> = NAME.find_iter(query).collect();
        let mut consumed_cue = None;
        for (i, m) in tokens.iter().enumerate() {
            if mentions
                .iter()
                .any(|(start, end, _)| m.start() >= *start && m.end() <= *end)
            {
                continue;
            }
            let term = m.as_str();
            let before = &query[..m.start()];
            let after = &query[m.end()..];
            let quoted = before.ends_with('`') && after.starts_with('`');
            // Backticks can delimit a name within a phrase such as "module
            // `board`". Commas and other list boundaries start a new phrase.
            let same_phrase = |gap: &str| gap.chars().all(|ch| matches!(ch, ' ' | '\t' | '`'));
            let prev = i
                .checked_sub(1)
                .filter(|j| Some(*j) != consumed_cue)
                .and_then(|j| tokens.get(j))
                .filter(|w| same_phrase(&query[w.end()..m.start()]))
                .map(|w| w.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let next = tokens
                .get(i + 1)
                .filter(|w| same_phrase(&query[m.end()..w.start()]))
                .map(|w| w.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let cue = declaration_cue(&prev) || declaration_cue(&next);
            let module = prev == "module" || next == "module" || prev == "file" || next == "file";
            if !quoted
                && (declaration_cue(&next) || matches!(next.as_str(), "module" | "file"))
                && language_name(term)
            {
                plan.languages.insert(term.to_ascii_lowercase());
                continue;
            }
            let code_style = term.contains(['_', '.'])
                || term.contains("::")
                || after.starts_with('(')
                || term.bytes().skip(1).any(|c| c.is_ascii_uppercase())
                    && term.bytes().any(|c| c.is_ascii_lowercase());
            if !quoted
                && (prose(term)
                    || declaration_cue(&term.to_ascii_lowercase())
                    || matches!(term, "module" | "file"))
            {
                continue;
            }
            // Ordinary capitals may lead to a real declaration or module. Only
            // explicit symbol syntax or corroborating module evidence supports a negative.
            if !(quoted || cue || module || code_style || term.starts_with(char::is_uppercase)) {
                continue;
            }
            // In "the render macro transforms ...", the suffix belongs to
            // render. It must not also introduce "transforms" as a second name.
            if declaration_cue(&next) || matches!(next.as_str(), "module" | "file") {
                consumed_cue = Some(i + 1);
            }
            // A word before "class"/"trait" may be a language or adjective.
            // Mention a missing name only when the wording requests a symbol.
            if !file_term(term)
                && (quoted
                    || declaration_cue(&prev)
                    || prev == "the" && declaration_cue(&next)
                    || code_style)
                && !module
            {
                plan.explicit_symbols.insert(term.to_string());
            }
            if plan.terms.iter().any(|t| t == term) {
                continue;
            }
            plan.terms.push(term.to_owned());
            if plan.terms.len() == 8 {
                break;
            }
        }
        plan
    }

    fn accepts_project(&self, project: &str) -> bool {
        self.projects.is_empty() || self.projects.iter().any(|name| name == project)
    }

    pub fn scope_results(&self, result: &mut RetrievalResult) {
        if self.projects.is_empty() {
            return;
        }
        result
            .code_chunks
            .retain(|s| self.accepts_project(&s.chunk.project_name));
        result
            .file_chunks
            .retain(|s| self.accepts_project(&s.chunk.project_name));
        result
            .readme_chunks
            .retain(|s| self.accepts_project(&s.chunk.project_name));
        result
            .folder_chunks
            .retain(|s| self.accepts_project(&s.chunk.project_name));
        result
            .module_doc_chunks
            .retain(|s| self.accepts_project(&s.chunk.project_name));
        result
            .crate_chunks
            .retain(|s| self.accepts_project(&s.chunk.project_name));
        result
            .cluster_chunks
            .retain(|s| self.accepts_project(&s.chunk.project_name));
    }

    /// Highlight requested declarations and files already returned by this search.
    /// A code chunk's identifier describes its declaration; a file name or a
    /// reference inside a snippet does not establish a separate declaration.
    pub fn ground_retrieved(&self, result: &RetrievalResult) -> Grounding {
        self.ground_with_file_lines(result, &BTreeSet::new())
    }

    pub(crate) fn requested_names(&self) -> &[String] {
        &self.terms
    }

    /// A declaration shown in a retrieved file is also evidence, even if the
    /// chunker did not return a separate code row for that declaration.
    pub(crate) fn ground_with_file_lines(
        &self,
        result: &RetrievalResult,
        shown: &BTreeSet<(String, String)>,
    ) -> Grounding {
        let mut found = Grounding::default();
        if !self.projects.is_empty() {
            found
                .notes
                .push(format!("Requested projects: {}.", self.projects.join(", ")));
        }
        if self.terms.is_empty() {
            return found;
        }
        let candidates: Vec<_> = result
            .code_chunks
            .iter()
            .map(|s| &s.chunk)
            .filter(|c| self.accepts_project(&c.project_name))
            .collect();
        let files: Vec<_> = result
            .file_chunks
            .iter()
            .map(|s| &s.chunk)
            .filter(|f| self.accepts_project(&f.project_name))
            .collect();
        let mut code_ids = BTreeSet::new();
        let mut file_ids = BTreeSet::new();
        for term in &self.terms {
            let mut decls: Vec<_> = candidates
                .iter()
                .copied()
                .filter(|c| exact_declaration(term, c, &candidates))
                .collect();
            // Otherwise keep the order returned by retrieval for equally named rows.
            decls.sort_by_key(|c| !self.languages.contains(&c.language));
            let paths: Vec<_> = files
                .iter()
                .copied()
                .filter(|f| module_match(term, &f.file_path))
                .collect();
            let matching_projects: BTreeSet<_> = decls
                .iter()
                .map(|c| &c.project_name)
                .chain(paths.iter().map(|f| &f.project_name))
                .collect();
            let projects: Vec<_> = if self.projects.is_empty() {
                if matching_projects.is_empty()
                    && self.explicit_symbols.contains(term)
                    && !shown.iter().any(|(_, name)| name == term)
                {
                    found.notes.push(missing_declaration(term, None));
                }
                if matching_projects.len() != 1 {
                    continue;
                }
                matching_projects.into_iter().collect()
            } else {
                self.projects.iter().collect()
            };
            for project in projects {
                let mut declarations = decls
                    .iter()
                    .copied()
                    .filter(|c| &c.project_name == project)
                    .peekable();
                let mut modules = paths
                    .iter()
                    .copied()
                    .filter(|c| &c.project_name == project)
                    .peekable();
                let absent = declarations.peek().is_none();
                if absent
                    && !shown.contains(&(project.clone(), term.clone()))
                    && !self.projects.is_empty()
                    && !file_term(term)
                    && !modules
                        .peek()
                        .is_some_and(|f| term.contains('.') && path_ends_with(&f.file_path, term))
                    && (self.explicit_symbols.contains(term)
                        || term.starts_with(char::is_uppercase)
                            && term.chars().any(char::is_lowercase)
                            && modules.peek().is_some_and(|f| {
                                module_stem(&f.file_path)
                                    .strip_suffix('s')
                                    .is_some_and(|stem| stem.eq_ignore_ascii_case(term))
                            }))
                {
                    let mut note = missing_declaration(term, Some(project));
                    if let Some(module) = modules.peek() {
                        note.push_str(&format!(" The matching module is `{}`.", module.file_path));
                    }
                    found.notes.push(note);
                }
                for c in declarations.take(3) {
                    if code_ids.insert((&c.project_name, &c.chunk_id)) {
                        found.code.push(c.clone());
                    }
                }
                for f in modules.take(3) {
                    if file_ids.insert((&f.project_name, &f.chunk_id)) {
                        found.files.push(f.clone());
                    }
                }
            }
        }
        if self.projects.is_empty() {
            // Independent names that each resolve in a different repository do
            // not establish a common owner for the user's question.
            let owners: BTreeSet<_> = found
                .code
                .iter()
                .map(|c| &c.project_name)
                .chain(found.files.iter().map(|f| &f.project_name))
                .collect();
            if owners.len() > 1 {
                return Grounding::default();
            }
        }
        found
    }
}

fn missing_declaration(term: &str, project: Option<&str>) -> String {
    let scope = project.map(|p| format!(" for {p}")).unwrap_or_default();
    format!("The retrieved code chunks{scope} do not include an exact declaration of `{term}`.")
}

fn path_ends_with(path: &str, suffix: &str) -> bool {
    path == suffix
        || path
            .strip_suffix(suffix)
            .is_some_and(|prefix| prefix.ends_with('/'))
}

fn module_stem(path: &str) -> &str {
    let basename = crate::file::module_name_of(path);
    if matches!(basename, "mod" | "__init__" | "index") {
        path.rsplit('/').nth(1).unwrap_or(basename)
    } else {
        basename
    }
}

fn module_match(term: &str, path: &str) -> bool {
    let path = path.replace('\\', "/");
    let term = term.replace('\\', "/");
    if term.contains(['.', '/']) && path_ends_with(&path, &term) {
        return true;
    }
    if term.contains(['.', '/', ':']) {
        return false;
    }
    let stem = module_stem(&path);
    stem.eq_ignore_ascii_case(&term)
        || stem
            .strip_suffix('s')
            .is_some_and(|singular| singular.eq_ignore_ascii_case(&term))
}

fn exact_declaration(term: &str, chunk: &CodeChunk, candidates: &[&CodeChunk]) -> bool {
    if file_term(term) || chunk.node_type == "impl_item" {
        return false;
    }
    if chunk.identifier == term {
        return true;
    }
    let name = term.replace("::", ".");
    let Some((prefix, leaf)) = name.rsplit_once('.') else {
        return false;
    };
    if chunk.identifier != leaf {
        return false;
    }
    let mut components: Vec<_> = chunk.file_path.split(['/', '\\']).collect();
    if let Some(last) = components.pop() {
        let stem = crate::file::module_name_of(last);
        if !matches!(stem, "mod" | "__init__" | "index") {
            components.push(stem);
        }
    }
    let prefix: Vec<_> = prefix.split('.').collect();
    if components.ends_with(&prefix) {
        return true;
    }
    // Python methods and Rust impl members can be stored under the method's
    // short name. Verify the owner from an enclosing retrieved declaration.
    candidates.iter().any(|parent| {
        Some(&parent.identifier.as_str()) == prefix.last()
            && components.ends_with(&prefix[..prefix.len() - 1])
            && parent.project_name == chunk.project_name
            && parent.file_path == chunk.file_path
            && parent.start_line < chunk.start_line
            && chunk.start_line - parent.start_line < parent.code_content.lines().count()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn code(project: &str, path: &str, id: &str, line: usize, source: &str) -> CodeChunk {
        serde_json::from_value(json!({
            "project_name": project, "file_path": path, "chunk_id": format!("{id}-{line}"),
            "identifier": id, "language": "python", "node_type": "class_definition",
            "code_content": source, "start_line": line, "docstring": null,
            "content_hash": "", "embedding_model_version": ""
        }))
        .unwrap()
    }

    fn file(project: &str, path: &str) -> FileChunk {
        serde_json::from_value(json!({
            "project_name": project, "file_path": path, "chunk_id": path, "language": "python",
            "exports": [], "imports": [], "purpose": null, "summary_text": "File summary",
            "content_hash": "", "embedding_model_version": ""
        }))
        .unwrap()
    }

    fn retrieved(code: &[CodeChunk], files: &[FileChunk]) -> RetrievalResult {
        use crate::intent::QueryIntent;
        use crate::retriever::ScoredChunk;
        RetrievalResult {
            code_chunks: code
                .iter()
                .cloned()
                .map(|chunk| ScoredChunk { chunk, score: 0.8 })
                .collect(),
            file_chunks: files
                .iter()
                .cloned()
                .map(|chunk| ScoredChunk { chunk, score: 0.7 })
                .collect(),
            folder_chunks: vec![],
            module_doc_chunks: vec![],
            cluster_chunks: vec![],
            readme_chunks: vec![],
            crate_chunks: vec![],
            intent: QueryIntent::Implementation,
        }
    }

    #[test]
    fn compares_the_named_projects_and_respects_boundaries_and_normalization_collisions() {
        let projects = ["7_wonders", "game", "game-server", "foo-bar", "foo_bar"];
        assert_eq!(
            GroundingQuery::new("Compare 7 wonders vs game server", projects).projects,
            ["7_wonders", "game-server"]
        );
        assert!(
            GroundingQuery::new("Where is foo bar mentioned in endgame?", projects)
                .projects
                .is_empty()
        );
        assert_eq!(
            GroundingQuery::new("Where is foo_bar?", projects).projects,
            ["foo_bar"]
        );
        assert!(
            GroundingQuery::new("is game-tools the same as 7/wonders?", projects)
                .projects
                .is_empty()
        );
        let p = GroundingQuery::new("Show `7_wonders/elements.py`", projects);
        assert_eq!(p.projects, ["7_wonders"]);
        assert_eq!(p.terms, ["7_wonders/elements.py"]);
    }

    #[test]
    fn checks_named_declarations_independently_of_plural_files_and_other_projects() {
        let plan = GroundingQuery::new(
            "Explain Effect and Element in 7 wonders",
            ["7_wonders", "catan"],
        );
        let defs = [
            code("7_wonders", "effects.py", "Effect", 6, "class Effect: ..."),
            code("catan", "effects.py", "Element", 6, "class Element: ..."),
            code(
                "7_wonders",
                "effects.py",
                "PerBoardElement",
                103,
                "class PerBoardElement: ...",
            ),
        ];
        let files = [
            file("7_wonders", "7_wonders/elements.py"),
            file("7_wonders", "7_wonders/effects.py"),
            file("catan", "elements.py"),
        ];
        let found = plan.ground_retrieved(&retrieved(&defs, &files));
        assert_eq!(found.code.len(), 1);
        assert_eq!(found.code[0].identifier, "Effect");
        assert_eq!(found.files.len(), 2);
        assert!(found.files.iter().all(|f| f.project_name == "7_wonders"));
        assert!(found.notes.iter().any(|n| n.contains(
            "retrieved code chunks for 7_wonders do not include an exact declaration of `Element`"
        )));
    }

    #[test]
    fn missing_from_retrieval_is_an_evidence_gap_even_when_the_declaration_exists() {
        let index = [
            code("game", "turn.py", "play", 5, "def play(): return Element()"),
            code("game", "model.py", "Element", 10, "class Element: pass"),
        ];
        let files = [file("game", "elements.py")];
        let query = "Explain the `Element` class in game";
        // The ranker returned the caller and a similarly named file. The
        // separate declaration exists in this repository but was not returned.
        let result = retrieved(&index[..1], &files);
        let found = GroundingQuery::from_retrieved(query, &result).ground_retrieved(&result);
        assert!(found.code.is_empty());
        assert_eq!(found.files.len(), 1);
        assert_eq!(found.files[0].file_path, "elements.py");
        assert_eq!(
            found.notes,
            [
                "Requested projects: game.",
                "The retrieved code chunks for game do not include an exact declaration of `Element`. The matching module is `elements.py`.",
            ]
        );
        // The same question can use the declaration when retrieval returns it.
        let result = retrieved(&index, &files);
        let found = GroundingQuery::from_retrieved(query, &result).ground_retrieved(&result);
        assert_eq!(found.code.len(), 1);
        assert_eq!(found.code[0].file_path, "model.py");
        assert_eq!(found.notes, ["Requested projects: game."]);
    }

    #[test]
    fn supports_explicit_symbols_qualified_owners_and_module_paths() {
        let plan = GroundingQuery::new(
            "Show `Board.build_wonder`, `helpers::draw`, `move_card`, module board in game",
            ["game"],
        );
        let defs = [
            code(
                "game",
                "board.py",
                "Board",
                10,
                "class Board:\n    def build_wonder():\n        pass",
            ),
            code(
                "game",
                "board.py",
                "build_wonder",
                11,
                "def build_wonder(): pass",
            ),
            code(
                "game",
                "board.py",
                "build_wonder",
                40,
                "def build_wonder(): pass",
            ),
            code("game", "helpers/mod.rs", "draw", 30, "fn draw() {}"),
            code("game", "other/mod.rs", "draw", 30, "fn draw() {}"),
        ];
        let files = [
            file("game", "src/board/__init__.py"),
            file("game", "src/keyboard/__init__.py"),
        ];
        let found = plan.ground_retrieved(&retrieved(&defs, &files));
        assert_eq!(
            found.code.iter().map(|c| c.start_line).collect::<Vec<_>>(),
            [11, 30]
        );
        assert_eq!(found.code[1].file_path, "helpers/mod.rs");
        assert_eq!(found.files.len(), 1);
        assert!(found.notes.iter().any(|n| n.contains("`move_card`")));
        assert_eq!(found.files[0].file_path, "src/board/__init__.py");
    }

    #[test]
    fn declaration_language_and_trailing_verb_do_not_become_named_sources() {
        let plan = GroundingQuery::new(
            "How does the wagon macro turn a Rust trait into a client?",
            ["compiler", "other"],
        );
        assert_eq!(plan.terms, ["wagon"]);
        let mut rust = code(
            "compiler",
            "src/macros.rs",
            "wagon",
            58,
            "pub fn wagon() {}",
        );
        rust.language = "rust".into();
        let python = code(
            "compiler",
            "python/decorators.py",
            "wagon",
            23,
            "def wagon(cls): pass",
        );
        let turn = code("other", "game.py", "turn", 10, "def turn(): pass");
        let found = plan.ground_retrieved(&retrieved(
            &[python, turn, rust],
            &[file("other", "languages/rust.rs")],
        ));
        assert_eq!(
            found
                .code
                .iter()
                .map(|c| c.language.as_str())
                .collect::<Vec<_>>(),
            ["rust", "python"]
        );
        assert!(found.files.is_empty());
        let without_wagon = retrieved(&[], &[file("other", "languages/rust.rs")]);
        assert_eq!(
            GroundingQuery::from_retrieved(
                "Explain the wagon macro in a Rust trait",
                &without_wagon
            )
            .ground_retrieved(&without_wagon)
            .notes,
            ["The retrieved code chunks do not include an exact declaration of `wagon`."]
        );
        assert_eq!(
            GroundingQuery::new("Show Python class Handler", []).terms,
            ["Handler"]
        );
        assert_eq!(
            GroundingQuery::new("Show the `Rust` trait", []).terms,
            ["Rust"]
        );
    }

    #[test]
    fn module_cues_stop_at_list_boundaries() {
        let plan = GroundingQuery::new(
            "Show function foo, module `board`; `helpers::missing`, file other.py in game",
            ["game"],
        );
        let found = plan.ground_retrieved(&retrieved(&[], &[]));
        for symbol in ["foo", "helpers::missing"] {
            assert!(
                found
                    .notes
                    .iter()
                    .any(|n| n.contains(&format!("`{symbol}`")))
            );
        }
        assert!(
            !found
                .notes
                .iter()
                .any(|n| n.contains("`board`") || n.contains("`other.py`"))
        );
        let bare = GroundingQuery::new("Show foo, module board in game", ["game"]);
        assert_eq!(bare.terms, ["board"]);
    }

    #[test]
    fn generic_capitals_or_ambiguous_names_do_not_prove_absence() {
        let defs = [
            code("alpha", "a.py", "Shared", 3, "class Shared: ..."),
            code("beta", "b.py", "Shared", 7, "class Shared: ..."),
        ];
        let unscoped = GroundingQuery::new("Explain Shared and Missing", ["alpha", "beta"])
            .ground_retrieved(&retrieved(&defs, &[]));
        assert!(unscoped.code.is_empty() && unscoped.notes.is_empty());
        let explicit =
            GroundingQuery::new("Explain a Rust trait and HTTP in alpha", ["alpha", "beta"])
                .ground_retrieved(&retrieved(&defs, &[]));
        assert_eq!(explicit.notes.len(), 1);
        let explicit = GroundingQuery::new("Compare `Shared` in alpha and beta", ["alpha", "beta"])
            .ground_retrieved(&retrieved(&defs, &[]));
        assert_eq!(explicit.code.len(), 2);
        assert_eq!(explicit.notes.len(), 1);
    }
}
