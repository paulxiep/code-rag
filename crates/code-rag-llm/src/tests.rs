use super::*;
use std::{fs, sync::Arc, time::Duration};
use tokio::time::{sleep, timeout};

// A real subprocess with a deterministic stand-in for inference. The sequence
// number reveals whether callers kept the same process across requests.
fn fixture() -> (tempfile::TempDir, Arc<LocalLlmClient>) {
    let dir = tempfile::tempdir().unwrap();
    let worker_path = dir.path().join("worker.mjs");
    fs::write(&worker_path, r#"
        import { createInterface } from 'node:readline';
        import { writeFileSync } from 'node:fs';
        let count = 0;
        for await (const line of createInterface({input: process.stdin})) {
            const {prompt} = JSON.parse(line);
            count++;
            if (prompt === 'crash') process.exit(13);
            if (prompt === 'bad frame') { process.stdout.write('bad\n'); continue; }
            if (prompt === 'wait') {
                writeFileSync(new URL('./started', import.meta.url), '');
                await new Promise(resolve => setTimeout(resolve, 60_000));
            }
            const reply = prompt === 'reject' ? {error: 'prompt rejected'} : {answer: count + ':' + prompt};
            process.stdout.write(JSON.stringify(reply) + '\n');
        }
    "#).unwrap();
    (
        dir,
        Arc::new(LocalLlmClient {
            worker_path,
            worker: Mutex::new(None),
        }),
    )
}

#[tokio::test]
async fn worker_reuses_session_and_replaces_broken_transports() {
    let (_dir, client) = fixture();
    assert_eq!(client.generate("a\n\"b\"").await.unwrap(), "1:a\n\"b\"");
    assert!(
        client
            .generate("reject")
            .await
            .unwrap_err()
            .to_string()
            .contains("prompt rejected")
    );
    let (first, second) = tokio::join!(client.generate("first"), client.generate("second"));
    let first = first.unwrap();
    let second = second.unwrap();
    assert!(
        (first == "3:first" && second == "4:second")
            || (first == "4:first" && second == "3:second")
    );
    for failure in ["crash", "bad frame"] {
        assert!(client.generate(failure).await.is_err());
        assert_eq!(client.generate("after").await.unwrap(), "1:after");
    }
}

#[tokio::test]
async fn cancelling_an_active_request_cannot_deliver_its_reply_to_the_next_caller() {
    let (dir, client) = fixture();
    let waiting = Arc::clone(&client);
    let task = tokio::spawn(async move { waiting.generate("wait").await });
    timeout(Duration::from_secs(10), async {
        while !dir.path().join("started").exists() {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(
        timeout(Duration::from_secs(10), client.generate("next"))
            .await
            .unwrap()
            .unwrap(),
        "1:next"
    );
}
