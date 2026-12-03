// Both Trunk targets call this port. The factory owns model selection and
// creates only one worker per page, including when a question arrives early.
let providerPromise;
let status = "Preparing local answer model…";
let reportStatus;

function report(message) {
    status = message;
    reportStatus?.(message);
}

function loadProvider() {
    if (!providerPromise) {
        providerPromise = (async () => {
            const url = new URL("liquid/generator.js", document.baseURI);
            const { createGenerator } = await import(url.href);
            let initializing = true;
            const provider = createGenerator({
                onProgress({ message, loaded, total }) {
                    if (!initializing) return;
                    const percent = total > 0 ? ` ${Math.floor(100 * loaded / total)}%` : "";
                    report(`${message || "Loading local answer model"}${percent}`);
                },
            });
            try {
                await provider.ready;
                report("Local answer model ready");
                return provider;
            } catch (error) {
                provider.dispose();
                throw error;
            } finally {
                initializing = false;
            }
        })();
    }
    return providerPromise;
}

export async function prepareAnswerProvider(listener, retry) {
    reportStatus = listener;
    try {
        if (retry) {
            providerPromise = undefined;
            report("Preparing local answer model…");
        }
        listener(status);
        await loadProvider();
    } finally {
        reportStatus = undefined;
    }
}

export async function generateAnswer(prompt, listener) {
    const provider = await loadProvider();
    return provider.generate(prompt, ({ phase, completed, total }) => {
        if (phase === "tokenize") listener?.("Preparing prompt");
        if (phase === "prefill") listener?.(`Reading retrieved sources · ${completed} of ${total} prompt tokens`);
        if (phase === "decode") listener?.(`Generating answer · ${completed} ${completed === 1 ? "token" : "tokens"}`);
    });
}
