#[cfg(not(feature = "standalone"))]
use gloo_net::http::Request;
use serde::Deserialize;
#[cfg(not(feature = "standalone"))]
use serde::Serialize;

/// POST /chat request
#[cfg(not(feature = "standalone"))]
#[derive(Debug, Serialize)]
pub struct ChatRequest {
    pub query: String,
}

/// A completed exchange, after the local answer provider has consumed the prompt.
#[derive(Debug, Clone, Deserialize)]
pub struct ChatResponse {
    pub answer: String,
    pub sources: Vec<SourceInfo>,
    pub intent: String,
}

/// Output of retrieval, shared by the local-server and standalone UI paths.
#[derive(Debug, Deserialize)]
pub struct PreparedChat {
    pub prompt: String,
    pub sources: Vec<SourceInfo>,
    pub intent: String,
}

/// Source reference in response
#[derive(Debug, Clone, Deserialize)]
pub struct SourceInfo {
    #[serde(rename = "type")]
    pub chunk_type: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub chunk_id: String,
    pub path: String,
    pub label: String,
    pub project: String,
    #[allow(dead_code)]
    pub relevance: f32,
    pub relevance_pct: u8,
    #[serde(default)]
    pub exact: bool,
    pub line: usize,
    /// Inclusive, 1-based lines of the revision-pinned file actually shown to the generator.
    #[cfg(feature = "standalone")]
    #[serde(default)]
    pub visible_lines: Vec<(usize, usize)>,
}

/// GET /projects response
#[cfg(not(feature = "standalone"))]
#[derive(Debug, Clone, Deserialize)]
pub struct ProjectsResponse {
    pub projects: Vec<String>,
}

/// Retrieve evidence on the native server, then generate in the visitor's browser.
#[cfg(not(feature = "standalone"))]
pub async fn prepare_chat(base_url: &str, query: &str) -> Result<PreparedChat, String> {
    post_chat(base_url, "/chat/prepare", query).await
}

/// Original server-generated chat client, retained for consumers of the full HTTP response.
#[cfg(all(not(feature = "standalone"), feature = "legacy-gemini"))]
pub async fn send_chat(base_url: &str, query: &str) -> Result<ChatResponse, String> {
    post_chat(base_url, "/chat", query).await
}

#[cfg(not(feature = "standalone"))]
async fn post_chat<T: serde::de::DeserializeOwned>(
    base_url: &str,
    route: &str,
    query: &str,
) -> Result<T, String> {
    let url = format!("{base_url}{route}");
    let body = ChatRequest {
        query: query.to_string(),
    };

    let resp = Request::post(&url)
        .header("Content-Type", "application/json")
        .json(&body)
        .map_err(|e| format!("Failed to build request: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Request failed: {e}"))?;

    if !resp.ok() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("API error ({status}): {text}"));
    }

    resp.json::<T>()
        .await
        .map_err(|e| format!("Failed to parse response: {e}"))
}

/// Fetch the list of indexed projects.
#[cfg(not(feature = "standalone"))]
pub async fn fetch_projects(base_url: &str) -> Result<Vec<String>, String> {
    let url = format!("{}/projects", base_url);

    let resp = Request::get(&url)
        .send()
        .await
        .map_err(|e| format!("Request failed: {e}"))?;

    if !resp.ok() {
        return Err(format!("API error ({})", resp.status()));
    }

    let body = resp
        .json::<ProjectsResponse>()
        .await
        .map_err(|e| format!("Failed to parse response: {e}"))?;

    Ok(body.projects)
}
