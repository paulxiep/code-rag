use leptos::html::Textarea;
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

#[cfg(not(feature = "standalone"))]
use crate::api;
use crate::api::{ChatResponse, SourceInfo};
use crate::components::{IntentBadge, SourcesPanel};

const SUGGESTIONS: &[&str] = &[
    "How does intent classification gate which retrieval arms run?",
    "Why use dual-vector chunks (signature + body) instead of one?",
    "How does graph RAG protect call-graph chunks from reranker demotion?",
    "How does the Caravan compiler emit docker-compose overrides?",
    "How does the wagon macro turn a Rust trait into an HTTP client and server pair?",
    "Why is invoice confidence computed from validation rules instead of LLM self-report?",
    "Why split agents into three tiers instead of a continuous spectrum?",
    "Explain Effect and Element in 7 wonders",
];

/// A single message in the chat history.
#[derive(Clone)]
enum ChatMessage {
    User(String),
    Assistant(AssistantMessage),
    Error(String),
}

#[derive(Clone)]
struct AssistantMessage {
    response: ChatResponse,
}

#[component]
pub fn ChatView(#[allow(unused_variables)] api_base: String) -> impl IntoView {
    let (messages, set_messages) = signal(Vec::<ChatMessage>::new());
    let (pending_sources, set_pending_sources) = signal(None::<Vec<SourceInfo>>);
    let (activity, set_activity) = signal(String::new());
    let (input, set_input) = signal(String::new());
    let (loading, set_loading) = signal(false);
    let textarea_ref = NodeRef::<Textarea>::new();
    #[cfg(feature = "standalone")]
    let search_index = expect_context::<crate::SearchIndex>();
    #[cfg(feature = "standalone")]
    let revisions = expect_context::<LocalResource<crate::source_links::SourceRevisions>>();

    // Stash api_base in a Copy handle so `on_submit` stays Copy in both
    // standalone and non-standalone builds (the latter would otherwise
    // capture a String and need cloning at every call site).
    #[cfg(not(feature = "standalone"))]
    let api_base_submit = StoredValue::new(api_base.clone());

    let submit = move |request: crate::ChatInput| {
        if request.query.is_empty() || loading.get() {
            return;
        }

        set_input.set(String::new());
        set_activity.set("Finding sources".into());
        set_loading.set(true);
        set_messages.update(|msgs| msgs.push(ChatMessage::User(request.query.clone())));
        #[cfg(not(feature = "standalone"))]
        let base = api_base_submit.get_value();

        spawn_local(async move {
            // Paint the submitted question before retrieval or model initialization.
            gloo_timers::future::TimeoutFuture::new(0).await;
            #[cfg(feature = "standalone")]
            let prepared = async {
                let (index, classifier) = search_index.await?;
                let embedding = crate::embedder::embed_query(&request.query).await?;
                let pinned_sources = revisions.await;
                crate::standalone_api::prepare_chat(
                    &request,
                    &embedding,
                    &index,
                    &classifier,
                    &pinned_sources,
                )
                .await
            }
            .await;
            #[cfg(not(feature = "standalone"))]
            let prepared = api::prepare_chat(&base, &request.query).await;

            let message = match prepared {
                Ok(prepared) => {
                    set_pending_sources.set(Some(prepared.sources.clone()));
                    set_activity.set("Waiting for local answer model".into());
                    let answer = crate::generator::generate(&prepared.prompt, move |message| {
                        set_activity.set(message);
                    })
                    .await
                    .unwrap_or_else(|e| {
                        format!("Local generation failed: {e}\n\nYou can still inspect the retrieved sources.")
                    });
                    ChatMessage::Assistant(AssistantMessage {
                        response: ChatResponse {
                            answer,
                            sources: prepared.sources,
                            intent: prepared.intent,
                        },
                    })
                }
                Err(e) => ChatMessage::Error(e),
            };
            set_messages.update(|msgs| msgs.push(message));
            set_pending_sources.set(None);
            set_activity.set(String::new());
            set_loading.set(false);
            scroll_to_bottom();
        });
    };
    let on_submit = move || submit(crate::ChatInput::typed(&input.get()));

    // R5: submit queries queued by the topology view (click-a-node). Waits out
    // an in-flight query — the effect re-runs when `loading` flips false.
    #[cfg(feature = "standalone")]
    {
        let pending = use_context::<crate::PendingQuery>().expect("PendingQuery context missing");
        Effect::new(move |_| {
            if pending.0.get().is_none() || loading.get() {
                return;
            }
            let Some(chat) = pending.0.get_untracked() else {
                return;
            };
            pending.0.set(None);
            submit(chat);
        });
    }

    view! {
        <div class="chat-container">
            <Show
                when=move || !messages.get().is_empty()
                fallback=move || {
                    view! {
                        <div class="empty-state">
                            <h2>"Ask about the codebase"</h2>
                            <p>"Try one of these:"</p>
                            <div class="suggestion-chips">
                                {SUGGESTIONS.iter().map(|&q| {
                                    view! {
                                        <button
                                            class="suggestion-chip"
                                            on:click=move |_| {
                                                set_input.set(q.to_string());
                                                if let Some(ta) = textarea_ref.get() {
                                                    let _ = ta.focus();
                                                }
                                            }
                                        >
                                            {q}
                                        </button>
                                    }
                                }).collect_view()}
                            </div>
                        </div>
                    }
                }
            >
                <For
                    each=move || {
                        messages
                            .get()
                            .into_iter()
                            .enumerate()
                            .collect::<Vec<_>>()
                    }
                    key=|(i, _)| *i
                    let:entry
                >
                    {move || {
                        let (_, msg) = entry.clone();
                        match msg {
                            ChatMessage::User(text) => {
                                view! {
                                    <div class="message user">
                                        <span class="message-label">"You"</span>
                                        <div class="message-bubble">{text}</div>
                                    </div>
                                }
                                    .into_any()
                            }
                            ChatMessage::Assistant(am) => {
                                let resp = am.response;
                                let intent = resp.intent.clone();
                                let sources = resp.sources.clone();
                                #[cfg(feature = "standalone")]
                                let answer_html = revisions.with(|revs| {
                                    render_answer(&resp.answer, Some(&|text, code| revs.as_ref()?.citation(&sources, text, code)))
                                });
                                #[cfg(not(feature = "standalone"))]
                                let answer_html = render_answer(&resp.answer, None);
                                view! {
                                    <div class="message assistant">
                                        <span class="message-label">
                                            "Assistant "
                                            <IntentBadge intent=intent />
                                        </span>
                                        <div class="message-bubble" inner_html=answer_html></div>
                                        <SourcesPanel sources=sources />
                                    </div>
                                }
                                    .into_any()
                            }
                            ChatMessage::Error(e) => {
                                view! {
                                    <div class="message assistant">
                                        <span class="message-label">"Error"</span>
                                        <div class="message-bubble">{e}</div>
                                    </div>
                                }
                                    .into_any()
                            }
                        }
                    }}
                </For>
                <Show when=move || loading.get()>
                    <div class="message assistant">
                        <span class="message-label">"Assistant"</span>
                        <div class="message-bubble">
                            <span class="loading-dots">{move || activity.get()}</span>
                        </div>
                        {move || pending_sources.get().map(|sources| view! { <SourcesPanel sources=sources /> })}
                    </div>
                </Show>
            </Show>
        </div>

        <div class="chat-input">
            <div class="input-row">
                <textarea
                    node_ref=textarea_ref
                    rows="2"
                    placeholder="Ask about the codebase..."
                    prop:value=move || input.get()
                    on:input=move |ev| {
                        let target = event_target::<web_sys::HtmlTextAreaElement>(&ev);
                        set_input.set(target.value());
                    }
                    on:keydown=move |ev: web_sys::KeyboardEvent| {
                        if ev.key() == "Enter" && !ev.shift_key() {
                            ev.prevent_default();
                            on_submit();
                        }
                    }
                    disabled=move || loading.get()
                />
                <button
                    class="send-btn"
                    on:click=move |_| on_submit()
                    disabled=move || loading.get() || input.get().trim().is_empty()
                >
                    "Send"
                </button>
            </div>
        </div>
    }
}

