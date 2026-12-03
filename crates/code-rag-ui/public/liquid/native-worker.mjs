// One JSON request and response per line on stdin/stdout. Diagnostics use stderr.
import { createInterface } from "node:readline";
import { loadNativeModel } from "./native-model.mjs";

let model;
async function releaseModel() {
    const current = model;
    model = undefined;
    await current?.dispose?.();
}

async function answer(line) {
    const request = JSON.parse(line);
    if (typeof request?.prompt !== "string" || !request.prompt.trim()) {
        throw new Error("An input prompt is required.");
    }
    model ??= await loadNativeModel();
    try {
        const text = await model.generate(request.prompt);
        if (typeof text !== "string" || !text.trim()) throw new Error("The local model returned an empty answer.");
        return { answer: text };
    } catch (error) {
        if (error?.code !== "ERR_GENERATION_REQUEST") await releaseModel();
        throw error;
    }
}

const lines = createInterface({ input: process.stdin, crlfDelay: Infinity, terminal: false });
try {
    for await (const line of lines) {
        let response;
        try {
            response = await answer(line);
        } catch (error) {
            response = { error: error?.message || String(error) };
        }
        // Complete the write before accepting another model request.
        await new Promise((resolve, reject) => {
            process.stdout.write(JSON.stringify(response) + "\n", error => error ? reject(error) : resolve());
        });
    }
} finally {
    lines.close();
    await releaseModel();
}
