use axum::{Json, extract::State};
use code_rag_core::dto::build_packed_sources;
use std::sync::Arc;

use super::dto::*;
use super::error::ApiError;
use super::state::AppState;
use crate::engine::{LlmClient, context, intent, retriever};
use crate::store::{Embedder, IntentClassifier, Reranker, VectorReader};

/// POST /chat - Ask a question about the portfolio
pub async fn chat(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ChatRequest>,
) -> Result<Json<ChatResponse>, ApiError> {
    let Json(prepared) = prepare_chat(State(state), Json(req)).await?;
    let answer = caravan_rpc::client::<dyn LlmClient>()
        .generate(&prepared.prompt)
        .await?;
    Ok(Json(ChatResponse {
        answer,
        sources: prepared.sources,
        intent: prepared.intent,
    }))
}

pub async fn prepare_chat(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ChatRequest>,
) -> Result<Json<PreparedChat>, ApiError> {
    let query = req.query.trim();
    if query.is_empty() {
        return Err(ApiError::BadRequest("Query cannot be empty".into()));
    }

    // Pull seam handles from the Caravan RPC registry. When
    // `CARAVAN_RPC_PEERS` is unset (normal local-run / compose), each
    // `client::<dyn I>()` is a registry lookup that returns the `Arc`
    // registered during application startup.
    let embedder = caravan_rpc::client::<dyn Embedder>();
    let store = caravan_rpc::client::<dyn VectorReader>();
    let reranker = caravan_rpc::try_client::<dyn Reranker>();

    let query_embedding = embedder.embed_one(query)?;

    // Keyword pre-filter for unambiguous comparison cues, else embedding
    // classification through the M7 seam (inproc by default; flips to
    // Lambda Function URL dispatch when the caravan target sets
    // `seams.IntentClassifier: lambda`).
    let intent = if let Some(pre) = intent::pre_classify_comparison(query) {
        tracing::info!(intent = ?pre, "query classified via keyword pre-filter");
        pre
    } else {
        let classifier = caravan_rpc::client::<dyn IntentClassifier>();
        let classification = classifier
            .classify(&query_embedding)
            .map_err(|e| ApiError::Internal(e.to_string()))?;
        tracing::info!(intent = ?classification.intent, confidence = classification.confidence, "query classified");
        classification.intent
    };
    let retrieval_config = intent::route(intent, &state.config.routing);

    let mut result = retriever::retrieve(
        retriever::QueryContext {
            query,
            embedding: &query_embedding,
            intent,
        },
        store.as_ref(),
        embedder.as_ref(),
        &retrieval_config,
        &state.config,
        reranker.as_deref(),
    )
    .await?;

    let packed = context::pack_answer_context(query, &mut result, None);
    let prompt = context::build_prompt(query, &packed.text);
    let sources = build_packed_sources(&result, &packed);
    let intent = result.intent;

    Ok(Json(PreparedChat {
        prompt,
        sources,
        intent,
    }))
}

pub async fn list_projects(
    State(_state): State<Arc<AppState>>,
) -> Result<Json<ProjectsResponse>, ApiError> {
    let store = caravan_rpc::client::<dyn VectorReader>();
    let projects = store.list_projects().await?;
    let count = projects.len();

    Ok(Json(ProjectsResponse { projects, count }))
}

/// GET /health - Health check
pub async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}
