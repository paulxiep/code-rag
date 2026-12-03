import assert from "node:assert/strict";
import test from "node:test";
import { readRetrievedFiles } from "../static/read-source.mjs";

const url = "https://raw.githubusercontent.com/owner/repo/" + "a".repeat(40) + "/";

test("reads at most two pinned URLs and preserves order, UTF-8 and line breaks", async t => {
    const fetched = [];
    t.mock.method(globalThis, "fetch", async (path, options) => {
        assert.equal(options.redirect, "error");
        assert.equal(options.credentials, "omit");
        assert.equal(options.cache, "force-cache");
        fetched.push(path.pathname);
        return new Response(path.pathname.split("/").at(-1) + "\n表\n");
    });
    assert.deepEqual(await readRetrievedFiles(["a.py", "b.py", "c.py"].map(p => url + p)), [
        "a.py\n表\n", "b.py\n表\n",
    ]);
    assert.equal(fetched.length, 2);
});

test("rejects redirects, non-pinned hosts, binary bodies and failures without replacing other evidence", async t => {
    let calls = 0;
    t.mock.method(globalThis, "fetch", async () => {
        ++calls;
        return new Response(new Uint8Array([65, 0, 66]));
    });
    assert.deepEqual(await readRetrievedFiles([url + "binary", url.replace("raw.githubusercontent.com", "example.com") + "file"]), [null, null]);
    assert.equal(calls, 1);
    assert.deepEqual(await readRetrievedFiles([url.replace(/a{40}/, "main") + "file"]), [null]);
    assert.equal(calls, 1);
    globalThis.fetch = async () => { throw new TypeError("redirect error"); };
    assert.deepEqual(await readRetrievedFiles([url + "elsewhere"]), [null]);
});

test("enforces byte cap even if content-length is absent or incorrect", async t => {
    let blocked = false;
    t.mock.method(globalThis, "fetch", async (_, { signal }) => {
        signal.addEventListener("abort", () => { blocked = true; });
        return new Response(new ReadableStream({
            start(controller) {
                controller.enqueue(new Uint8Array(100_000).fill(65));
                controller.enqueue(new Uint8Array(70_000).fill(66));
                controller.close();
            },
        }), { headers: { "content-length": "10" } });
    });
    assert.deepEqual(await readRetrievedFiles([url + "large"]), [null]);
    assert.ok(blocked);
});

test("aborts a stalled fetch and returns indexed fallback", async t => {
    t.mock.method(globalThis, "setTimeout", callback => { queueMicrotask(callback); return 0; });
    t.mock.method(globalThis, "fetch", (_, { signal }) => new Promise((_, reject) =>
        signal.addEventListener("abort", () => reject(signal.reason), { once: true })
    ));
    assert.deepEqual(await readRetrievedFiles([url + "slow"]), [null]);
});
