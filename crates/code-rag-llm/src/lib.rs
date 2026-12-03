//! Native adapter for the answer provider shipped with the web UI.

#[cfg(feature = "legacy-gemini")]
pub mod rig_gemini;
#[cfg(feature = "legacy-gemini")]
pub use rig_gemini::RigGeminiImpl;

use std::path::PathBuf;
use std::process::Stdio;

use async_trait::async_trait;
use code_rag_store::{LlmError, seams::LlmClient};
use tokio::{io::AsyncWriteExt, process::Command, sync::Mutex};

/// The CLI consumes the same model configuration and inference code as
/// the browser worker. Limit native requests to one model allocation at a time.
#[derive(Default)]
pub struct LocalLlmClient {
    inference: Mutex<()>,
}

#[async_trait]
impl LlmClient for LocalLlmClient {
    async fn generate(&self, prompt: &str) -> Result<String, LlmError> {
        let _guard = self.inference.lock().await;
        let ui_dist = std::env::var_os("UI_DIST")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("crates/code-rag-ui/dist"));
        let mut cli = ui_dist.join("liquid/cli.mjs");
        // Source checkout without a Trunk build (headless HTTP users).
        if std::env::var_os("UI_DIST").is_none() && !cli.is_file() {
            cli = PathBuf::from("crates/code-rag-ui/public/liquid/cli.mjs");
        }
        let mut child = Command::new("node")
            .arg(&cli)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                LlmError::Generation(format!("Could not start Node for {}: {e}", cli.display()))
            })?;
        let mut stdin = child.stdin.take().expect("piped model stdin");
        stdin
            .write_all(prompt.as_bytes())
            .await
            .map_err(|e| LlmError::Generation(format!("Could not write model input: {e}")))?;
        drop(stdin);
        let output = child
            .wait_with_output()
            .await
            .map_err(|e| LlmError::Generation(format!("Could not read model output: {e}")))?;
        if !output.status.success() {
            return Err(LlmError::Generation(format!(
                "Model runtime exited with {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        let answer = String::from_utf8(output.stdout)
            .map_err(|e| LlmError::Generation(format!("Invalid model output: {e}")))?;
        if answer.trim().is_empty() {
            return Err(LlmError::Generation(
                "Model returned an empty answer".into(),
            ));
        }
        Ok(answer.trim().to_owned())
    }
}