type CitationResolver<'a> = dyn Fn(&str, bool) -> Option<String> + 'a;

/// Standalone answers link only to sources in their own retrieved evidence.
fn render_answer(md: &str, citation: Option<&CitationResolver<'_>>) -> String {
    use pulldown_cmark::{Event, Tag, TagEnd};
    // Resolve relative destinations the way a browser does before checking their
    // scheme. Keep Markdown link text and image labels even if the URL is unsafe.
    let base = url::Url::parse("https://example.invalid/").unwrap();
    let mut links = Vec::new();
    let mut image_depth = 0;
    let mut code_block = false;
    let parser = pulldown_cmark::Parser::new_ext(md, pulldown_cmark::Options::ENABLE_TABLES);
    let mut events = Vec::new();
    for event in pulldown_cmark::TextMergeStream::new(parser) {
        match event {
            Event::Html(text) | Event::InlineHtml(text) => events.push(Event::Text(text)),
            Event::Start(tag @ Tag::Link { .. }) => {
                links.push((events.len(), tag));
            }
            Event::End(TagEnd::Link) => {
                let Some((start, tag)) = links.pop() else {
                    continue;
                };
                if let Tag::Link { ref dest_url, .. } = tag
                    && links.is_empty()
                    && image_depth == 0
                {
                    if let Some(resolve) = citation {
                        let mut label = String::new();
                        for part in &events[start..] {
                            match part {
                                Event::Text(s) | Event::Code(s) => label.push_str(s),
                                Event::SoftBreak | Event::HardBreak => label.push(' '),
                                _ => {}
                            }
                        }
                        if let Some(url) = markdown_citation(resolve, dest_url, label.trim()) {
                            events.insert(start, citation_start(&url));
                            events.push(Event::InlineHtml("</a>".into()));
                        }
                    } else if base
                        .join(dest_url)
                        .is_ok_and(|u| matches!(u.scheme(), "https" | "http"))
                    {
                        events.insert(start, Event::Start(tag));
                        events.push(event);
                    }
                }
            }
            Event::Start(Tag::Image { .. }) => image_depth += 1,
            Event::End(TagEnd::Image) => image_depth -= 1,
            Event::Start(Tag::CodeBlock(_)) => {
                code_block = true;
                events.push(event);
            }
            Event::End(TagEnd::CodeBlock) => {
                code_block = false;
                events.push(event);
            }
            Event::Code(ref label) if links.is_empty() && image_depth == 0 => {
                if let Some(url) = citation.and_then(|resolve| resolve(label, true)) {
                    push_citation(&mut events, event, &url);
                } else {
                    events.push(event);
                }
            }
            Event::Text(text) if links.is_empty() && !code_block && image_depth == 0 => {
                if let Some(resolve) = citation {
                    link_prose(&mut events, text, resolve);
                } else {
                    events.push(Event::Text(text));
                }
            }
            other => events.push(other),
        }
    }
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events.into_iter());
    html
}

