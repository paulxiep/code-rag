// Inference port for the UI. A dedicated worker owns one warmed model per site tab.
export function createGenerator({ onProgress = () => {} } = {}) {
    let session = openWorker(onProgress);
    let disposed = false;
    return {
        get ready() { return session.ready; },
        async generate(prompt, onGenerationProgress) {
            if (disposed) throw new Error("Local model closed.");
            if (session.failed) session = openWorker(onProgress);
            return session.generate(prompt, onGenerationProgress);
        },
        dispose() {
            disposed = true;
            session.dispose();
        },
    };
}

function openWorker(onProgress) {
    const workerUrl = new URL("./worker.mjs", import.meta.url);
    workerUrl.search = new URL(import.meta.url).search;
    const worker = new Worker(workerUrl, { type: "module" });
    const pending = new Map();
    let requestId = 0;
    let stopped;
    let resolveReady, rejectReady;
    const ready = new Promise((resolve, reject) => { resolveReady = resolve; rejectReady = reject; });
    // Warm-up can fail before a visitor has submitted anything.
    ready.catch(() => {});

    function stop(error) {
        if (stopped) return;
        stopped = error;
        worker.terminate();
        rejectReady(error);
        for (const request of pending.values()) request.reject(error);
        pending.clear();
    }

    worker.onerror = event => stop(new Error(event.message || "Local model worker failed."));
    worker.onmessageerror = () => stop(new Error("Failed to receive the local model response."));
    worker.onmessage = ({ data }) => {
        if (data.type === "progress") return onProgress(data.progress);
        if (data.type === "ready") return resolveReady();
        if (data.type === "error" && data.id == null) return stop(new Error(data.message));
        const request = pending.get(data.id);
        if (!request) return;
        if (data.type === "generation-progress") return request.onGenerationProgress?.(data.progress);
        if (data.type !== "error" && data.type !== "answer") return;
        pending.delete(data.id);
        if (data.type === "error") request.reject(new Error(data.message));
        else if (typeof data.answer !== "string" || !data.answer.trim()) {
            request.reject(new Error("Invalid answer from the local model worker."));
        } else request.resolve(data.answer);
    };
    worker.postMessage({ type: "load" });
    return {
        get failed() { return Boolean(stopped); },
        ready,
        async generate(prompt, onGenerationProgress) {
            await ready;
            if (stopped) throw stopped;
            const id = ++requestId;
            return new Promise((resolve, reject) => {
                pending.set(id, { resolve, reject, onGenerationProgress });
                try {
                    worker.postMessage({ type: "generate", id, prompt, reportProgress: typeof onGenerationProgress === "function" });
                } catch (error) {
                    pending.delete(id);
                    reject(error);
                }
            });
        },
        dispose() { stop(new Error("Local model closed.")); },
    };
}
