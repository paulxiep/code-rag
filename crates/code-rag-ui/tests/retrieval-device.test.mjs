import assert from "node:assert/strict";
import test from "node:test";
import { createRetrievalModel, serveRetrievalModel } from "../static/retrieval-device.mjs";

function browser(t, handle, adapter = {}) {
    const workers = [];
    const previousWindow = globalThis.window;
    const previousWorker = globalThis.Worker;
    globalThis.window = {};
    t.mock.getter(globalThis, "navigator", () => ({ gpu: { requestAdapter: async () => adapter } }));
    globalThis.Worker = class {
        constructor(url, options) {
            this.name = options.name;
            this.messages = [];
            workers.push(this);
        }
        async postMessage(message) {
            assert.ok(!this.closed);
            this.messages.push(message);
            try {
                const result = await handle(message, this);
                this.onmessage({ data: { result } });
            } catch (error) {
                this.onmessage({ data: { error: error.message } });
            }
        }
        terminate() { this.closed = true; }
    };
    t.after(() => {
        if (previousWindow) globalThis.window = previousWindow;
        else delete globalThis.window;
        if (previousWorker) globalThis.Worker = previousWorker;
        else delete globalThis.Worker;
    });
    return workers;
}

test("GPU-first warmup is lazy and overlapping calls reuse the same model worker in order", async t => {
    let active = 0;
    const workers = browser(t, async ({ provider, args }) => {
        assert.equal(provider, "webgpu");
        assert.equal(++active, 1);
        await new Promise(resolve => setImmediate(resolve));
        active--;
        return args?.[0] ?? true;
    });
    const model = createRetrievalModel("embedder", "embedder.js");
    assert.equal(workers.length, 0);
    assert.deepEqual(await Promise.all([model.init(), model.run("a"), model.run("b")]), [true, "a", "b"]);
    assert.deepEqual(workers.map(w => w.name), ["embedder-webgpu"]);
    assert.deepEqual(window.__codeRagRetrievalDevices.embedder, {
        provider: "webgpu", inferred: true, fallbackReason: null,
    });
});

test("a GPU inference failure retries the complete rerank request in a fresh WASM worker", async t => {
    t.mock.method(console, "warn", () => {});
    const ranked = [{ index: 1, score: 3.5 }, { index: 0, score: -1 }];
    const workers = browser(t, async ({ provider, args }) => {
        if (!args) return true;
        if (provider === "webgpu") throw new Error("unsupported shader for quantized graph");
        return ranked;
    });
    const model = createRetrievalModel("reranker", "reranker.js");
    await model.init();
    assert.equal(window.__codeRagRetrievalDevices.reranker.inferred, false);
    const args = ["query", ["first", "second"]];
    assert.deepEqual(await Promise.all([model.run(...args), model.run(...args)]), [ranked, ranked]);
    assert.deepEqual(workers.map(w => w.name), ["reranker-webgpu", "reranker-wasm"]);
    assert.ok(workers[0].closed);
    assert.deepEqual(workers[0].messages[1].args, workers[1].messages[0].args);
    assert.equal(workers[1].messages.length, 2);
    assert.match(window.__codeRagRetrievalDevices.reranker.fallbackReason, /unsupported shader/);
    assert.equal(window.__codeRagRetrievalDevices.reranker.provider, "wasm");
});

test("WASM-only devices skip GPU preparation and can retry a transient load failure", async t => {
    let attempts = 0;
    const workers = browser(t, async ({ provider }) => {
        assert.equal(provider, "wasm");
        if (++attempts === 1) throw new Error("fetch failed");
        return true;
    }, null);
    const model = createRetrievalModel("embedder", "embedder.js");
    await assert.rejects(model.init(), /fetch failed/);
    assert.ok(workers[0].closed);
    assert.equal(await model.init(), true);
    assert.deepEqual(workers.map(w => w.name), ["embedder-wasm", "embedder-wasm"]);
    assert.equal(window.__codeRagRetrievalDevices.embedder.provider, "wasm");
});

test("worker warmup and first real request share one loaded model", async t => {
    const messages = [];
    const previousSelf = globalThis.self;
    globalThis.self = { postMessage: message => messages.push(message) };
    t.after(() => { if (previousSelf) globalThis.self = previousSelf; else delete globalThis.self; });
    let loads = 0;
    serveRetrievalModel(async device => {
        assert.equal(++loads, 1);
        assert.equal(device, "webgpu");
        return async (query, text) => [query, text];
    });
    await self.onmessage({ data: { provider: "webgpu", args: null } });
    await self.onmessage({ data: { provider: "webgpu", args: ["q", ["a", "b"]] } });
    assert.deepEqual(messages, [{ result: true }, { result: ["q", ["a", "b"]] }]);
});
