mod api;
#[cfg(feature = "legacy-gemini")]
pub mod auth;
mod components;

#[cfg(feature = "standalone")]
mod data;
#[cfg(feature = "standalone")]
mod embedder;
#[cfg(feature = "legacy-gemini")]
pub mod gemini;
mod generator;
#[cfg(feature = "standalone")]
mod graph_bridge;
#[cfg(feature = "standalone")]
mod reranker;
#[cfg(feature = "standalone")]
mod search;
#[cfg(feature = "standalone")]
mod source_links;
#[cfg(feature = "standalone")]
mod standalone_api;
#[cfg(feature = "standalone")]
mod text_search;
#[cfg(feature = "standalone")]
mod viz_data;

use leptos::mount::mount_to_body;
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use components::ChatView;
use generator::GeneratorStatus;

// Explicit entry points for integrations that enable the historical provider.
#[cfg(all(feature = "legacy-gemini", not(feature = "standalone")))]
pub use api::send_chat;
#[cfg(feature = "legacy-gemini")]
pub use components::AuthPanel;
#[cfg(all(feature = "legacy-gemini", feature = "standalone"))]
pub use standalone_api::send_chat_standalone;

#[cfg(feature = "standalone")]
type SearchIndex = LocalResource<
    Result<
        (
            std::sync::Arc<data::ChunkIndex>,
            std::sync::Arc<code_rag_engine::intent::IntentClassifier>,
        ),
        String,
    >,
>;

/// Which top-level view is active (standalone demo only).
#[cfg(feature = "standalone")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Chat,
    Topology,
}

/// Context newtype: a query queued by the topology view (click-a-node) for
/// `ChatView` to pick up and submit. Newtype so the context can never collide
/// with another `RwSignal<Option<String>>`.
#[cfg(feature = "standalone")]
#[derive(Clone, Copy)]
pub struct PendingQuery(pub RwSignal<Option<ChatInput>>);

#[derive(Clone)]
pub struct ChatInput {
    pub query: String,
    #[cfg(feature = "standalone")]
    pub anchor: Option<GraphAnchor>,
}

impl ChatInput {
    fn typed(query: &str) -> Self {
        Self {
            query: query.trim().to_owned(),
            #[cfg(feature = "standalone")]
            anchor: None,
        }
    }
}

/// A chunk ID can recur in two separately ingested projects with the same path and content.
#[cfg(feature = "standalone")]
#[derive(Clone)]
pub struct GraphAnchor {
    pub project: String,
    pub chunk_id: String,
}

/// R5: the selected project, shared app-wide. The top projects bar is the
/// single selector (visible on both tabs); today only the topology view
/// consumes the selection — chat searches the whole corpus regardless.
#[cfg(feature = "standalone")]
#[derive(Clone, Copy)]
pub struct SelectedProject(pub RwSignal<Option<String>>);

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    #[cfg(feature = "standalone")]
    {
        standalone_app()
    }
    #[cfg(not(feature = "standalone"))]
    {
        backend_app()
    }
}

#[cfg(not(feature = "standalone"))]
fn backend_app() -> impl IntoView {
    let api_base = api_base_url();
    let (projects, set_projects) = signal(Vec::<String>::new());

    let base = api_base.clone();
    spawn_local(async move {
        if let Ok(p) = api::fetch_projects(&base).await {
            set_projects.set(p);
        }
    });

    view! {
        <div class="app">
            <header class="app-header">
                <h1>"Code RAG Chat"</h1>
                <p>"Ask questions about the indexed codebase"</p>
                <GeneratorStatus />
            </header>

            <Show when=move || !projects.get().is_empty()>
                <div class="projects-bar">
                    <For
                        each=move || projects.get()
                        key=|p| p.clone()
                        let:project
                    >
                        <span class="project-tag">{project}</span>
                    </For>
                </div>
            </Show>

            <ChatView api_base=api_base />
        </div>
    }
}

