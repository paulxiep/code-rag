// Cross-encoder reranking via transformers.js (ms-marco-MiniLM-L-6-v2, ~22MB quantized)
// Lazy-loads the model on first use; cached in IndexedDB after first download.
// Must use AutoTokenizer + AutoModelForSequenceClassification with text_pair,
// NOT pipeline('text-classification') which doesn't handle cross-encoder pairs.

let rerankerPromise;

async function createReranker() {
    const { AutoTokenizer, AutoModelForSequenceClassification } = await import(
        "https://cdn.jsdelivr.net/npm/@huggingface/transformers@3.8.1"
    );
    const tokenizer = await AutoTokenizer.from_pretrained(
        "Xenova/ms-marco-MiniLM-L-6-v2"
    );
    const model = await AutoModelForSequenceClassification.from_pretrained(
        "Xenova/ms-marco-MiniLM-L-6-v2",
        { dtype: "q8" }
    );
    return { tokenizer, model };
}

function loadReranker() {
    rerankerPromise ??= createReranker().catch(error => {
        rerankerPromise = undefined;
        throw error;
    });
    return rerankerPromise;
}

window.__codeRagRerank = async function (query, documents) {
    const { tokenizer, model } = await loadReranker();

    const scores = [];
    for (let i = 0; i < documents.length; i++) {
        const inputs = tokenizer(query, {
            text_pair: documents[i],
            padding: true,
            truncation: true,
        });
        const output = await model(inputs);
        scores.push({ index: i, score: output.logits.data[0] });
    }
    scores.sort((a, b) => b.score - a.score);
    return scores;
};

window.__codeRagInitReranker = async function () {
    await loadReranker();
    return true;
};
