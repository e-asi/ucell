# Single-slice execution cost for the same actor handler MIR

Historical November 26, 2026 measurements. Windows, Ryzen 9 7950X, Release builds. The baseline already included earlier cross-slice register work.

## Timing layers for 8192 iterations

Both JIT paths run the same compiled handler, calculate the same result, and update its completed state. The test checked 23 rotating seeds against Rust. It alternated eight rounds, with 60 warmups and 300 timed calls per round. Figures are medians of round medians in µs.

| Path | Before | After | Change |
| --- | ---: | ---: | ---: |
| Ordinary JIT, same MIR | 47.15 | 47.38 | 0.5% |
| Resumable JIT, diagnostic single poll | 154.40 | 77.45 | −49.8% |
| Resumable JIT, 16384 steps | 155.05 | 79.00 | −49.0% |
| Resumable JIT, direct 256-step polls | 183.55 | 132.38 | −27.9% |
| Full actor, 256-step slices, one in-flight request | 213.53 | 164.15 | −23.1% |
| Rust kernel for the same computation | 50.80 | 48.95 | −3.6% |

The diagnostic binary allowed 300000 steps and asserted a single poll. The production per-poll cap in this comparison was 16384 steps. Both JITs executed Cranelift machine code with accounting. Their internal work units differ.

## Breaking down the single-slice difference

Each stage used ten alternating processes with 300 measured calls per round.

| Stage | µs per request | Reduction from previous |
| --- | ---: | ---: |
| Starting point | 155.05 | — |
| Forward results within blocks | 146.75 | 8.30 |
| Funded scalar loops, cross-block registers, edge-based phi inputs | 109.20 | 37.55 |
| Batch block charges and route exceptional prefixes to cold code | 98.90 | 10.30 |
| Reuse validated initialized constant slots | 97.90 | 1.00 |
| Settle outstanding steps and fuel at merges and exits | 77.90 | 20.00 |

The optimized loop checks enough local fuel for the longest forward path then charges the actual instructions taken. Fault and cancellation paths settle work at the correct MIR location. Uninitialized values and tight or shared budgets retain the precise resumable path. The code generation cap was 64 scalar slots, 128 function operations, and 32 non-phi operations per block.

Separate diagnostic runs measured 132.35 µs on the old path without some budget and cancellation checks and 70.53 µs on the final path with cancellation reads folded to false. These changes overlap with staged experiments. Writing all register values back only on return took 200.80 µs.

## Saturated workers and independent short actors

Four long actors per worker each kept four requests in flight. Long requests ran 8192 iterations and short ones ran eight. A separate producer scheduled short requests every 2 ms. Each round sent 850, excluded the first 150, and counted long completions during the middle 1.4 s. Cel versions alternated across 12 paired rounds. Erlang and Tokio each used six rounds per configuration.

| Workers | Cel configuration | Long requests/s | Short mailbox P99 µs | Dispatch P99 µs | Client P99 µs |
| --- | --- | ---: | ---: | ---: | ---: |
| 1 | Before | 4,880 | 4.55 | 5.30 | 176.0 |
| 1 | After | 7,396 | 5.45 | 6.20 | 177.0 |
| 4 | Before | 18,129 | 1.60 | 4.10 | 176.7 |
| 4 | After | 24,630 | 1.40 | 4.25 | 177.4 |

Mailbox time begins at actual enqueue. Dispatch starts at server submission, and the client metric begins at the scheduled send time. The Chinese source includes the corresponding Erlang/OTP 29 and Tokio runs, whose producers and yielding schedules differ.

One-worker paired mailbox P99 change was 1.00 µs (95% interval 0.15–2.05) and throughput ratio 1.518 (1.500–1.529). Four-worker values were −0.20 µs (−0.25–0.00) and 1.356 (1.338–1.379).

## Accounting and compilation cost

For a given seed, accounted resumable paths agreed across the diagnostic slice, 16384-step, 256-step, and full actor runs. The sample ranges were 253147–254745 steps and 3516097–3545450 fuel. The ordinary JIT used a different accounting unit with fuel 16402.

Timing `Executable::prepare` covered MIR validation and machine-code generation, excluding source parsing. First preparation increased from 8.20 to 9.83 ms. Same-process repeated preparation increased from 7.23 to 8.82 ms. Raw samples, results, and hashes are recorded in [the archive](results.json). See [analysis and reproduction](../../README.md).

## Single-worker short-request recheck

Sixteen additional alternating pairs generated 27200 short requests. Mailbox P99 was 4.45 to 5.00 µs, with a paired median increase of 0.50 µs and a 95% interval of 0.10–0.80 µs. Thirteen pairs had higher P99 after the change. Long throughput increased from 4898 to 7426 requests/s. See [run summaries](single-check-runs.csv) and [samples](single-check-samples.csv.gz).
