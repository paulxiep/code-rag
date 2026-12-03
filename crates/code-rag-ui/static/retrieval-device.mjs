export const TRANSFORMERS_URL = "https://cdn.jsdelivr.net/npm/@huggingface/transformers@3.8.1";

// Transformers.js 3.8.1 retains rejected initialization and inference promises in
// its module state. Terminating a failed worker gives the next provider a clean session.
function connect(url, name) {
    const worker = new Worker(url, { type: "module", name });
    let pending;
    let crash;
    worker.onmessage = ({ data }) => {
        if (!pending) return;
        if (data.error !== undefined) pending.reject(new Error(data.error));
        else pending.resolve(data.result);
        pending = undefined;
    };
    worker.onerror = worker.onmessageerror = event => {
        crash = new Error(event.message || "Retrieval worker failed");
        pending?.reject(crash);
        pending = undefined;
    };
    return {
        send(message) {
            if (crash) return Promise.reject(crash);
            return new Promise((resolve, reject) => {
                pending = { resolve, reject };
                worker.postMessage(message);
            });
        },
        close() { worker.terminate(); },
    };
}

export function createRetrievalModel(name, url) {
    // provider identifies the selected ONNX execution provider. ONNX can still
    // assign individual unsupported operators to CPU within a WebGPU session.
    const status = { provider: null, inferred: false, fallbackReason: null };
    (window.__codeRagRetrievalDevices ??= {})[name] = status;
    let connection;
    let tail = Promise.resolve();

    function reset() {
        connection?.close();
        connection = undefined;
        status.provider = null;
        status.inferred = false;
    }

    async function send(provider, args) {
        connection ??= connect(url, name + "-" + provider);
        const result = await connection.send({ provider, args });
        status.provider = provider;
        if (args) status.inferred = true;
        return result;
    }

    async function run(args) {
        let provider = status.provider;
        if (!provider) {
            try {
                const adapter = await navigator.gpu?.requestAdapter({ powerPreference: "high-performance" });
                provider = adapter ? "webgpu" : "wasm";
                status.fallbackReason = adapter ? null : "No WebGPU adapter available";
            } catch (error) {
                provider = "wasm";
                status.fallbackReason = String(error);
            }
        }
        try {
            return await send(provider, args);
        } catch (error) {
            reset();
            if (provider === "wasm") throw error;
            status.fallbackReason = String(error);
            console.warn(name + " WebGPU failed; retrying on WASM.", error);
            try {
                return await send("wasm", args);
            } catch (fallbackError) {
                reset();
                throw new Error(name + " failed on WebGPU (" + error + ") and WASM (" + fallbackError + ")");
            }
        }
    }

    // A fallback can dispose the session. Complete each caller's request,
    // including its retry, before starting another request for this model.
    function enqueue(args) {
        const operation = tail.then(() => run(args));
        tail = operation.catch(() => {});
        return operation;
    }
    return { init: () => enqueue(null), run: (...args) => enqueue(args) };
}

export function serveRetrievalModel(load) {
    let infer;
    self.onmessage = async ({ data: { provider, args } }) => {
        try {
            infer ??= await load(provider);
            self.postMessage({ result: args ? await infer(...args) : true });
        } catch (error) {
            self.postMessage({ error: error?.message ?? String(error) });
        }
    };
}
