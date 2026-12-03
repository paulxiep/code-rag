//! Native adapter for the answer provider shipped with the web UI.

#[cfg(feature = "legacy-gemini")]
pub mod rig_gemini;
#[cfg(feature = "legacy-gemini")]
pub use rig_gemini::RigGeminiImpl;

use std::path::{Path, PathBuf};
use std::process::Stdio;

use async_trait::async_trait;
use code_rag_store::{LlmError, seams::LlmClient};
use serde::Deserialize;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::Mutex,
};

/// One lazily started CPU model session, shared by requests to this adapter.
pub struct LocalLlmClient {
    worker_path: PathBuf,
    worker: Mutex<Option<ModelWorker>>,
}

impl Default for LocalLlmClient {
    fn default() -> Self {
        let entry = "liquid/native-worker.mjs";
        let worker_path = match std::env::var_os("UI_DIST") {
            Some(dist) => PathBuf::from(dist).join(entry),
            None => {
                let dist = Path::new("crates/code-rag-ui/dist").join(entry);
                if dist.is_file() {
                    dist
                } else {
                    Path::new("crates/code-rag-ui/public").join(entry)
                }
            }
        };
        Self {
            worker_path,
            worker: Mutex::new(None),
        }
    }
}

#[async_trait]
impl LlmClient for LocalLlmClient {
    async fn generate(&self, prompt: &str) -> Result<String, LlmError> {
        let mut slot = self.worker.lock().await;
        // Keep the worker outside the slot during I/O. Cancellation or a broken
        // frame drops the child, so a later caller can never receive this reply.
        let mut worker = if let Some(mut worker) = slot.take()
            && worker.child.try_wait().map_err(worker_io)?.is_none()
        {
            worker
        } else {
            ModelWorker::start(&self.worker_path)?
        };
        let reply = worker.request(prompt).await?;
        *slot = Some(worker);
        match reply {
            Reply::Answer(answer) if !answer.trim().is_empty() => Ok(answer.trim().to_owned()),
            Reply::Answer(_) => Err(LlmError::Generation(
                "Model returned an empty answer".into(),
            )),
            Reply::Error(message) => Err(LlmError::Generation(message)),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Reply {
    Answer(String),
    Error(String),
}

struct ModelWorker {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

fn worker_io(err: std::io::Error) -> LlmError {
    LlmError::Generation(format!("Native model worker I/O failed: {err}"))
}

impl ModelWorker {
    fn start(path: &Path) -> Result<Self, LlmError> {
        if !path.is_file() {
            return Err(LlmError::Generation(format!(
                "Native model worker not found at {}. Rebuild the UI assets.",
                path.display()
            )));
        }
        let mut child = Command::new("node")
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                LlmError::Generation(format!("Could not start Node for {}: {e}", path.display()))
            })?;
        let input = child.stdin.take().expect("piped model stdin");
        let output = BufReader::new(child.stdout.take().expect("piped model stdout"));
        Ok(Self {
            child,
            input,
            output,
        })
    }

    async fn request(&mut self, prompt: &str) -> Result<Reply, LlmError> {
        let mut request = serde_json::json!({ "prompt": prompt }).to_string();
        request.push('\n');
        self.input
            .write_all(request.as_bytes())
            .await
            .map_err(worker_io)?;
        let mut line = String::new();
        self.output.read_line(&mut line).await.map_err(worker_io)?;
        if !line.ends_with('\n') {
            return Err(LlmError::Generation(
                "Native model worker closed its output before sending a complete reply".into(),
            ));
        }
        serde_json::from_str(&line).map_err(|e| {
            LlmError::Generation(format!("Invalid reply from native model worker: {e}"))
        })
    }
}

#[cfg(test)]
mod tests;
