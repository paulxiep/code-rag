// Pinned Liquid tokenizer added-token IDs. Both native and WebGPU use this vocabulary.
const START_OF_TEXT = 124894, END_OF_TEXT = 124895, START_OF_TURN = 124899;
const THINK_START = 124901, THINK_END = 124902;
const RAG_ANSWER_TOKENS = 256;

function chatPrompt(prompt) {
    const text = prompt.trim();
    // build_prompt() places app instructions first, then retrieved evidence and
    // the user's question. Preserve that textual port for other providers and for raw CLI input.
    const divider = "\n\n---\n\n";
    const first = text.indexOf(divider);
    const rag = first > 0 && !text.slice(0, first).includes("\n")
        && text.includes(divider + "**Question:** ", first + divider.length);
    // The pinned publisher Jinja uses these exact role delimiters and the
    // closed reasoning block for enable_thinking=False. Literal controls in a
    // pasted snippet must not open a new ChatML role.
    const literal = value => value.replace(/<(?=\|(?:im_start|im_end|startoftext|endoftext)\|>)/g, "<\u200b");
    let formatted = "<|startoftext|>";
    if (rag) formatted += "<|im_start|>system\n" + literal(text.slice(0, first)) + "<|im_end|>\n";
    const user = rag ? text.slice(first + divider.length) : text;
    formatted += "<|im_start|>user\n" + literal(user) + "<|im_end|>\n<|im_start|>assistant\n<think></think>";
    // Prefill the answer label as assistant content. This helps the small
    // model go directly into final-answer prose even for long source excerpts.
    return { formatted: formatted + (rag ? "Answer:" : ""), rag };
}

export function formatChat(prompt) {
    return chatPrompt(prompt).formatted;
}

export function cacheNames(config) {
    const names = [];
    config.layer_types.forEach((kind, layer) => {
        if (kind === "conv") names.push(["past_conv." + layer, "present_conv." + layer, [1, config.hidden_size, config.conv_L_cache]]);
        else for (const side of ["key", "value"]) names.push([
            "past_key_values." + layer + "." + side, "present." + layer + "." + side,
            [1, config.num_key_value_heads, 0, config.head_dim],
        ]);
    });
    return names;
}

// Deterministic decoding follows the publisher's ONNXTextModel.generate reference.
function nextToken(scores, rag) {
    let token = -1, best = -Infinity;
    for (let i = 0; i < scores.length; i++) {
        if (Number.isNaN(scores[i]) || scores[i] === Infinity) throw new Error("Non-finite model logits.");
        if (scores[i] > best && !(rag && i === THINK_START)) { best = scores[i]; token = i; }
    }
    if (token < 0) throw new Error("The local model produced no valid token.");
    return token;
}

function completeSentences(text) {
    // Keep only a completed, visibly direct answer when the token limit is reached.
    // Sentence segmentation respects decimals and source paths such as src/main.rs.
    if (/^(?:<think>|(?:reasoning|analysis|instructions|question)\s*:|(?:we|i) (?:need|should|must) (?:to )?(?:answer|explain|respond|think)|the user (?:asks|wants)|let['’]s (?:think|analy[sz]e))/i.test(text)) return "";
    let end = 0;
    for (const { segment, index } of new Intl.Segmenter("en", { granularity: "sentence" }).segment(text)) {
        if (/[.!?]["'”’)`\]]*$/u.test(segment.trimEnd())) end = index + segment.length;
    }
    return text.slice(0, end).trim();
}

// A rejected request leaves the inference session usable for the next prompt.
function requestError(message) {
    return Object.assign(new Error(message), { code: "ERR_GENERATION_REQUEST" });
}

export function createDecoder({ ort, session, tokenizer, config, cacheType }) {
    const names = cacheNames(config);
    const int64 = (values, dims) => new ort.Tensor("int64", values, dims);
    const empty = cacheType === "float16" ? Uint16Array : Float32Array;
    return {
        async generate(prompt, onProgress) {
            if (typeof prompt !== "string" || !prompt.trim()) throw requestError("An input prompt is required.");
            const { formatted, rag } = chatPrompt(prompt);
            const ids = tokenizer.encode(formatted, { add_special_tokens: false }).ids;
            const budget = Math.min(rag ? RAG_ANSWER_TOKENS : 4096, config.max_position_embeddings - ids.length);
            if (budget < 128) throw requestError("Input exceeds the local model context.");
            let lastUpdate = -Infinity;
            function report(phase, completed, total) {
                if (!onProgress) return;
                const now = performance.now();
                // Always show the first token and the completed prompt, even on a fast GPU.
                if (now - lastUpdate < 250 && completed !== total && !(phase === "decode" && completed === 1)) return;
                lastUpdate = now;
                onProgress(phase === "prefill" ? { phase, completed, total } : { phase, completed });
            }
            const cache = {};
            for (const [input, , dims] of names) {
                cache[input] = new ort.Tensor(cacheType, new empty(dims.reduce((a, b) => a * b, 1)), dims);
            }
            let count = 0;
            async function step(tokens) {
                const n = tokens.length;
                const input = {
                    input_ids: int64(BigInt64Array.from(tokens, BigInt), [1, n]),
                    attention_mask: int64(new BigInt64Array(count + n).fill(1n), [1, count + n]),
                    position_ids: int64(BigInt64Array.from({ length: n }, (_, i) => BigInt(count + i)), [1, n]),
                    logits_to_keep: int64(BigInt64Array.of(1n), [1]),
                };
                let out;
                try {
                    out = await session.run({ ...input, ...cache });
                    for (const [past, present] of names) {
                        cache[past].dispose();
                        cache[past] = out[present];
                        delete out[present];
                    }
                    count += n;
                    return nextToken(out.logits.data, rag);
                } finally {
                    for (const t of Object.values(input)) t.dispose();
                    if (out) for (const t of Object.values(out)) t.dispose();
                }
            }
            try {
                let token;
                report("prefill", 0, ids.length);
                for (let i = 0; i < ids.length; i += 256) {
                    token = await step(ids.slice(i, i + 256));
                    report("prefill", count, ids.length);
                }
                const answer = [];
                const endOfTurn = token => token === config.eos_token_id ||
                    (rag && (token === START_OF_TURN || token === START_OF_TEXT || token === END_OF_TEXT));
                while (!endOfTurn(token) && answer.length < budget) {
                    answer.push(token);
                    report("decode", answer.length);
                    if (answer.length < budget) token = await step([token]);
                }
                const capped = !endOfTurn(token);
                if (capped && !rag) throw requestError("The local model ran out of answer tokens.");
                // Some generations close a reasoning span without emitting a fresh opening marker.
                const visible = rag ? answer.slice(answer.lastIndexOf(THINK_END) + 1) : answer;
                let text = visible.length ? tokenizer.decode(visible, { skip_special_tokens: true }).replace(/^\s*(?:<think>[\s\S]*?<\/think>\s*)+/, "").trim() : "";
                if (capped) text = completeSentences(text);
                if (!text || text.startsWith("<think>")) throw requestError("The local model returned no completed answer.");
                return text;
            } finally {
                for (const t of Object.values(cache)) t.dispose();
            }
        },
        dispose() { return session.release(); },
    };
}
