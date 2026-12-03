use std::sync::Arc;

use code_rag_engine::config::{EngineConfig, RerankConfig};
use code_rag_engine::intent::IntentClassifier as EngineIntentClassifier;
use code_rag_llm::LocalLlmClient;
use code_rag_store::reranker::MsMarcoRerankerImpl;
use code_rag_store::seams::{Embedder, IntentClassifier, LlmClient, Reranker, VectorReader};
use code_rag_store::{FastEmbedImpl, VectorStore};

use crate::intent_local::LocalIntentClassifier;

/// Shared state for all chat-side handlers (HTTP API + MCP tools).
///
/// Caravan-RPC seam impls (`Embedder`, `Reranker`, `VectorReader`,
/// `LlmClient`) are registered with the SDK in [`AppState::with_generator`]
/// via `caravan_rpc::provide`. Callers reach them through
/// `caravan_rpc::client::<dyn I>()`; `AppState` carries only the non-seam
/// state (the prototype classifier built once at startup, plus run config).
pub struct AppState {
    /// Pre-computed prototype embeddings for intent classification.
    /// Retained for backwards-compat with call sites (MCP, test harness)
    /// that still consult `state.classifier` directly. The chat HTTP path
    /// dispatches through `client::<dyn IntentClassifier>()` instead.
    pub classifier: EngineIntentClassifier,
    pub config: EngineConfig,
}

impl AppState {
    pub async fn local(db_path: &str, enable_reranker: bool) -> anyhow::Result<Arc<Self>> {
        Self::with_generator(
            db_path,
            enable_reranker,
            Arc::new(LocalLlmClient::default()),
        )
        .await
    }

    /// Original constructor for callers that explicitly opt into the Gemini adapter.
    #[cfg(feature = "legacy-gemini")]
    pub async fn from_config(
        db_path: &str,
        model: &str,
        enable_reranker: bool,
    ) -> anyhow::Result<Arc<Self>> {
        let llm = code_rag_llm::RigGeminiImpl::from_env(model)?;
        Self::with_generator(db_path, enable_reranker, Arc::new(llm)).await
    }

    pub async fn with_generator(
        db_path: &str,
        enable_reranker: bool,
        llm: Arc<dyn LlmClient>,
    ) -> anyhow::Result<Arc<Self>> {
        // 1. Build seam impls.
        let embedder: Arc<dyn Embedder> = Arc::new(FastEmbedImpl::new()?);

        // Build the intent classifier with the embedder we just built — this
        // happens before `provide()` so we don't have to round-trip through the
        // registry for an initialization-only call. The seam impl gets a clone
        // of the already-built classifier: the prototype embeddings are
        // pre-computed float vectors so the Clone is a cheap memory copy
        // (skipping a second FastEmbed forward-pass over the ~32 prototype
        // texts). Keeps state.classifier + the seam registry as separate
        // sources of truth (MCP + harness read state.classifier directly,
        // chat HTTP routes through the seam).
        let classifier =
            EngineIntentClassifier::build(|texts: &[&str]| embedder.embed_batch(texts))?;
        let classifier_for_seam = classifier.clone();

        let store: Arc<dyn VectorReader> =
            Arc::new(VectorStore::new(db_path, embedder.dimension()).await?);

        let mut config = EngineConfig::default();

        let reranker: Option<Arc<dyn Reranker>> = if enable_reranker {
            tracing::info!("initializing reranker (auto-downloading ms-marco-MiniLM-L-6-v2)");
            let r = MsMarcoRerankerImpl::new()?;
            config.rerank = RerankConfig {
                enabled: true,
                ..Default::default()
            };
            Some(Arc::new(r))
        } else {
            None
        };

        // 2. Register with the Caravan RPC SDK. Once registered,
        // `caravan_rpc::client::<dyn I>()` returns the same `Arc` we
        // constructed above (no overhead when `CARAVAN_RPC_PEERS` is unset).
        caravan_rpc::provide::<dyn Embedder>(embedder);
        caravan_rpc::provide::<dyn VectorReader>(store);
        caravan_rpc::provide::<dyn LlmClient>(llm);
        caravan_rpc::provide::<dyn IntentClassifier>(Arc::new(LocalIntentClassifier::new(
            classifier_for_seam,
        )));
        if let Some(r) = reranker {
            caravan_rpc::provide::<dyn Reranker>(r);
        }

        Ok(Arc::new(Self { classifier, config }))
    }
}
