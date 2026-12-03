# Liquid LFM3-1.7B on the GitHub Pages portfolio

## Follow-up with file grounding and the revised decoder

On December 3, 2026, the standalone release build was tested against the public Pages index. In a separate file-only test, retrieval returned `7_wonders/effects.py` and zero code chunks. The app opened the file at its indexed commit and showed Liquid lines 5–35. The answer explained that `Effect.from_dict` constructs a subclass and linked to the declaration on line 6. With the full index, the paired question cited both `effects.py` and `elements.py` and reported that the excerpts showed no `Element` declaration. [Indexed source](https://github.com/paulxiep/portfolio/blob/f4f2ca53d253dfb74c42d7b4c8f2119cd45182b2/7_wonders/effects.py#L5-L35)

All eight stock questions finished and included inline source links. One answer still confused stored body text with its embedding. The earlier grades below apply to their original prompts and decoder.

The Cartodex `Dataset` graph question was also replayed with the same captured question and evidence on one warmed Intel Xe-LPG WebGPU session. The revised RAG decoder puts the instructions in the system message, starts the assistant response with `Answer:`, blocks the opening reasoning token and caps output at 256 tokens. It finished naturally after 157. The earlier decoder omitted the reasoning block from the displayed answer only after it had generated it. [Decoder](../../crates/code-rag-ui/public/liquid/liquid-decoder.mjs)

| Same-input replay | Prompt processing | Tokens generated | Model time including prompt processing |
| --- | ---: | ---: | ---: |
| Earlier decoder | 1.51 s | 1,401 (reasoning block closed at token 1,315) | 65.09 s |
| Revised decoder | 1.48 s | 157 | 7.65 s |

These times exclude retrieval and model startup. The earlier stock-question times below include retrieval.

## Original portfolio trial

Tested December 3, 2026. The Rust UI was built with `trunk build --release --features standalone --public-url /code-rag/`. The test served the packaged application locally at `/code-rag/` and loaded the 12-project index published by [Pages run 39](https://github.com/paulxiep/code-rag/actions/runs/31570219373). Its SHA-256 was `27b6c0d4cada171d864470865e72e3dc6b6eeda81cbcc26441dfd8e12979291c`, the same as in the [earlier browser trial](#earlier-browser-trial).

The browser worker used Liquid’s `model_q4f16.onnx` at revision `57c125dfa29f2d39157e280b1d1f7480b8736d8d` with ONNX Runtime Web 1.31.1, 256-token prefill blocks, and deterministic decoding with the publisher’s non-thinking chat template. First-use assets total 1,430,364,218 bytes, including the tokenizer and runtime. The eight questions, prompts built by the application, BGE embedder and MS MARCO reranker use the existing retrieval pipeline. [Publisher’s ONNX model card](https://huggingface.co/LiquidAI/LFM3-1.7B-ONNX)

## Live browser answers

Liquid returned answer text for all eight questions. Four answers got the main mechanism right, three combined correct details with material errors, and one misidentified a central concept. The assessment uses the implementation in the published index, including definitions that retrieval omitted. Elapsed time covers submission through the finished answer, including retrieval. The two hardware runs overlapped, so these times describe the individual trials. [Exact displayed answers and ranked source cards](liquid_pages_answers.json)

| Question | Liquid answer checked against the indexed code | Comparison with Triolet | Device and time |
| --- | --- | --- | --- |
| Intent classification and retrieval arms | **Mixed.** Correctly connects `QueryIntent` to the `ArmPolicy` gates, identifies the always-on body vector, and describes the comparison override. It repeats an outdated comment saying folders are off for every intent. The implemented policy enables folders for overview, implementation and comparison. It also says `route` looks up the policy. That function looks up the retrieval configuration separately. | Both explained the gate mechanism and misstated the folder policy. The retrieved prompt included the stale comment and omitted the concrete policy table. | Intel Xe-LPG · 302 s |
| Signature and body vectors | **Main mechanism correct.** Describes the optional signature column, separate ranked searches and reciprocal rank fusion. It overstates the demonstrated relevance gains and the browser’s parallel execution. The published arm policy disables signature search after it measured neutral or worse retrieval. | Corrects Triolet’s claim that rank fusion creates one stored embedding. | Intel Xe-LPG · 360 s |
| Call-graph protection from reranking | **Mixed.** Correctly identifies graph-confirmed IDs, including vector collisions that keep their existing scores. It claims that reserving slots makes every graph hit immune to demotion. The soft reserve rescues enough hits to meet a minimum. Explicit caller or callee queries use a separate path that takes structural hits out of reranking. | Corrects Triolet’s claim that `graph_ids` contains every vector hit. | Intel Xe-LPG · 183 s |
| Caravan Compose overrides | **Main mechanism correct.** Identifies the base Compose file, consumer `CARAVAN_RPC_PEERS` and one peer service per container-mode seam. For Fargate, the emitter writes Lambda build definitions. The subsequent `caravan up` process builds, tags and pushes images. | Supplies the peer services that Triolet missed. | Intel Xe-LPG · 89 s |
| Wagon HTTP client and server | **Main mechanism correct.** Describes the identity opt-out, preservation of the trait, generated trait implementation, sync and async dispatch, and Axum router builder. It omits the generated inventory registrations that let the runtime find the client and server factories. | Correctly identifies `PeerEntry` as a field type the macro reuses. Triolet said the macro declared the type. | NVIDIA RTX 5080 · 47 s |
| Invoice confidence | **Main mechanism correct.** Gives the exact weights for validation pass rate (50%), OCR confidence (30%) and field completeness (20%). It adds an unsupported purpose involving Lambda placement. `ValidationResult` holds checks, an aggregate score and review information. | Triolet also got all three weights right and avoided the unrelated deployment claim. | NVIDIA RTX 5080 · 115 s |
| Three trading-agent tiers | **Mixed.** Explains the scalability rationale and correctly distinguishes tier 1 on every tick from tier 2 on triggers. It places `NoiseTrader` in tier 2, though it is a `Tier1AgentType`. It describes tier 3 as asynchronous accounting and optimization. `BackgroundAgentPool` generates simulated liquidity orders. | Produced a usable partial explanation where Triolet returned no answer. | NVIDIA RTX 5080 · 83 s |
| Effect and Element in 7 Wonders | **Materially misleading.** Gives a real effect application but identifies Gym’s `Box`, `MultiBinary` and `Discrete` as an `Element` class and gives a nonexistent definition location. `effects.py` defines `Effect` and its subclasses. `elements.py` defines entities including `Board`, `Card` and `Wonder`. Building a wonder stage applies its effects to the board. | Avoids Triolet’s invented dependency on Quant Trading Gym. Both invented an `Element` abstraction. | NVIDIA RTX 5080 · 42 s |

For the last question, the project's README uses “game elements” for cards and boards. Its Python module is named `elements.py` (plural). Across all nine Python source files at the indexed commit, the exact identifier `Element` occurs zero times. The game imports `Box`, `MultiBinary` and `Discrete` from Gymnasium. The grade concerns Liquid’s assertion that these implement an `Element` class. [Project terminology](https://github.com/paulxiep/portfolio/blob/f4f2ca53d253dfb74c42d7b4c8f2119cd45182b2/7_wonders/README.md#L35) · [Game entities](https://github.com/paulxiep/portfolio/blob/f4f2ca53d253dfb74c42d7b4c8f2119cd45182b2/7_wonders/elements.py#L48) · [Gymnasium imports](https://github.com/paulxiep/portfolio/blob/f4f2ca53d253dfb74c42d7b4c8f2119cd45182b2/7_wonders/game.py#L8)

The table uses questions 1–4 from the Intel run, which started at question 1, and questions 5–8 from the NVIDIA run, which started at question 8. The intended project supplied the leading source for every question. For seven of those eight live submissions, the prompt matched the separately captured reference prompt byte for byte. For the dual-vector question, ten of eleven displayed source cards matched. At rank five, the live run returned the second `upsert_code_chunks` implementation and the reference returned `search_code_signatures`. The first-ranked `DualEmbeddingConfig` source matched in both.

Replaying the exact dual-vector reference prompt directly through the NVIDIA browser worker took 59 seconds. Liquid again got the optional-column and rank-fusion mechanism right. It also claimed the body vector captures BM25 and cross-encoder reranking, which are separate retrieval and ranking operations. This fixed-input check supports the same qualified grade. Its time excludes UI retrieval.

As a separate CPU check, Liquid’s official Q4 graph also answered the 7 Wonders question. It cited the effect implementations and `Board.build_wonder` correctly, then made the same error about Gym observation spaces. This additional answer is outside the eight browser grades.

The Intel run subsequently completed questions 5–8 with the same four reference prompts as NVIDIA. On 7 Wonders it correctly interpreted “elements” as game entities in `elements.py`, then introduced an unrelated Catan example. For the trading tiers it correctly placed `NoiseTrader` in tier 1 and repeated the unsupported asynchronous-accounting explanation for tier 3. Greedy decoding on these two WebGPU devices produced different text from identical prompts.

All 110 displayed source cards in the graded runs matched their entries in the published index by project, type, label, path and, for code, starting line. The grades above assess the claims each answer makes about those sources.

## Controlled evidence checks

Three additional NVIDIA browser-worker runs used the same model and decoding settings. They are diagnostic replays, separate from the eight application grades.

| Change to the captured prompt | Observed result |
| --- | --- |
| Replace the stale paragraph about `ArmPolicy` in the intent question with the corrected source comment. Keep the other retrieved text and the question. | Liquid dropped the false “folders are off for every intent” assertion and correctly distinguished `arm_policy` from `route`. It did not enumerate the per-intent folder settings. The corrected comment will enter the published corpus when Pages ingests the updated code. |
| Keep the stock 7 Wonders evidence. Add one instruction to verify each named type against the source. | Liquid still described `Element` as a game-state type and assigned it a definition in `elements.py`. |
| Keep the stock 7 Wonders question and instructions. Supply the published `elements.py` file summary and the definitions of `Effect`, `Card`, `Wonder`, and `Board.build_wonder` in place of the ordinary retrieval results. | Liquid correctly reported that the evidence defined no `Element` class. It still named unsupported effect subclasses and a nonexistent `Wonder.apply` method. The actual `Wonder.from_dict` constructs stages, and `Board.build_wonder` applies their effects. |

## Pages retrieval and interaction checks after the fixes

Two chunks tied for first on the dual-vector question. One ranked first in body search and second in BM25. The other had the reverse ranks. Their equal reciprocal rank fusion scores left the graph starting point dependent on hash-map iteration order. Only one candidate had graph neighbors, so selecting it changed the fifth code source. Ranking equal fused scores by chunk ID makes this selection repeatable. The four pre-fix probes had identical BGE embeddings, intent and MS MARCO logits.

In the rebuilt Pages frontend, clicking the published `invoice-parse` graph node for `pipeline.ts` generated a query naming the project and basename, and retrieved the exact anchored file at `demo/src/lib/pipeline.ts`. All eight ordinary questions produced byte-identical prompts and the same 110 ranked cards, including displayed scores, before and after this click. All eight final source lists also matched the graded live submissions. The dual-vector question was repeated four more times after a full reload. Each run returned the same prompt, scores and ordering, with `upsert_code_chunks:3438` at code rank five.

A final real RTX 5080 browser submission of the dual-vector question matched that corrected prompt and all 11 source cards. The answer took 30 seconds. It described the optional signature column and rank fusion, then incorrectly claimed that enabling either BM25 or signature search activates both. The implementation gates the two searches independently.

The Pages workflow validator matched the 12 published projects, 5,522 chunks, 5,049 graph nodes, 12,829 graph edges and 5,112 call edges against the six repository trees as of the publishing run. Five projects were ingested from separate clones. The remaining seven kept their top-level directory under the legacy `portfolio` checkout. Current Cartodex has since moved an indexed path, so the source check uses the dated trees.

The browser accepted the first question while the generator's readiness signal was held pending. A test response rendered a Markdown table with inline markup escaped, and both packaged fonts loaded under `/code-rag/`. The retrieval comparison replaced the generator only after prompt assembly. The eight quality grades above used real model inference.

## Earlier browser trial

Tested December 3, 2026 in headless Microsoft Edge. The branch used the GitHub Pages release build flags, BGE-small-en-v1.5, the quantized MS MARCO MiniLM reranker, and the browser Triolet 1.7B adapter. The published index came from [GitHub Actions run 39](https://github.com/paulxiep/code-rag/actions/runs/31570219373), commit `b42c1de`, and has SHA-256 `27b6c0d4cada171d864470865e72e3dc6b6eeda81cbcc26441dfd8e12979291c`.

### Graph clicks and ordinary chat

The Pages job clones five repositories individually and ingests each with `--project-name`. It also ingests the older `portfolio` repository and derives seven project names from its top-level directories. The 5,522 published chunks and 5,049 graph nodes matched the checkout paths for those two layouts. For example, `demo/src/lib/pipeline.ts` belongs to `invoice-parse`, and `7_wonders/effects.py` belongs to `7_wonders`.

In the rebuilt frontend, clicking the actual `pipeline.ts` canvas node produced “What is the role of `pipeline.ts` in the architecture of the `invoice-parse` project?” Its anchored source displayed `demo/src/lib/pipeline.ts`. I submitted all eight ordinary questions before and after the click. Every prepared prompt was byte-identical across the two passes, and all 110 ranked source cards matched, including project, path, type, label and score. This comparison intercepted generation only after retrieval. A separate pass below used the real inference worker to generate answers.

### Generated answers

The first matching project and source are shown for each question. The assessment checks what the answer actually said against the indexed source. Time measures submission to a finished answer on a shared CPU, including retrieval and any first-use work. Some runs overlapped.

| Stock question | Leading evidence | Answer assessment | Time |
| --- | --- | --- | ---: |
| Intent classification and retrieval arms | `code-rag` · `ArmPolicy` | Identified the policy flags and the always-on body vector. Claimed the harness changes gates during a query and misstated the folder policy. | 375 s |
| Signature and body vectors | `code-rag` · `DualEmbeddingConfig` | Explained that declarations and implementations answer different searches. Incorrectly described reciprocal rank fusion as producing one stored embedding. | 273 s |
| Call-graph protection from reranking | `code-rag` · `merge_graph_chunks` | Identified collision handling and reserved slots. Claimed `graph_ids` includes all vector hits. The actual set contains only graph-confirmed IDs, including overlaps. | 246 s |
| Caravan Compose overrides | `caravan` · `EmitFargateBuildOverride`, `EmitComposeOverride` | Correctly identified the emitter, base-file layering and peer environment. Mixed in Fargate and missed the peer service emitted for each container-mode seam. | 231 s |
| Wagon HTTP client and server | `caravan` · `HttpServerFactory`, `HttpAdapterFactory`, `expand_trait` | Described the generated client and router and sync/async dispatch. Incorrectly said the macro defines the `PeerEntry` type itself. | 194 s (repeat 440 s) |
| Invoice confidence | `invoice-parse` · `compute_confidence` | Correctly explained external, reproducible scoring and gave the exact 50% validation, 30% OCR and 20% field-completeness weights. | 139 s |
| Three agent tiers | `quant-trading-gym` · `tier3_count`, `AgentOrchestrator` | The model finished without a usable answer. The UI reported the failure and kept all 20 retrieved sources available. | 579 s |
| Effect and Element in 7 Wonders | `7_wonders` · `elements.py` | Explained that effects alter board state. Invented an exported `Element` type and a dependency on Quant Trading Gym. | 416 s |

All eight searches surfaced the intended project. All 110 source cards referred to paths in that project's published index. Seven questions produced answer text. The invoice confidence explanation was accurate, the 7 Wonders explanation invented a cross-project relationship, and the other five answers mixed correct points with factual errors. In this trial, inspecting the retrieved code was more dependable than accepting the generated explanation.
