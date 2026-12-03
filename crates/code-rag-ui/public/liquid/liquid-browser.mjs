import { assets } from "./liquid-assets.mjs";
import { cacheNames, createDecoder } from "./liquid-decoder.mjs";

export async function loadModel({ loadAsset, importModule, initializing = () => {} }) {
    const adapter = await globalThis.navigator?.gpu?.requestAdapter({ powerPreference: "high-performance" });
    if (!adapter?.features.has("shader-f16")) {
        throw new Error("Liquid requires a browser with WebGPU and GPU support for shader-f16.");
    }
    const readJSON = async file => JSON.parse(new TextDecoder().decode(await loadAsset(file)));
    const readModule = async file => importModule(await loadAsset(file));
    const [ort, { Tokenizer }, { createSHA256 }, config, vocab, tokenizerConfig, wasm, graph] = await Promise.all([
        readModule(assets.runtime), readModule(assets.tokenizerLibrary), readModule(assets.hashLibrary),
        readJSON(assets.config), readJSON(assets.tokenizerJSON), readJSON(assets.tokenizerConfig),
        loadAsset(assets.wasm), loadAsset(assets.graph),
    ]);
    const tokenizer = new Tokenizer(vocab, tokenizerConfig);
    ort.env.webgpu.adapter = adapter;
    ort.env.wasm.numThreads = 1;
    ort.env.wasm.wasmBinary = new Uint8Array(wasm);
    // SubtleCrypto.digest copies the whole input. Feed the digest incrementally
    // to avoid an additional 1.38 GB allocation on both downloads and cache hits.
    async function verifyWeights(bytes, file) {
        if (bytes.byteLength !== file.size) throw new Error("Incomplete asset: " + file.name);
        const hash = await createSHA256();
        for (let i = 0; i < bytes.byteLength; i += 8 * 1024 * 1024) {
            hash.update(new Uint8Array(bytes, i, Math.min(8 * 1024 * 1024, bytes.byteLength - i)));
        }
        if (hash.digest("hex") !== file.sha256) throw new Error("Asset checksum mismatch: " + file.name);
        return bytes;
    }
    const weights = await loadAsset(assets.weights, verifyWeights);
    initializing();
    const cacheLocations = Object.fromEntries(cacheNames(config).map(([, output]) => [output, "gpu-buffer"]));
    const session = await ort.InferenceSession.create(new Uint8Array(graph), {
        executionProviders: [{ name: "webgpu", enableMatmulFp32Accumulation: true }],
        externalData: [{ path: assets.weights.name, data: new Uint8Array(weights) }],
        preferredOutputLocation: { ...cacheLocations, logits: "cpu" },
    });
    // The instantiated runtime has copied its WASM; let the download buffer go.
    delete ort.env.wasm.wasmBinary;
    return createDecoder({ ort, session, tokenizer, config, cacheType: "float16" });
}
