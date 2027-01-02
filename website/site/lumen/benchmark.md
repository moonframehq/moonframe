# ACP harness scorecard

Per-pass costs include failed attempts and exclude skips. Elapsed time excludes startup. Total time includes startup, turns and any resume for successful attempts. Fresh input excludes cache reads. Output includes thought tokens.

Distributions show median / nearest-rank p95 or a single observation. Parentheses show sample counts for partial coverage. — means unavailable or undefined.

## Offline · simulated usage · claude-sonnet-4-6 · messages-adapter

### Scorecard

| Task | Agent | Pass/attempts | Pass % | Skip | ms/pass | Tokens/pass | Req/pass | Tools/pass |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| long | claude | 5/5 | 100% | 0 | 1073.96 | — | 100 | 0 |

### Fixture accounting · synthetic tokens

| Task | Agent | Expected | ACP reported |
| --- | --- | ---: | ---: |
| long | claude | 12000 | 12000 |

### Usage per pass

| Task | Agent | Prompt B | Output B |
| --- | --- | ---: | ---: |
| long | claude | 15393277 | 92384 |

### Distributions · p50 / p95

| Task | Agent | Total ms | Startup ms | First text ms | Elapsed ms | Delivery ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| long | claude | 1170.17 / 1411.59 | 80.53 / 99.47 | 26.59 / 34.07 | 1089.64 / 1342.2 | 1.43 / 1.71 |

### Turn checkpoints · medians

| Task | Agent | Turn | First text ms | Elapsed ms | Request B | Idle MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| long | claude | 1 | 26.59 | 34.73 | 93950 | 166.8 (4) |
| long | claude | 10 | 6.07 | 7.66 | 104436 | 170.83 |
| long | claude | 50 | 6.55 | 8.75 | 153104 | 174.41 |
| long | claude | 100 | 10.36 | 12.43 | 213940 | 179.5 |

### Resources · medians except peak

| Task | Agent | Max peak MiB | Idle MiB | CPU ms | Write B | Context switches |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| long | claude | 181.99 | 174.69 | 1280 | 0 | 9165 |

## Offline · simulated usage · gpt-5.4 · responses

### Scorecard

| Task | Agent | Pass/attempts | Pass % | Skip | ms/pass | Tokens/pass | Req/pass | Tools/pass |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| long | codex | 5/5 | 100% | 0 | 3398.22 | — | 100 | 0 |
| long | fx | 5/5 | 100% | 0 | 2041.32 | — | 100 | 0 |
| long | lumen | 5/5 | 100% | 0 | 293.71 | — | 100 | 0 |
| long | opencode | 5/5 | 100% | 0 | 3909.04 | — | 100 | 0 |
| long | pi | 5/5 | 100% | 0 | 476.05 | — | 100 | 0 |

### Fixture accounting · synthetic tokens

| Task | Agent | Expected | ACP reported |
| --- | --- | ---: | ---: |
| long | codex | 12000 | 12000 |
| long | fx | 12000 | 12000 |
| long | lumen | 12000 | 12000 |
| long | opencode | 12000 | 12000 |
| long | pi | 12000 | 12000 |

### Usage per pass

| Task | Agent | Prompt B | Output B |
| --- | --- | ---: | ---: |
| long | codex | 11323222 | 92384 |
| long | fx | 9275327 | 92384 |
| long | lumen | 8161427 | 92384 |
| long | opencode | 8187772 | 92384 |
| long | pi | 6135972 | 92384 |

### Distributions · p50 / p95

| Task | Agent | Total ms | Startup ms | First text ms | Elapsed ms | Delivery ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| long | codex | 3509.9 / 4010.6 | 95.94 / 113.66 | 50.43 / 52.87 | 3396.24 / 3918.99 | 1.28 / 1.46 |
| long | fx | 2046.51 / 2088.59 | 11.49 / 21.62 | 31.01 / 32.12 | 2033.07 / 2076.54 | 0.48 / 0.56 |
| long | lumen | 314.76 / 350.04 | 11.64 / 12.28 | 8.3 / 11.05 | 303.28 / 338.4 | 0.49 / 0.59 |
| long | opencode | 4998.19 / 5298.22 | 934.57 / 1273.56 | 67.55 / 92.55 | 4024.66 / 4143.15 | 11 / 25.02 |
| long | pi | 901.1 / 1012.39 | 376.55 / 432.58 | 28.24 / 31.34 | 468.51 / 609.85 | 4.31 / 6.49 |

### Turn checkpoints · medians

| Task | Agent | Turn | First text ms | Elapsed ms | Request B | Idle MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| long | codex | 1 | 50.43 | 63.76 | 53915 | 190.43 (4) |
| long | codex | 10 | 22.45 | 31.28 | 64671 | 199.53 |
| long | codex | 50 | 21.03 | 30.28 | 112631 | 209.25 |
| long | codex | 100 | 22.94 | 32.27 | 172582 | 214.14 |
| long | fx | 1 | 31.01 | 33.6 | 37338 | 38.17 |
| long | fx | 10 | 19.34 | 20.19 | 47392 | 39.78 |
| long | fx | 50 | 19 | 19.64 | 92192 | 44.18 |
| long | fx | 100 | 19.94 | 20.61 | 148193 | 48.91 |
| long | lumen | 1 | 8.3 | 10.29 | 28080 | 30.27 (4) |
| long | lumen | 10 | 1.85 | 2.45 | 37792 | 30.34 |
| long | lumen | 50 | 1.67 | 2.29 | 81072 | 30.87 |
| long | lumen | 100 | 3.08 | 3.79 | 135173 | 31.36 |
| long | opencode | 1 | 67.55 | 88.34 | 25778 | 438.32 (3) |
| long | opencode | 10 | 23.33 | 36.35 | 35949 | 458.57 |
| long | opencode | 50 | 20.58 | 33.6 | 81309 | 508.04 |
| long | opencode | 100 | 26.74 | 39.5 | 138010 | 568.9 |
| long | pi | 1 | 28.24 | 34.03 | 5260 | 131.72 |
| long | pi | 10 | 3.45 | 4.32 | 15431 | 138.16 |
| long | pi | 50 | 2.9 | 3.65 | 60791 | 151.66 |
| long | pi | 100 | 3.96 | 4.85 | 117492 | 171.18 |

### Resources · medians except peak

| Task | Agent | Max peak MiB | Idle MiB | CPU ms | Write B | Context switches |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| long | codex | 215.84 | 214.14 | 4470 | 0 | 133332 |
| long | fx | 50.78 | 48.91 | 470 | 0 | 5907 |
| long | lumen | 44.02 | 30.6 | 250 | 0 | 4960 |
| long | opencode | 583.56 | 518.69 | 9290 | 0 | 31950 |
| long | pi | 175.56 | 158.31 | 1330 | 0 | 10394 |
