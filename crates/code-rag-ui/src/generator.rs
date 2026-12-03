//! Answer-generation port used by both browser delivery modes.

use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

#[wasm_bindgen(module = "/src/answer-provider.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = prepareAnswerProvider)]
    async fn prepare_status(listener: &js_sys::Function, retry: bool) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = generateAnswer)]
    async fn generate_answer(prompt: &str, listener: &js_sys::Function)
    -> Result<JsValue, JsValue>;
}

fn error_message(e: JsValue) -> String {
    e.as_string()
        .or_else(|| {
            js_sys::Reflect::get(&e, &"message".into())
                .ok()?
                .as_string()
        })
        .unwrap_or_else(|| "Unknown generation error".into())
}

pub async fn generate(
    prompt: &str,
    on_progress: impl FnMut(String) + 'static,
) -> Result<String, String> {
    let listener = Closure::wrap(Box::new(on_progress) as Box<dyn FnMut(String)>);
    generate_answer(prompt, listener.as_ref().unchecked_ref())
        .await
        .map_err(error_message)?
        .as_string()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "The model returned an empty answer".into())
}

#[component]
pub fn GeneratorStatus() -> impl IntoView {
    let status = RwSignal::new(String::from("Preparing local answer model…"));
    let failed = RwSignal::new(false);
    let start = move |retry| {
        failed.set(false);
        spawn_local(async move {
            let listener = Closure::wrap(Box::new(move |message: String| {
                status.set(message);
            }) as Box<dyn FnMut(String)>);
            if let Err(e) = prepare_status(listener.as_ref().unchecked_ref(), retry).await {
                status.set(format!(
                    "Local answer model unavailable: {}",
                    error_message(e)
                ));
                failed.set(true);
            }
        });
    };
    // Schedule after the first painted frame; search and file I/O initialize independently.
    request_animation_frame(move || start(false));
    view! {
        <p class="loading-status" role="status">
            {move || status.get()}
            <Show when=move || failed.get()>
                " " <button on:click=move |_| start(true)>"Retry model download"</button>
            </Show>
        </p>
    }
}
