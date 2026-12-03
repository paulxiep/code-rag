// Raw UTF-8 prompt on stdin, final answer on stdout. Requires Node 22 or newer.
import { nativeModelId } from "./model.mjs";
import { loadNativeModel } from "./native-model.mjs";

if (process.argv[2] === "--model-id") {
    process.stdout.write(nativeModelId + "\n");
    process.exit(0);
}

try {
    const chunks = [];
    for await (const chunk of process.stdin) chunks.push(chunk);
    const prompt = Buffer.concat(chunks).toString("utf8");
    if (!prompt.trim()) throw new Error("An input prompt is required.");
    const model = await loadNativeModel();
    try { process.stdout.write(await model.generate(prompt)); }
    finally { await model.dispose?.(); }
} catch (error) {
    console.error("Local generation failed:", error.message, error.cause?.message || "");
    process.exitCode = 1;
}
