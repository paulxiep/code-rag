import { homedir } from "node:os";
import { join } from "node:path";
import { loadModel } from "./model.mjs";

export function loadNativeModel() {
    const cacheDir = process.env.LOCAL_MODEL_CACHE_DIR
        || join(process.env.XDG_CACHE_HOME || join(homedir(), ".cache"), "portfolio-generation");
    return loadModel({ platform: "node", cacheDir });
}