fn markdown_citation(
    resolve: &CitationResolver<'_>,
    destination: &str,
    label: &str,
) -> Option<String> {
    let target = resolve(destination, true);
    let visible = resolve(label, true);
    match (visible, target) {
        (Some(a), Some(b)) if a == b => Some(a),
        (Some(a), Some(b)) if a.split_once('#').is_some_and(|(file, _)| file == b) => Some(a),
        (Some(a), Some(b)) if b.split_once('#').is_some_and(|(file, _)| file == a) => Some(b),
        (Some(_), Some(_)) => None, // The label and destination identify different evidence.
        (Some(a), None) => Some(a),
        (None, _)
            if !label.contains(char::is_whitespace) && label.contains(['/', '.', ':', '#']) =>
        {
            None
        }
        (None, b) => b, // Ordinary text such as "source" can label a verified destination.
    }
}

fn push_citation<'a>(
    events: &mut Vec<pulldown_cmark::Event<'a>>,
    label: pulldown_cmark::Event<'a>,
    url: &str,
) {
    use pulldown_cmark::Event;
    events.push(citation_start(url));
    events.push(label);
    events.push(Event::InlineHtml("</a>".into()));
}

fn citation_start(url: &str) -> pulldown_cmark::Event<'static> {
    // Only the generated GitHub destination enters this tag. Render the model's
    // original label as a normal Markdown event so its text remains escaped.
    let href = url
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    pulldown_cmark::Event::InlineHtml(format!(r#"<a href="{href}" target="_blank" rel="noopener noreferrer" title="Retrieved source">"#).into())
}

fn link_prose<'a>(
    events: &mut Vec<pulldown_cmark::Event<'a>>,
    text: pulldown_cmark::CowStr<'a>,
    citation: &CitationResolver<'_>,
) {
    use pulldown_cmark::Event;
    // Consume an entire path or URL before matching. An invented directory
    // or URL must never become a link just because its tail names a real file.
    let token_char = |c: char| c.is_alphanumeric() || "/\\_.:-#?%+@=&~".contains(c);
    let mut cursor = 0;
    let mut copied = 0;
    while let Some(next) = text[cursor..].find(token_char) {
        let start = cursor + next;
        cursor = text[start..]
            .find(|c| !token_char(c))
            .map_or(text.len(), |n| start + n);
        let token = text[start..cursor].trim_end_matches(['.', ':', '?']);
        if token.contains("://") {
            cursor = text[start..]
                .find(char::is_whitespace)
                .map_or(text.len(), |n| start + n);
            continue;
        }
        let named = text[cursor..].starts_with('(')
            || matches!(
                text[..start].split_whitespace().next_back(),
                Some("fn" | "def" | "class" | "struct" | "enum" | "trait" | "function" | "method")
            );
        if let Some(url) = citation(token, named) {
            if copied < start {
                events.push(Event::Text(text[copied..start].to_owned().into()));
            }
            let end = start + token.len();
            push_citation(
                events,
                Event::Text(text[start..end].to_owned().into()),
                &url,
            );
            copied = end;
        }
    }
    if copied == 0 {
        events.push(Event::Text(text));
    } else if copied < text.len() {
        events.push(Event::Text(text[copied..].to_owned().into()));
    }
}

