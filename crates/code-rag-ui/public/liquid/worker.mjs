import { assets, loadModel, modelName } from "./model.mjs";
import { download, verify } from "./assets.mjs";

const total = Object.values(assets).reduce((sum, file) => sum + file.size, 0);
const counts = new Map();
let lastProgress = 0;

function progress(message, force = false) {
    if (!force && performance.now() - lastProgress < 150) return;
    lastProgress = performance.now();
    const loaded = Array.from(counts.values()).reduce((sum, count) => sum + count, 0);
    self.postMessage({ type: "progress", progress: { loaded, total, message } });
}

// Keep entries small. Browser cache backends can reject a whole model in one response.
const partSize = 8 * 1024 * 1024;

function partKey(file, offset) {
    return file.url + (file.url.includes("?") ? "&" : "?") + "cachePart=" + offset;
}

async function cachedBytes(cache, file, verifyBytes) {
    const hit = await cache.match(file.url);
    if (!hit) return null;
    if (file.size <= partSize) return verifyBytes(await hit.arrayBuffer(), file);
    const bytes = new Uint8Array(file.size);
    for (let offset = 0; offset < bytes.length; offset += partSize) {
        const part = await cache.match(partKey(file, offset));
        if (!part) return null;
        bytes.set(new Uint8Array(await part.arrayBuffer()), offset);
    }
    return verifyBytes(bytes.buffer, file);
}

async function cacheBytes(cache, file, bytes) {
    if (file.size <= partSize) {
        await cache.put(file.url, new Response(bytes));
        return;
    }
    for (let offset = 0; offset < bytes.byteLength; offset += partSize) {
        const part = new Uint8Array(bytes, offset, Math.min(partSize, bytes.byteLength - offset));
        await cache.put(partKey(file, offset), new Response(part));
    }
    // Publish the marker only after every part has been written.
    await cache.put(file.url, new Response("complete"));
}

async function loadAsset(file, verifyBytes = verify) {
    const load = () => readOrDownload(file, verifyBytes);
    return navigator.locks ? navigator.locks.request("model-" + file.sha256, load) : load();
}

async function readOrDownload(file, verifyBytes) {
    let cache;
    try {
        cache = await caches.open("portfolio-generation-assets-v1");
        const bytes = await cachedBytes(cache, file, verifyBytes);
        if (bytes) {
            counts.set(file.name, file.size);
            progress("Loading cached model");
            return bytes;
        }
    } catch {
        // A disabled, evicted or corrupt cache can be rebuilt from the pinned URL.
    }
    const bytes = await download(file, received => {
        counts.set(file.name, received);
        progress("Downloading " + modelName);
    }, verifyBytes);
    if (cache) {
        try { await cacheBytes(cache, file, bytes); }
        catch (error) { console.warn("Model is available for this visit only:", error.message); }
    }
    return bytes;
}

async function importModule(bytes) {
    const url = URL.createObjectURL(new Blob([bytes], { type: "text/javascript" }));
    try { return await import(url); } finally { URL.revokeObjectURL(url); }
}

let model;
async function handle(data) {
    try {
        if (data.type === "load") {
            progress("Loading " + modelName, true);
            model = await loadModel({ platform: "browser", loadAsset, importModule, initializing: () => progress("Preparing local model", true) });
            self.postMessage({ type: "ready" });
        } else if (data.type === "generate") {
            // Older clients treat any message with their request ID as the final
            // answer. Only send intermediate messages to clients that opt in.
            const report = data.reportProgress === true
                ? progress => self.postMessage({ type: "generation-progress", id: data.id, progress })
                : undefined;
            report?.({ phase: "tokenize" });
            const answer = await model.generate(data.prompt, report);
            self.postMessage({ type: "answer", id: data.id, answer });
        }
    } catch (error) {
        self.postMessage({ type: "error", id: data.id, message: error.message || String(error) });
    }
}

// ONNX Runtime Web runs one graph invocation at a time per worker.
let queued = Promise.resolve();
self.onmessage = ({ data }) => {
    queued = queued.then(() => handle(data));
};
