use leptos::prelude::*;

use crate::api::SourceInfo;

fn reference(label: String, href: Option<String>) -> AnyView {
    match href {
        Some(url) => view! {
            <a href=url target="_blank" rel="noopener noreferrer">{label}</a>
        }
        .into_any(),
        None => label.into_any(),
    }
}

#[component]
pub fn SourcesPanel(sources: Vec<SourceInfo>) -> impl IntoView {
    let (expanded, set_expanded) = signal(false);
    let count = sources.len();
    let sources = StoredValue::new(sources);
    #[cfg(feature = "standalone")]
    let revisions = use_context::<LocalResource<crate::source_links::SourceRevisions>>();

    view! {
        <div class="sources-panel">
            <button
                class="sources-toggle"
                on:click=move |_| set_expanded.set(!expanded.get())
            >
                <span>{move || if expanded.get() { "\u{25BC}" } else { "\u{25B6}" }}</span>
                {format!("{count} sources")}
            </button>
            <Show when=move || expanded.get()>
                <div class="sources-list">
                    {move || sources.with_value(|sources| sources
                        .iter()
                        .map(|s| {
                            let path_display = if s.line > 0 {
                                format!("{}:{}", s.path, s.line)
                            } else if s.path.is_empty() {
                                "Repository root".to_string()
                            } else {
                                s.path.clone()
                            };
                            #[cfg(feature = "standalone")]
                            let (repository_url, source_url) = revisions.and_then(|r| r.with(|value| value.as_ref().map(|repos| (
                                repos.link(&s.project, "folder", "", 0),
                                repos.link(&s.project, &s.chunk_type, &s.path, s.line),
                            )))).unwrap_or_default();
                            #[cfg(not(feature = "standalone"))]
                            let (repository_url, source_url) = (None, None);
                            let project = reference(s.project.clone(), repository_url);
                            let path = reference(path_display, source_url);
                            #[cfg(feature = "standalone")]
                            let excerpt_links = s.visible_lines.iter().map(|&(start, end)| {
                                let label = if start == end {
                                    format!("Read line {start}")
                                } else {
                                    format!("Read lines {start}–{end}")
                                };
                                let target = format!("{}:{start}-{end}", s.path);
                                let url = revisions.and_then(|r| r.with(|value| {
                                    value.as_ref()?.citation(std::slice::from_ref(s), &target, false)
                                }));
                                view! { <div>{reference(label, url)}</div> }
                            }).collect_view();
                            #[cfg(not(feature = "standalone"))]
                            let excerpt_links = ();
                            view! {
                                <div class="source-card">
                                    <div class="source-header">
                                        <span class="source-project">{project}</span>
                                        <span class="source-label">{s.label.clone()}</span>
                                        <span class="source-type">{s.chunk_type.clone()}</span>
                                        <span class="source-relevance">
                                            {match (s.exact, s.chunk_type.as_str()) {
                                                (true, "file") => "File match".to_string(),
                                                (true, _) => "Indexed declaration".to_string(),
                                                _ => format!("{}%", s.relevance_pct),
                                            }}
                                        </span>
                                    </div>
                                    <div class="source-path">{path}</div>
                                    {excerpt_links}
                                </div>
                            }
                        })
                        .collect::<Vec<_>>())}
                </div>
            </Show>
        </div>
    }
}