#[cfg(feature = "standalone")]
fn standalone_app() -> impl IntoView {
    use components::TopologyView;
    use std::sync::Arc;

    // Source links are optional for older exports and local standalone indexes.
    let (source_revisions, set_source_revisions) = signal(source_links::SourceRevisions::default());
    provide_context(source_revisions);
    spawn_local(async move {
        if let Some(revisions) = source_links::SourceRevisions::load().await {
            set_source_revisions.set(revisions);
        }
    });

    // R5: active tab + the topology→chat pending-query channel.
    let tab: RwSignal<ActiveTab> = RwSignal::new(ActiveTab::Chat);
    provide_context(tab);
    provide_context(PendingQuery(RwSignal::new(None)));
    // One selection, one bar: the top projects bar drives the topology view.
    let selected_project = SelectedProject(RwSignal::new(None));
    provide_context(selected_project);
    // Latches true on first activation so users who never open the topology
    // tab never pay its artifact fetch / simulation cost.
    let topology_opened = RwSignal::new(false);

    let (projects, set_projects) = signal(Vec::<String>::new());
    let (load_error, set_load_error) = signal(Option::<String>::None);
    // The chat can await this same resource when a question arrives during loading.
    let index: SearchIndex = LocalResource::new(move || async move {
        let data = data::load_index("static/index.json")
            .await
            .inspect_err(|e| {
                set_load_error.set(Some(e.clone()));
            })?;
        set_projects.set(data.projects.clone());
        selected_project.0.set(data.projects.first().cloned());
        let classifier = standalone_api::build_classifier(&data);
        spawn_local(async {
            if let Err(e) = embedder::init().await {
                web_sys::console::warn_1(&e.into());
            }
            if let Err(e) = reranker::init().await {
                web_sys::console::warn_1(&e.into());
            }
        });
        Ok((Arc::new(data), Arc::new(classifier)))
    });
    provide_context(index);
    let api_base = api_base_url();

    view! {
        <div class="app">
            <header class="app-header">
                <h1>"Code RAG Chat"</h1>
                <p>"Ask questions about the indexed codebase"</p>
                <GeneratorStatus />
                <Show when=move || index.get().is_none()>
                    <p class="loading-status">"Loading search index…"</p>
                </Show>
            </header>

            <Show when=move || load_error.get().is_some()>
                <div class="error-banner">
                    {move || load_error.get().unwrap_or_default()}
                </div>
            </Show>

            // The single project bar: shown on both tabs, drives the
            // topology view's selection (chat searches all projects).
            <Show when=move || !projects.get().is_empty()>
                <div class="projects-bar">
                    <For
                        each=move || projects.get()
                        key=|p| p.clone()
                        let:project
                    >
                        {
                            let name = project.clone();
                            let is_active = {
                                let name = name.clone();
                                move || {
                                    selected_project.0.get().as_deref()
                                        == Some(name.as_str())
                                }
                            };
                            view! {
                                <button
                                    class="project-tag"
                                    class:active=is_active
                                    on:click=move |_| {
                                        selected_project.0.set(Some(name.clone()))
                                    }
                                >
                                    {project.clone()}
                                </button>
                            }
                        }
                    </For>
                </div>
            </Show>

            <div class="tab-strip" role="tablist">
                <button
                    class="tab-btn"
                    role="tab"
                    class:active=move || tab.get() == ActiveTab::Chat
                    attr:aria-selected=move || (tab.get() == ActiveTab::Chat).to_string()
                    on:click=move |_| tab.set(ActiveTab::Chat)
                >
                    "Chat"
                </button>
                <button
                    class="tab-btn"
                    role="tab"
                    class:active=move || tab.get() == ActiveTab::Topology
                    attr:aria-selected=move || (tab.get() == ActiveTab::Topology).to_string()
                    on:click=move |_| {
                        topology_opened.set(true);
                        tab.set(ActiveTab::Topology);
                    }
                >
                    "Topology"
                </button>
            </div>
            // Both panels stay mounted (chat history + graph layout are
            // component-local state); tabs only toggle visibility.
            <div class="tab-panel" class:hidden=move || tab.get() != ActiveTab::Chat>
                <ChatView api_base=api_base.clone() />
            </div>
            <div class="tab-panel" class:hidden=move || tab.get() != ActiveTab::Topology>
                <Show when=move || topology_opened.get()>
                    <TopologyView />
                </Show>
            </div>
        </div>
    }
}

/// Determine the API base URL.
fn api_base_url() -> String {
    web_sys::window()
        .and_then(|w| w.location().origin().ok())
        .unwrap_or_else(|| String::from("http://127.0.0.1:3000"))
}