#[cfg(test)]
mod tests {
    fn md_to_html(md: &str) -> String {
        super::render_answer(md, None)
    }

    #[test]
    fn answer_tables_render_with_literal_html_in_cells() {
        let html = md_to_html("| Arm | Detail |\n| --- | --- |\n| **body** | <b>baseline</b> |");
        assert!(html.contains("<table>") && html.contains("<th>Arm</th>"));
        assert!(html.contains("<td><strong>body</strong></td>"));
        assert!(html.contains("<td>&lt;b&gt;baseline&lt;/b&gt;</td>"));
    }

    #[test]
    fn answers_preserve_markdown_and_render_untrusted_markup_as_text() {
        let html = md_to_html(
            "**source** <img src=x> [detail](javascript:alert) ![figure](https://example.com/i)",
        );
        assert!(html.contains("<strong>source</strong>"));
        assert!(html.contains("&lt;img"));
        assert!(html.contains("detail") && html.contains("figure"));
        assert!(!html.contains("href=") && !html.contains("<img"));
        assert!(
            md_to_html("[docs](../README.md) [site](https://example.com)")
                .contains("href=\"../README.md\"")
        );
        assert!(md_to_html("[site](https://example.com)").contains("href=\"https://example.com\""));
    }

    #[cfg(feature = "standalone")]
    #[test]
    fn inline_citations_use_only_unambiguous_sources_from_this_answer() {
        use crate::{api::SourceInfo, source_links::SourceRevisions};
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let revisions: SourceRevisions = serde_json::from_value(serde_json::json!({
            "7_wonders": {"repository":"paulxiep/portfolio", "commit":commit}
        }))
        .unwrap();
        let source = |path: &str, label: &str, line: usize| -> SourceInfo {
            serde_json::from_value(serde_json::json!({
                "type":"code", "path":path, "project":"7_wonders", "label":label,
                "relevance":1, "relevance_pct":100, "line":line
            }))
            .unwrap()
        };
        let path = "7_wonders/effects.py";
        let mut sources = vec![source(path, "apply", 113), source(path, "apply", 155)];
        let render = |md: &str, rows: &[SourceInfo]| {
            super::render_answer(
                md,
                Some(&|token, code| revisions.citation(rows, token, code)),
            )
        };
        let answer = "Effect is a board-effect object that, when applied via `apply`, records `board.wonder_effects[self.x] = True` (see `7_wonders/effects.py:155` and `7_wonders/effects.py:113`). The retrieved excerpts do not include a declaration of `Element`.";
        let html = render(answer, &sources);
        assert_eq!(html.matches("<a ").count(), 2);
        for line in [155, 113] {
            assert!(html.contains(&format!(
                "href=\"https://github.com/paulxiep/portfolio/blob/{commit}/{path}#L{line}\""
            )));
            assert!(html.contains(&format!("<code>{path}:{line}</code></a>")));
        }
        let mixed = render(
            "See effects.py:113. Ignore other/effects.py:113, effects.py:999, and https://example.com/file(effects.py:113).",
            &sources,
        );
        assert_eq!(mixed.matches("<a ").count(), 1);
        assert!(mixed.contains(">effects.py:113</a>."));
        sources.push(source("other/effects.py", "build_wonder", 113));
        let ambiguous = render(
            "effects.py:113, build_wonder(), and 7_wonders/effects.py.",
            &sources,
        );
        assert_eq!(ambiguous.matches("<a ").count(), 2);
        assert!(
            ambiguous.contains(">build_wonder</a>()")
                && ambiguous.contains(">7_wonders/effects.py</a>.")
        );
        assert!(!render(answer, &[]).contains("href="));
        let mut foreign = source(path, "foreign_symbol", 155);
        foreign.project = "other-project".into();
        sources.push(foreign);
        assert!(!render("`7_wonders/effects.py:155`", &sources).contains("href="));
    }

