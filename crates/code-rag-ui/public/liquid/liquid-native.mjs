// CPU implementation of the same Liquid model used by the browser worker.
import { createHash, randomUUID } from "node:crypto";
import { createReadStream, createWriteStream, existsSync } from "node:fs";
import { mkdir, readFile, rename, rm, stat } from "node:fs/promises";
import { createRequire } from "node:module";
import { availableParallelism } from "node:os";
import { dirname, join } from "node:path";
import { Readable, Transform } from "node:stream";
import { pipeline } from "node:stream/promises";
import { fileURLToPath } from "node:url";
import { config, modelBase, revision, tokenizerConfig, tokenizerJSON } from "./liquid-assets.mjs";
import { createDecoder } from "./liquid-decoder.mjs";

const graph = {
    name: "model_q4.onnx", url: modelBase + "onnx/model_q4.onnx", size: 352630,
    sha256: "20cacb31ad9c25a28ecb0b0a88937f0033b4d0171ba137596a2305b1e66bf00f",
};
const weights = {
    name: "model_q4.onnx_data", url: modelBase + "onnx/model_q4.onnx_data", size: 1625944064,
    sha256: "aad5286be89c40c53106bc1ca29d20a2dda57e1806df5244c09da852f77b43e8",
};

function nativeDependencies() {
    let dir = dirname(fileURLToPath(import.meta.url));
    while (dir !== dirname(dir)) {
        const packages = join(dir, "native-generation");
        if (existsSync(join(packages, "node_modules", "onnxruntime-node"))) {
            return createRequire(join(packages, "package.json"));
        }
        dir = dirname(dir);
    }
    // A separately located UI_DIST can use Node's standard NODE_PATH.
    return createRequire(import.meta.url);
}

async function verifiedFile(path, file) {
    try {
        if ((await stat(path)).size !== file.size) return false;
        const hash = createHash("sha256");
        for await (const chunk of createReadStream(path)) hash.update(chunk);
        return hash.digest("hex") === file.sha256;
    } catch (error) {
        if (error.code === "ENOENT") return false;
        throw error;
    }
}

async function cacheFile(dir, file) {
    const path = join(dir, file.name);
    if (await verifiedFile(path, file)) return path;
    const response = await fetch(file.url, { credentials: "omit" });
    if (!response.ok || !response.body) throw new Error(`Downloading ${file.name} failed (HTTP ${response.status}).`);
    const temporary = path + "." + randomUUID() + ".part";
    const hash = createHash("sha256");
    let size = 0;
    const check = new Transform({
        transform(bytes, _, done) {
            size += bytes.length;
            if (size > file.size) return done(new Error("Unexpected size for " + file.name));
            hash.update(bytes);
            done(null, bytes);
        },
    });
    try {
        await pipeline(Readable.fromWeb(response.body), check, createWriteStream(temporary, { flags: "wx" }));
        if (size !== file.size || hash.digest("hex") !== file.sha256) {
            throw new Error("Asset checksum mismatch: " + file.name);
        }
        try {
            await rename(temporary, path);
        } catch (error) {
            // Another process can finish first and open the model on Windows.
            const busy = ["EACCES", "EPERM", "EEXIST"].includes(error.code);
            if (!busy || !(await verifiedFile(path, file))) throw error;
        }
    } finally {
        await rm(temporary, { force: true });
    }
    return path;
}

export async function loadModel({ cacheDir }) {
    const require = nativeDependencies();
    let ort, Tokenizer;
    try {
        ort = require("onnxruntime-node");
        ({ Tokenizer } = require("@huggingface/tokenizers"));
    } catch (error) {
        throw new Error("Could not load the native inference dependencies. Run npm ci --prefix native-generation --ignore-scripts from the repository root.", { cause: error });
    }
    const dir = join(cacheDir, "LiquidAI-LFM3-1.7B-ONNX-" + revision.slice(0, 8));
    await mkdir(dir, { recursive: true });
    const [graphPath, , ...jsonPaths] = await Promise.all(
        [graph, weights, config, tokenizerJSON, tokenizerConfig].map(file => cacheFile(dir, file))
    );
    const [settings, vocabulary, tokenizerSettings] = await Promise.all(
        jsonPaths.map(async path => JSON.parse(await readFile(path, "utf8")))
    );
    const tokenizer = new Tokenizer(vocabulary, tokenizerSettings);
    const session = await ort.InferenceSession.create(graphPath, {
        executionProviders: ["cpu"],
        intraOpNumThreads: Math.min(availableParallelism(), 8),
    });
    return createDecoder({ ort, session, tokenizer, config: settings, cacheType: "float32" });
}
