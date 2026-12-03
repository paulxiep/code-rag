// LiquidAI's plain ONNX export (not the Transformers.js conversion).
export const revision = "57c125dfa29f2d39157e280b1d1f7480b8736d8d";
export const modelBase = "https://huggingface.co/LiquidAI/LFM3-1.7B-ONNX/resolve/" + revision + "/";
const runtimeBase = "https://cdn.jsdelivr.net/npm/onnxruntime-web@1.31.1/dist/";

function file(url, size, sha256) {
    return { url, name: url.slice(url.lastIndexOf("/") + 1), size, sha256 };
}

export const config = file(modelBase + "config.json", 1657, "09b5a4ee2057e03f7773f19181415d7e701030e14e66c594afd1c8d0a476d176");
export const tokenizerJSON = file(modelBase + "tokenizer.json", 17908634, "41927bd314d17d7d7fadb44e10cd0919f7b71528d7741596d8cbd15c6945ec44");
export const tokenizerConfig = file(modelBase + "tokenizer_config.json", 14588, "d264966cb1257e9a9322d399a9921128bcfb190f2b3af8bad80670e98d27cdef");

export const assets = {
    config, tokenizerJSON, tokenizerConfig,
    tokenizerLibrary: file("https://cdn.jsdelivr.net/npm/@huggingface/tokenizers@0.2.0/dist/tokenizers.mjs", 98937, "1c4a848f86156201c033d6cd08c4cf81ae1088552acec3367f31ef086edf5af0"),
    runtime: file(runtimeBase + "ort.webgpu.bundle.min.mjs", 122491, "c90275ffcd0e74e8929f527840ce9339399bfd45f11a74887e4b81a893907b70"),
    wasm: file(runtimeBase + "ort-wasm-simd-threaded.asyncify.wasm", 28747738, "ca319e9539cd0f1e291cf56074760121eaf39650f5dbf84b6e52c07f4b2944ec"),
    graph: file(modelBase + "onnx/model_q4f16.onnx", 268082, "92cfb8854f0bb27e308f0f5b0106de9c4149505ad2e929b2676d6d89541884e5"),
    weights: file(modelBase + "onnx/model_q4f16.onnx_data", 1382930432, "d8c39dc3ebeeaa00ad016d42112e97b7c6131cb255eb2755ea1d05d05ffa73dd"),
    hashLibrary: file("https://cdn.jsdelivr.net/npm/hash-wasm@4.12.0/dist/index.esm.js", 271659, "2d6333a619d7f64adc313a38732425fc0c6f0baaa36c1419cf05672bcd89340d"),
};
