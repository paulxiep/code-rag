import { createRetrievalModel, serveRetrievalModel, TRANSFORMERS_URL } from "./retrieval-device.mjs";

if (typeof window === "undefined") {
    serveRetrievalModel(async device => {
        const { pipeline } = await import(TRANSFORMERS_URL);
        const embed = await pipeline("feature-extraction", "Xenova/bge-small-en-v1.5", {
            device, dtype: "fp32",
        });
        return async text => {
            const output = await embed(text, { pooling: "cls", normalize: true });
            const vector = Array.from(output.data);
            if (vector.length !== 384 || !vector.every(Number.isFinite) || !vector.some(value => value !== 0)) {
                throw new Error("BGE returned an invalid embedding");
            }
            return vector;
        };
    });
} else {
    const model = createRetrievalModel("embedder", import.meta.url);
    window.__codeRagEmbedQuery = model.run;
    window.__codeRagInitEmbedder = model.init;
}
