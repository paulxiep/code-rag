export { assets } from "./liquid-assets.mjs";
export const modelName = "Liquid LFM3-1.7B";
export const modelId = "liquid-lfm3-1.7b-57c125df-webgpu-q4f16-v1";
export const nativeModelId = "liquid-lfm3-1.7b-57c125df-cpu-q4-v1";
export async function loadModel(options) {
    const provider = options.platform === "node"
        ? await import("./liquid-native.mjs")
        : await import("./liquid-browser.mjs");
    return provider.loadModel(options);
}
