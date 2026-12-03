// Single-user, thinking-disabled branch of the pinned publisher chat_template.jinja.
export function formatChat(prompt) {
    return "<|startoftext|><|im_start|>user\n" + prompt.trim() + "<|im_end|>\n<|im_start|>assistant\n<think></think>";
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
function nextToken(scores) {
    let token = -1, best = -Infinity;
    for (let i = 0; i < scores.length; i++) {
        if (Number.isNaN(scores[i]) || scores[i] === Infinity) throw new Error("Non-finite model logits.");
        if (scores[i] > best) { best = scores[i]; token = i; }
    }
    if (token < 0) throw new Error("The local model produced no valid token.");
    return token;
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
        async generate(prompt) {
            if (typeof prompt !== "string" || !prompt.trim()) throw requestError("An input prompt is required.");
            const ids = tokenizer.encode(formatChat(prompt), { add_special_tokens: false }).ids;
            const budget = Math.min(4096, config.max_position_embeddings - ids.length);
            if (budget < 128) throw requestError("Input exceeds the local model context.");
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
                    return nextToken(out.logits.data);
                } finally {
                    for (const t of Object.values(input)) t.dispose();
                    if (out) for (const t of Object.values(out)) t.dispose();
                }
            }
            try {
                let token;
                for (let i = 0; i < ids.length; i += 256) token = await step(ids.slice(i, i + 256));
                const answer = [];
                while (token !== config.eos_token_id && answer.length < budget) {
                    answer.push(token);
                    if (answer.length < budget) token = await step([token]);
                }
                if (token !== config.eos_token_id) throw requestError("The local model ran out of answer tokens.");
                const text = answer.length ? tokenizer.decode(answer, { skip_special_tokens: true }).replace(/^\s*(?:<think>[\s\S]*?<\/think>\s*)+/, "").trim() : "";
                if (!text || text.startsWith("<think>")) throw requestError("The local model returned no completed answer.");
                return text;
            } finally {
                for (const t of Object.values(cache)) t.dispose();
            }
        },
        dispose() { return session.release(); },
    };
}
