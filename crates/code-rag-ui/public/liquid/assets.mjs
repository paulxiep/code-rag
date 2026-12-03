export async function verify(bytes, file) {
    if (bytes.byteLength !== file.size) throw new Error("Incomplete asset: " + file.name);
    const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
    const hash = Array.from(digest, byte => byte.toString(16).padStart(2, "0")).join("");
    if (hash !== file.sha256) throw new Error("Asset checksum mismatch: " + file.name);
    return bytes;
}

export async function download(file, onBytes = () => {}, verifyBytes = verify) {
    const response = await fetch(file.url, { credentials: "omit" });
    if (!response.ok || !response.body) throw new Error("Downloading " + file.name + " failed (HTTP " + response.status + ").");
    const bytes = new Uint8Array(file.size);
    const reader = response.body.getReader();
    let used = 0;
    try {
        for (;;) {
            const { done, value } = await reader.read();
            if (done) break;
            if (used + value.length > bytes.length) throw new Error("Unexpected asset size: " + file.name);
            bytes.set(value, used);
            used += value.length;
            onBytes(used);
        }
    } finally {
        reader.releaseLock();
    }
    if (used !== bytes.length) throw new Error("Download interrupted: " + file.name);
    return verifyBytes(bytes.buffer, file);
}
