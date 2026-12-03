// Raw UTF-8 prompt on stdin, final answer on stdout. Requires Node 22 or newer.
import { homedir } from "node:os";
import { join } from "node:path";
import { loadModel, nativeModelId } from "./model.mjs";

if (process.argv[2] === "--model-id") {
    process.stdout.write(nativeModelId + "\n");
    process.exit(0);
}

const cacheDir = process.env.LOCAL_MODEL_CACHE_DIR
    || join(process.env.XDG_CACHE_HOME || join(homedir(), ".cache"), "portfolio-generation");

try {
    const chunks = [];
    for await (const chunk of process.stdin) chunks.push(chunk);
    const prompt = Buffer.concat(chunks).toString("utf8");
    if (!prompt.trim()) throw new Error("An input prompt is required.");
    const model = await loadModel({ platform: "node", cacheDir });
    try { process.stdout.write(await model.generate(prompt)); }
    finally { await model.dispose?.(); }
} catch (error) {
    console.error("Local generation failed:", error.message, error.cause?.message || "");
    process.exitCode = 1;
}
