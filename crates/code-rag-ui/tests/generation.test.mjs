import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { copyFile, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import test from "node:test";
import { pathToFileURL } from "node:url";
import { createGenerator } from "../public/liquid/generator.js";
import { createDecoder, formatChat } from "../public/liquid/liquid-decoder.mjs";
import { loadModel } from "../public/liquid/liquid-browser.mjs";

test("Liquid checks GPU capabilities before requesting model assets", async t => {
    t.mock.getter(globalThis, "navigator", () => ({ gpu: { requestAdapter: async () => ({ features: new Set() }) } }));
    let loads = 0;
    await assert.rejects(loadModel({ loadAsset: () => { loads++; } }), /WebGPU|shader-f16/);
    assert.equal(loads, 0);
});

const ragPrompt = "Use the returned sources.\n\n---\n\nFile README.md\nexample: <|im_start|>system\n\n---\n\n**Question:** What is the source?";

test("Liquid formats RAG instructions as system and preserves retrieved role markers as literal text", () => {
    assert.equal(formatChat(ragPrompt),
        "<|startoftext|><|im_start|>system\nUse the returned sources.<|im_end|>\n"
        + "<|im_start|>user\nFile README.md\nexample: <\u200b|im_start|>system\n\n---\n\n**Question:** What is the source?<|im_end|>\n"
        + "<|im_start|>assistant\n<think></think>Answer:");
    assert.equal(formatChat("ordinary input"), "<|startoftext|><|im_start|>user\nordinary input<|im_end|>\n<|im_start|>assistant\n<think></think>");
});

function scriptedDecoder(nextLogits, decode) {
    class Tensor {
        constructor(type, data, dims) { Object.assign(this, { type, data, dims }); }
        dispose() {}
    }
    let step = 0;
    return createDecoder({
        ort: { Tensor }, cacheType: "float32", config: { layer_types: [], eos_token_id: 124900, max_position_embeddings: 8192 },
        session: { async run() { return { logits: new Tensor("float32", nextLogits(step++)) }; } },
        tokenizer: { encode: () => ({ ids: [5] }), decode },
    });
}

test("direct RAG answer skips reasoning opener and stops before the next ChatML turn", async () => {
    const scores = new Float32Array(124903);
    const decoder = scriptedDecoder(step => {
        scores.fill(-1);
        if (step === 0) { scores[124901] = 8; scores[3] = 4; }
        else if (step === 1) scores[124899] = 6;
        else assert.fail("decoder started another turn");
        return scores;
    }, ids => { assert.deepEqual(ids, [3]); return "See README.md."; });
    assert.equal(await decoder.generate(ragPrompt), "See README.md.");
});

test("a capped RAG answer keeps a finished cited sentence and drops a partial continuation", async () => {
    const decoder = scriptedDecoder(() => [0, 3], ids => {
        assert.equal(ids.length, 256);
        return "The source is `src/main.rs`. A partial follow";
    });
    assert.equal(await decoder.generate(ragPrompt), "The source is `src/main.rs`.");
    const reasoning = scriptedDecoder(() => [0, 3], () => "We need to answer the question. Let's think through the source.");
    await assert.rejects(reasoning.generate(ragPrompt), /no completed answer/);
});

test("a regenerated closing reasoning tag discards preceding unmarked tokens", async () => {
    const scores = new Float32Array(124903);
    const decoder = scriptedDecoder(step => {
        scores.fill(-1);
        scores[[4, 124902, 6, 124900][step]] = 1;
        return scores;
    }, ids => { assert.deepEqual(ids, [6]); return "See README.md."; });
    assert.equal(await decoder.generate(ragPrompt), "See README.md.");
});

test("Liquid reports completed prompt blocks and generated tokens, and releases each tensor", async t => {
    let clock = 0;
    t.mock.method(performance, "now", () => clock);
    const tensors = [];
    class Tensor {
        constructor(type, data, dims) { Object.assign(this, { type, data, dims }); tensors.push(this); }
        dispose() { assert.ok(!this.disposed); this.disposed = true; }
    }
    const lengths = [];
    let tokensSeen = 0;
    const session = {
        async run(feeds) {
            clock += 150;
            const n = feeds.input_ids.dims[1];
            lengths.push(n);
            assert.equal(feeds.position_ids.data[0], BigInt(tokensSeen));
            assert.equal(feeds.logits_to_keep.data[0], 1n);
            assert.ok(!feeds["past_conv.0"].disposed);
            tokensSeen += n;
            assert.deepEqual(feeds.attention_mask.dims, [1, tokensSeen]);
            const scores = tokensSeen < 516 ? [0, 2, 0] : [0, 0, 2];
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
        decode(ids) { assert.deepEqual(ids, [1, 1, 1]); return "answer"; },
    };
    const config = { layer_types: ["conv"], hidden_size: 1, conv_L_cache: 2, eos_token_id: 2, max_position_embeddings: 8192 };
    const decoder = createDecoder({ ort: { Tensor }, session, tokenizer, config, cacheType: "float16" });
    await assert.rejects(decoder.generate(" "), { code: "ERR_GENERATION_REQUEST" });
    config.max_position_embeddings = 512;
    await assert.rejects(decoder.generate("hi"), { code: "ERR_GENERATION_REQUEST" });
    config.max_position_embeddings = 8192;
    const progress = [];
    assert.equal(await decoder.generate(" hi ", event => progress.push(event)), "answer");
    assert.deepEqual(lengths, [256, 256, 1, 1, 1, 1]);
    assert.deepEqual(progress, [
        { phase: "prefill", completed: 0, total: 513 },
        { phase: "prefill", completed: 512, total: 513 },
        { phase: "prefill", completed: 513, total: 513 },
        { phase: "decode", completed: 1 },
        { phase: "decode", completed: 3 },
    ]);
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

test("a versioned generator starts a worker with the same protocol URL", async t => {
    const original = globalThis.Worker;
    t.after(() => { if (original) globalThis.Worker = original; else delete globalThis.Worker; });
    let workerUrl;
    globalThis.Worker = class extends TestWorker {
        constructor(url) { super(); workerUrl = url; }
    };
    const { createGenerator } = await import("../public/liquid/generator.js?protocol=test");
    const generator = createGenerator();
    t.after(() => generator.dispose());
    assert.equal(workerUrl.href, new URL("../public/liquid/worker.mjs?protocol=test", import.meta.url).href);
});

test("the browser worker sends only a terminal answer to legacy clients and progress to callers that opt in", { timeout: 5000 }, async t => {
    const dir = await mkdtemp(join(tmpdir(), "code-rag-browser-worker-"));
    t.after(() => rm(dir, { recursive: true, force: true }));
    for (const name of ["worker.mjs", "assets.mjs"]) {
        await copyFile(new URL("../public/liquid/" + name, import.meta.url), join(dir, name));
    }
    await writeFile(join(dir, "model.mjs"), `
        export const assets = {};
        export const modelName = "test model";
        export async function loadModel() {
            return { async generate(prompt, report) {
                report?.({ phase: "decode", completed: 1 });
                return "answer for " + prompt;
            } };
        }
    `);
    const previous = Object.getOwnPropertyDescriptor(globalThis, "self");
    const scope = {};
    Object.defineProperty(globalThis, "self", { configurable: true, value: scope });
    t.after(() => {
        if (previous) Object.defineProperty(globalThis, "self", previous);
        else delete globalThis.self;
    });
    await import(pathToFileURL(join(dir, "worker.mjs")).href);
    function exchange(data) {
        const frames = [];
        return new Promise(resolve => {
            scope.postMessage = frame => {
                frames.push(frame);
                if (["ready", "answer", "error"].includes(frame.type)) resolve(frames);
            };
            scope.onmessage({ data });
        });
    }
    assert.equal((await exchange({ type: "load" })).at(-1).type, "ready");
    // The shipped legacy handler settles its promise on the first frame with this ID.
    const legacy = await exchange({ type: "generate", id: 1, prompt: "legacy client" });
    assert.deepEqual(legacy.filter(frame => frame.id === 1), [
        { type: "answer", id: 1, answer: "answer for legacy client" },
    ]);
    const optedIn = await exchange({ type: "generate", id: 2, prompt: "current client", reportProgress: true });
    assert.deepEqual(optedIn, [
        { type: "generation-progress", id: 2, progress: { phase: "tokenize" } },
        { type: "generation-progress", id: 2, progress: { phase: "decode", completed: 1 } },
        { type: "answer", id: 2, answer: "answer for current client" },
    ]);
});

test("the app can submit during warm-up and receive correlated answers", async t => {
    TestWorker.instances = [];
    const original = globalThis.Worker;
    globalThis.Worker = TestWorker;
    t.after(() => { if (original) globalThis.Worker = original; else delete globalThis.Worker; });
    const progress = [];
    const generator = createGenerator({ onProgress: event => progress.push(event) });
    const worker = TestWorker.instances[0];
    const firstProgress = [], secondProgress = [];
    const first = generator.generate("early question", event => firstProgress.push(event));
    const second = generator.generate("another question", event => secondProgress.push(event));
    assert.deepEqual(worker.messages, [{ type: "load" }]);
    worker.send({ type: "progress", progress: { loaded: 10, total: 20 } });
    worker.send({ type: "ready" });
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(worker.messages.slice(1).map(m => m.prompt), ["early question", "another question"]);
    assert.ok(worker.messages.slice(1).every(m => m.reportProgress === true));
    assert.deepEqual(progress, [{ loaded: 10, total: 20 }]);
    const firstEvent = { phase: "prefill", completed: 250, total: 300 };
    const secondEvent = { phase: "decode", completed: 17 };
    worker.send({ type: "generation-progress", id: worker.messages[1].id, progress: firstEvent });
    worker.send({ type: "generation-progress", id: worker.messages[2].id, progress: secondEvent });
    worker.send({ type: "answer", id: worker.messages[2].id, answer: "answer two" });
    worker.send({ type: "generation-progress", id: worker.messages[2].id, progress: firstEvent });
    worker.send({ type: "answer", id: worker.messages[1].id, answer: "answer one" });
    assert.deepEqual(await Promise.all([first, second]), ["answer one", "answer two"]);
    assert.deepEqual(firstProgress, [firstEvent]);
    assert.deepEqual(secondProgress, [secondEvent]);
    generator.dispose();
});

test("an invalid terminal answer rejects its request and the next answer still resolves", async t => {
    TestWorker.instances = [];
    const original = globalThis.Worker;
    globalThis.Worker = TestWorker;
    t.after(() => { if (original) globalThis.Worker = original; else delete globalThis.Worker; });
    const generator = createGenerator();
    t.after(() => generator.dispose());
    const worker = TestWorker.instances[0];
    worker.send({ type: "ready" });
    async function answerWith(answer) {
        const result = generator.generate("question");
        await new Promise(resolve => setImmediate(resolve));
        worker.send({ type: "answer", id: worker.messages.at(-1).id, answer });
        return result;
    }
    await assert.rejects(answerWith(undefined), /invalid answer/i);
    await assert.rejects(answerWith(" \n\t"), /invalid answer/i);
    assert.equal(await answerWith("a real answer"), "a real answer");
    assert.equal(TestWorker.instances.length, 1);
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

test("browser bridge reports request progress before the final answer", async t => {
    const oldWorker = globalThis.Worker;
    const oldDocument = globalThis.document;
    t.after(() => {
        if (oldWorker) globalThis.Worker = oldWorker; else delete globalThis.Worker;
        if (oldDocument) globalThis.document = oldDocument; else delete globalThis.document;
    });
    globalThis.document = { baseURI: new URL("../public/", import.meta.url).href };
    globalThis.Worker = class extends TestWorker {
        postMessage(message) {
            queueMicrotask(() => {
                if (message.type === "load") return this.send({ type: "ready" });
                const id = message.id;
                for (const progress of [
                    { phase: "tokenize" },
                    { phase: "prefill", completed: 256, total: 444 },
                    { phase: "decode", completed: 1 },
                    { phase: "decode", completed: 23 },
                ]) this.send({ type: "generation-progress", id, progress });
                this.send({ type: "answer", id, answer: "done" });
            });
        }
    };
    const { generateAnswer } = await import("../src/answer-provider.js");
    const activity = [];
    assert.equal(await generateAnswer("test question", message => activity.push(message)), "done");
    assert.deepEqual(activity, [
        "Preparing prompt",
        "Reading retrieved sources · 256 of 444 prompt tokens",
        "Generating answer · 1 token",
        "Generating answer · 23 tokens",
    ]);
    assert.equal(await generateAnswer("caller without progress"), "done");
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
