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
    let (input, set_input) = signal(String::new());
    let (loading, set_loading) = signal(false);
    let textarea_ref = NodeRef::<Textarea>::new();
    #[cfg(feature = "standalone")]
    let search_index = expect_context::<crate::SearchIndex>();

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
                crate::standalone_api::prepare_chat(&request, &embedding, &index, &classifier).await
            }
            .await;
            #[cfg(not(feature = "standalone"))]
            let prepared = api::prepare_chat(&base, &request.query).await;

            let message = match prepared {
                Ok(prepared) => {
                    set_pending_sources.set(Some(prepared.sources.clone()));
                    let answer = crate::generator::generate(&prepared.prompt).await.unwrap_or_else(|e| {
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
                                let answer_html = md_to_html(&resp.answer);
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
                            <span class="loading-dots">
                                {move || if pending_sources.with(Option::is_some) {
                                    "Preparing answer"
                                } else {
                                    "Finding sources"
                                }}
                            </span>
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

fn md_to_html(md: &str) -> String {
    use pulldown_cmark::{Event, Tag, TagEnd};
    // Resolve relative destinations the way a browser does before checking their
    // scheme. Keep Markdown link text and image labels even if the URL is unsafe.
    let base = url::Url::parse("https://example.invalid/").unwrap();
    let mut visible_link = false;
    let parser = pulldown_cmark::Parser::new_ext(md, pulldown_cmark::Options::ENABLE_TABLES);
    let safe_events = parser.filter_map(|event| match event {
        Event::Html(text) | Event::InlineHtml(text) => Some(Event::Text(text)),
        Event::Start(Tag::Link { ref dest_url, .. }) => {
            visible_link = base
                .join(dest_url)
                .is_ok_and(|url| matches!(url.scheme(), "https" | "http"));
            visible_link.then_some(event)
        }
        Event::End(TagEnd::Link) => visible_link.then_some(event),
        Event::Start(Tag::Image { .. }) | Event::End(TagEnd::Image) => None,
        other => Some(other),
    });
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, safe_events);
    html
}

#[cfg(test)]
mod tests {
    use super::md_to_html;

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
}

fn scroll_to_bottom() {
    if let Some(doc) = web_sys::window().and_then(|w| w.document())
        && let Some(el) = doc.query_selector(".chat-container").ok().flatten()
    {
        el.set_scroll_top(el.scroll_height());
    }
}
