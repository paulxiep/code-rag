// Each URL is a revision-pinned path supplied by a retrieved row and the Pages manifest.
// Stream the response so an absent or inaccurate Content-Length cannot bypass the limit.
const MAX_BYTES = 128 * 1024;
const TIMEOUT_MS = 3000;

async function readSource(url) {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), TIMEOUT_MS);
    try {
        const target = new URL(url);
        if (target.origin !== "https://raw.githubusercontent.com"
            || target.username || target.password || target.search || target.hash
            || !/^\/[^/]+\/[^/]+\/[a-f0-9]{40}\/.+/i.test(target.pathname)) return null;
        const response = await fetch(target, {
            credentials: "omit", redirect: "error", cache: "force-cache", signal: controller.signal,
        });
        if (!response.ok || !response.body || Number(response.headers.get("content-length")) > MAX_BYTES) return null;
        const reader = response.body.getReader();
        const decoder = new TextDecoder("utf-8", { fatal: true });
        let bytes = 0;
        let text = "";
        while (true) {
            const { done, value } = await reader.read();
            if (done) break;
            bytes += value.byteLength;
            if (bytes > MAX_BYTES) return null;
            text += decoder.decode(value, { stream: true });
        }
        text += decoder.decode();
        return text.includes("\0") || !text.trim() ? null : text;
    } catch {
        // Offline, deleted, invalid, oversized, and timed-out files keep their indexed evidence.
        return null;
    } finally {
        controller.abort();
        clearTimeout(timer);
    }
}

export function readRetrievedFiles(urls) {
    return Promise.all(urls.slice(0, 2).map(readSource));
}