    #[test]
    fn standalone_link_labels_keep_formatting_and_skip_images_and_code_blocks() {
        let html = super::render_answer(
            "See `a.rs:9`, [a.rs:9](https://example.com), [a.rs:9](javascript:alert), ![a.rs:9](image.png).\n\n```txt\na.rs:9\n```",
            Some(&|text, _| {
                (text == "a.rs:9").then(|| "https://github.com/x/y/blob/rev/a.rs#L9".into())
            }),
        );
        assert_eq!(html.matches("<a ").count(), 3);
        assert_eq!(html.matches("Retrieved source").count(), 3);
        assert!(!html.contains("https://example.com") && !html.contains("javascript:"));
        assert!(html.contains("<code class=\"language-txt\">a.rs:9\n</code>"));
    }

    #[cfg(feature = "standalone")]
    #[test]
    fn explicit_links_resolve_file_destinations_and_pinned_urls_against_this_answer() {
        use crate::{api::SourceInfo, source_links::SourceRevisions};
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let revs: SourceRevisions = serde_json::from_value(serde_json::json!({
            "7_wonders":{"repository":"paulxiep/portfolio","commit":commit}
        }))
        .unwrap();
        let row: SourceInfo = serde_json::from_value(serde_json::json!({
            "type":"code", "path":"7_wonders/effects.py","label":"apply","line":113,
            "project":"7_wonders","relevance":1,"relevance_pct":100
        }))
        .unwrap();
        let sources = [row];
        let file =
            format!("https://github.com/paulxiep/portfolio/blob/{commit}/7_wonders/effects.py");
        let resolver = |text: &str, code| revs.citation(&sources, text, code);
        let md = format!(
            "[**effects.py**](7_wonders/effects.py) [`effects.py:113`](./7_wonders/effects.py) [definition](7_wonders/effects.py#L113) [source]({file}#L113) [effects.py:113](https://invented.example/) [invented](https://invented.example/) [unknown line]({file}#L222) [effects.py:222]({file})"
        );
        let html = super::render_answer(&md, Some(&resolver));
        assert_eq!(html.matches("<a ").count(), 5);
        assert_eq!(html.matches(&format!("href=\"{file}#L113\"")).count(), 4);
        assert!(
            html.contains("<strong>effects.py</strong></a>")
                && html.contains("<code>effects.py:113</code></a>")
        );
        assert!(!html.contains("invented.example") && !html.contains("href=\"7_wonders/"));
        assert!(html.contains("invented unknown line effects.py:222"));
    }
}

fn scroll_to_bottom() {
    if let Some(doc) = web_sys::window().and_then(|w| w.document())
        && let Some(el) = doc.query_selector(".chat-container").ok().flatten()
    {
        el.set_scroll_top(el.scroll_height());
    }
}
