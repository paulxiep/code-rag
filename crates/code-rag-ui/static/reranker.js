import { createRetrievalModel, serveRetrievalModel, TRANSFORMERS_URL } from "./retrieval-device.mjs";

if (typeof window === "undefined") {
    serveRetrievalModel(async device => {
        const { AutoTokenizer, AutoModelForSequenceClassification } = await import(TRANSFORMERS_URL);
        const id = "Xenova/ms-marco-MiniLM-L-6-v2";
        const tokenizer = await AutoTokenizer.from_pretrained(id);
        const model = await AutoModelForSequenceClassification.from_pretrained(id, { device, dtype: "q8" });
        return async (query, documents) => {
            // A cross-encoder expects a query/document pair and emits a raw logit per pair.
            const scores = [];
            for (const [index, document] of documents.entries()) {
                const inputs = tokenizer(query, { text_pair: document, padding: true, truncation: true });
                const { logits } = await model(inputs);
                const score = logits.data[0];
                if (!Number.isFinite(score)) throw new Error("MS MARCO returned an invalid logit");
                scores.push({ index, score });
            }
            return scores.sort((a, b) => b.score - a.score);
        };
    });
} else {
    const model = createRetrievalModel("reranker", import.meta.url);
    window.__codeRagRerank = model.run;
    window.__codeRagInitReranker = model.init;
}
