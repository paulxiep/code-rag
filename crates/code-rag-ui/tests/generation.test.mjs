import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { copyFile, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import test from "node:test";
import { createGenerator } from "../public/liquid/generator.js";
import { createDecoder } from "../public/liquid/liquid-decoder.mjs";
import { loadModel } from "../public/liquid/liquid-browser.mjs";

test("Liquid checks GPU capabilities before requesting model assets", async t => {
    t.mock.getter(globalThis, "navigator", () => ({ gpu: { requestAdapter: async () => ({ features: new Set() }) } }));
    let loads = 0;
    await assert.rejects(loadModel({ loadAsset: () => { loads++; } }), /WebGPU|shader-f16/);
    assert.equal(loads, 0);
});

test("Liquid chunks prefill, advances cached positions, and releases each tensor", async () => {
    const tensors = [];
    class Tensor {
        constructor(type, data, dims) { Object.assign(this, { type, data, dims }); tensors.push(this); }
        dispose() { assert.ok(!this.disposed); this.disposed = true; }
    }
    const lengths = [];
    let tokensSeen = 0;
    const session = {
        async run(feeds) {
            const n = feeds.input_ids.dims[1];
            lengths.push(n);
            assert.equal(feeds.position_ids.data[0], BigInt(tokensSeen));
            assert.equal(feeds.logits_to_keep.data[0], 1n);
            assert.ok(!feeds["past_conv.0"].disposed);
            tokensSeen += n;
            assert.deepEqual(feeds.attention_mask.dims, [1, tokensSeen]);
            const scores = tokensSeen < 514 ? [0, 2, 0] : [0, 0, 2];
            return {
                logits: new Tensor("float32", scores, [1, 1, 3]),
                "present_conv.0": new Tensor("float16", new Uint16Array(2), [1, 1, 2]),
            };
        },
    };
    const tokenizer = {
        encode(text) {
            assert.equal(text, "<|startoftext|><|im_start|>user\nhi<|im_end|>\n<|im_start|>assistant\n<think></think>");
            return { ids: Array(513).fill(1) };
        },
        decode(ids) { assert.deepEqual(ids, [1]); return "answer"; },
    };
    const config = { layer_types: ["conv"], hidden_size: 1, conv_L_cache: 2, eos_token_id: 2, max_position_embeddings: 8192 };
    const decoder = createDecoder({ ort: { Tensor }, session, tokenizer, config, cacheType: "float16" });
    await assert.rejects(decoder.generate(" "), { code: "ERR_GENERATION_REQUEST" });
    config.max_position_embeddings = 512;
    await assert.rejects(decoder.generate("hi"), { code: "ERR_GENERATION_REQUEST" });
    config.max_position_embeddings = 8192;
    assert.equal(await decoder.generate(" hi "), "answer");
    assert.deepEqual(lengths, [256, 256, 1, 1]);
    assert.ok(tensors.every(t => t.disposed));
});

// Node exposes worker_threads separately from the browser Worker global.
class TestWorker {
    static instances = [];
    messages = [];
    constructor() { TestWorker.instances.push(this); }
    postMessage(message) { this.messages.push(message); }
    terminate() { this.terminated = true; }
    send(data) { this.onmessage({ data }); }
}

test("the app can submit during warm-up and receive correlated answers", async t => {
    TestWorker.instances = [];
    const original = globalThis.Worker;
    globalThis.Worker = TestWorker;
    t.after(() => { if (original) globalThis.Worker = original; else delete globalThis.Worker; });
    const progress = [];
    const generator = createGenerator({ onProgress: event => progress.push(event) });
    const worker = TestWorker.instances[0];
    const first = generator.generate("early question");
    const second = generator.generate("another question");
    assert.deepEqual(worker.messages, [{ type: "load" }]);
    worker.send({ type: "progress", progress: { loaded: 10, total: 20 } });
    worker.send({ type: "ready" });
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(worker.messages.slice(1).map(m => m.prompt), ["early question", "another question"]);
    assert.deepEqual(progress, [{ loaded: 10, total: 20 }]);
    worker.send({ type: "answer", id: worker.messages[2].id, answer: "answer two" });
    worker.send({ type: "answer", id: worker.messages[1].id, answer: "answer one" });
    assert.deepEqual(await Promise.all([first, second]), ["answer one", "answer two"]);
    generator.dispose();
});

test("a crashed worker rejects pending requests and the next request opens a new worker", async t => {
    TestWorker.instances = [];
    const original = globalThis.Worker;
    globalThis.Worker = TestWorker;
    t.after(() => { if (original) globalThis.Worker = original; else delete globalThis.Worker; });
    const generator = createGenerator();
    const worker = TestWorker.instances[0];
    worker.send({ type: "ready" });
    const pending = generator.generate("before crash");
    await new Promise(resolve => setImmediate(resolve));
    worker.onerror({ message: "worker failed" });
    await assert.rejects(pending, /worker failed/);
    const next = generator.generate("retry");
    const replacement = TestWorker.instances[1];
    replacement.send({ type: "ready" });
    await new Promise(resolve => setImmediate(resolve));
    replacement.send({ type: "answer", id: replacement.messages[1].id, answer: "recovered" });
    assert.equal(await next, "recovered");
    generator.dispose();
    await assert.rejects(generator.generate("closed"), /closed/);
});

test("native worker reuses the model, recovers from errors and releases on EOF", { timeout: 10_000 }, async t => {
    const dir = await mkdtemp(join(tmpdir(), "code-rag-native-worker-"));
    let child;
    let closed;
    t.after(async () => {
        child?.kill();
        await closed;
        await rm(dir, { recursive: true, force: true });
    });
    const worker = join(dir, "native-worker.mjs");
    await copyFile(new URL("../public/liquid/native-worker.mjs", import.meta.url), worker);
    await copyFile(new URL("../public/liquid/native-model.mjs", import.meta.url), join(dir, "native-model.mjs"));
    await writeFile(join(dir, "model.mjs"), `
        let loads = 0;
        export async function loadModel({ platform, cacheDir }) {
            if (platform !== "node" || cacheDir !== process.env.LOCAL_MODEL_CACHE_DIR) throw new Error("wrong model configuration");
            const id = ++loads;
            if (id === 1) throw new Error("load failed");
            let calls = 0;
            return {
                async generate(prompt) {
                    if (prompt === "too long") throw Object.assign(new Error("request failed"), { code: "ERR_GENERATION_REQUEST" });
                    if (prompt === "broken") throw new Error("session failed");
                    return id + "/" + (++calls) + ": " + prompt;
                },
                dispose() { console.error("released " + id); },
            };
        }
    `);
    child = spawn(process.execPath, [worker], {
        env: { ...process.env, LOCAL_MODEL_CACHE_DIR: dir },
        stdio: ["pipe", "pipe", "pipe"], windowsHide: true,
    });
    closed = once(child, "close");
    const lines = createInterface({ input: child.stdout, crlfDelay: Infinity })[Symbol.asyncIterator]();
    let diagnostics = "";
    child.stderr.setEncoding("utf8").on("data", text => { diagnostics += text; });
    async function response() {
        const line = await lines.next();
        assert.equal(line.done, false, diagnostics);
        return JSON.parse(line.value);
    }
    child.stdin.write('bad JSON\r\n{"prompt":" "}\nnull\n{"prompt":"one"}\n');
    assert.equal(typeof (await response()).error, "string");
    assert.deepEqual(await response(), { error: "An input prompt is required." });
    assert.deepEqual(await response(), { error: "An input prompt is required." });
    assert.deepEqual(await response(), { error: "load failed" });
    for (const prompt of ["hello\nworld", "too long", "again", "broken", "recovered"]) {
        child.stdin.write(JSON.stringify({ prompt }) + "\n");
    }
    assert.deepEqual(await response(), { answer: "2/1: hello\nworld" });
    assert.deepEqual(await response(), { error: "request failed" });
    assert.deepEqual(await response(), { answer: "2/2: again" });
    assert.deepEqual(await response(), { error: "session failed" });
    assert.deepEqual(await response(), { answer: "3/1: recovered" });
    child.stdin.end();
    assert.deepEqual(await closed, [0, null]);
    assert.equal((await lines.next()).done, true);
    assert.deepEqual(diagnostics.trim().split(/\r?\n/), ["released 2", "released 3"]);
});
