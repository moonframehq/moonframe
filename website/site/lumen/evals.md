# ACP harness scorecard

Per-pass costs include failed attempts and exclude skips. Elapsed time excludes startup. Total time includes startup, turns and any resume for successful attempts. Fresh input excludes cache reads. Output includes thought tokens.

Distributions show median / nearest-rank p95 or a single observation. Parentheses show sample counts for partial coverage. — means unavailable or undefined.

## Offline · simulated usage · claude-sonnet-4-6 · messages-adapter

### Scorecard

| Task | Agent | Pass/attempts | Pass % | Skip | ms/pass | Tokens/pass | Req/pass | Tools/pass |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cancel | claude | 1/1 | 100% | 0 | 56.8 | — | 2 | 0 |
| resume | claude | 1/1 | 100% | 0 | 60.11 | — | 2 | 0 |
| stream | claude | 1/1 | 100% | 0 | 79.13 | — | 1 | 0 |
| tool | claude | 1/1 | 100% | 0 | 49 | — | 2 | 1 |

### Fixture accounting · synthetic tokens

| Task | Agent | Expected | ACP reported |
| --- | --- | ---: | ---: |
| resume | claude | 240 | 240 |
| stream | claude | 120 | 120 |
| tool | claude | 240 | 240 |

### Usage per pass

| Task | Agent | Prompt B | Output B |
| --- | --- | ---: | ---: |
| cancel | claude | 188780 | 937 |
| resume | claude | 189065 | 1844 |
| stream | claude | 93950 | 922 |
| tool | claude | 188289 | 922 |

### Distributions · p50 / p95

| Task | Agent | Total ms | Startup ms | First text ms | Elapsed ms | Cancel ms | Resume ms | Delivery ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cancel | claude | 148.96 | 92.16 | 31.56 | 56.8 | 9.6 | — | 1.49 |
| resume | claude | 218.42 | 71.91 | 24.93 | 60.11 | — | 86.39 | 1.2 |
| stream | claude | 233.83 | 154.7 | 53.08 | 79.13 | — | — | 1.42 |
| tool | claude | 122.61 | 73.6 | 45.2 | 49 | — | — | 0.67 |

### Resources · medians except peak

| Task | Agent | Max peak MiB | Idle MiB | CPU ms | Write B | Context switches |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| cancel | claude | 174.74 | 173.17 | 140 | 577536 | 894 |
| resume | claude | 167.31 | 165.63 | 230 | 651264 | 1412 |
| stream | claude | 165.93 | 165.93 | 220 | 540672 | 1001 |
| tool | claude | 168.6 | 168.6 | 120 | 544768 | 925 |

## Offline · simulated usage · gpt-5.4 · responses

### Scorecard

| Task | Agent | Pass/attempts | Pass % | Skip | ms/pass | Tokens/pass | Req/pass | Tools/pass |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cancel | codex | 1/1 | 100% | 0 | 106.04 | — | 2 | 0 |
| cancel | fx | 1/1 | 100% | 0 | 58.82 | — | 2 | 0 |
| cancel | lumen | 1/1 | 100% | 0 | 57.05 | — | 2 | 0 |
| cancel | opencode | 1/1 | 100% | 0 | 228.5 | — | 2 | 0 |
| cancel | pi | 1/1 | 100% | 0 | 38.61 | — | 2 | 0 |
| cancel | pi-bolt | 1/1 | 100% | 0 | 15.79 | — | 2 | 0 |
| resume | codex | 1/1 | 100% | 0 | 118.13 | — | 2 | 0 |
| resume | fx | 1/1 | 100% | 0 | 53.18 | — | 2 | 0 |
| resume | lumen | 1/1 | 100% | 0 | 28.89 | — | 2 | 0 |
| resume | opencode | 1/1 | 100% | 0 | 334.34 | — | 2 | 0 |
| resume | pi | 1/1 | 100% | 0 | 49.92 | — | 2 | 0 |
| resume | pi-bolt | 1/1 | 100% | 0 | 14.1 | — | 2 | 0 |
| stream | codex | 1/1 | 100% | 0 | 85.55 | — | 1 | 0 |
| stream | fx | 1/1 | 100% | 0 | 39.72 | — | 1 | 0 |
| stream | lumen | 1/1 | 100% | 0 | 20.34 | — | 1 | 0 |
| stream | opencode | 1/1 | 100% | 0 | 144.63 | — | 1 | 0 |
| stream | pi | 1/1 | 100% | 0 | 32 | — | 1 | 0 |
| stream | pi-bolt | 1/1 | 100% | 0 | 38.09 | — | 1 | 0 |
| tool | codex | 1/1 | 100% | 0 | 89.44 | — | 2 | 1 |
| tool | fx | 1/1 | 100% | 0 | 44.2 | — | 2 | 1 |
| tool | lumen | 1/1 | 100% | 0 | 15.7 | — | 2 | 1 |
| tool | opencode | 1/1 | 100% | 0 | 127.35 | — | 2 | 1 |
| tool | pi | 1/1 | 100% | 0 | 44.96 | — | 2 | 1 |
| tool | pi-bolt | 1/1 | 100% | 0 | 26.16 | — | 2 | 1 |

### Fixture accounting · synthetic tokens

| Task | Agent | Expected | ACP reported |
| --- | --- | ---: | ---: |
| resume | codex | 240 | 240 |
| resume | fx | 240 | 240 |
| resume | lumen | 240 | 240 |
| resume | opencode | 240 | 240 |
| resume | pi | 240 | 240 |
| resume | pi-bolt | 240 | 240 |
| stream | codex | 120 | 120 |
| stream | fx | 120 | 120 |
| stream | lumen | 120 | 120 |
| stream | opencode | 120 | 120 |
| stream | pi | 120 | 120 |
| stream | pi-bolt | 120 | 120 |
| tool | codex | 240 | 240 |
| tool | fx | 240 | 240 |
| tool | lumen | 240 | 240 |
| tool | opencode | 240 | 240 |
| tool | pi | 240 | 240 |
| tool | pi-bolt | 240 | 240 |

### Usage per pass

| Task | Agent | Prompt B | Output B |
| --- | --- | ---: | ---: |
| cancel | codex | 108893 | 937 |
| cancel | fx | 75737 | 937 |
| cancel | lumen | 56701 | 937 |
| cancel | opencode | 52307 | 937 |
| cancel | pi | 11137 | 937 |
| cancel | pi-bolt | 15327 | 937 |
| resume | codex | 109033 | 1844 |
| resume | fx | 75793 | 1844 |
| resume | lumen | 57239 | 1844 |
| resume | opencode | 52686 | 1844 |
| resume | pi | 11650 | 1844 |
| resume | pi-bolt | 15840 | 1844 |
| stream | codex | 53915 | 922 |
| stream | fx | 37338 | 922 |
| stream | lumen | 28080 | 922 |
| stream | opencode | 25778 | 922 |
| stream | pi | 5260 | 922 |
| stream | pi-bolt | 7355 | 922 |
| tool | codex | 108209 | 922 |
| tool | fx | 74983 | 922 |
| tool | lumen | 56434 | 922 |
| tool | opencode | 51878 | 922 |
| tool | pi | 10808 | 922 |
| tool | pi-bolt | 14999 | 922 |

### Distributions · p50 / p95

| Task | Agent | Total ms | Startup ms | First text ms | Elapsed ms | Cancel ms | Resume ms | Delivery ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cancel | codex | 363.62 | 257.58 | 48.11 | 106.04 | 9.62 | — | 1.29 |
| cancel | fx | 70.36 | 11.54 | 38.55 | 58.82 | 11.09 | — | 0.38 |
| cancel | lumen | 71.1 | 14.05 | 27.62 | 57.05 | 14.96 | — | 0.65 |
| cancel | opencode | 1139.18 | 910.68 | 113.18 | 228.5 | 32.34 | — | 10.95 |
| cancel | pi | 370.59 | 331.99 | 23.53 | 38.61 | 4.19 | — | 4.81 |
| cancel | pi-bolt | 54.78 | 38.99 | 6.18 | 15.79 | 3.77 | — | 0.58 |
| resume | codex | 293 | 112.93 | 57.17 | 118.13 | — | 61.95 | 0.87 |
| resume | fx | 86.87 | 21.86 | 34.24 | 53.18 | — | 11.83 | 0.36 |
| resume | lumen | 52.21 | 11.48 | 13.33 | 28.89 | — | 11.84 | 0.41 |
| resume | opencode | 2137.25 | 946.31 | 204.36 | 334.34 | — | 856.6 | 10.72 |
| resume | pi | 651.84 | 319.92 | 22.87 | 49.92 | — | 282 | 3.57 |
| resume | pi-bolt | 63.96 | 34.03 | 5.82 | 14.1 | — | 15.82 | 0.62 |
| stream | codex | 254.33 | 168.78 | 70.26 | 85.55 | — | — | 1.29 |
| stream | fx | 61.67 | 21.95 | 37.07 | 39.72 | — | — | 0.41 |
| stream | lumen | 33.32 | 12.98 | 17.68 | 20.34 | — | — | 0.4 |
| stream | opencode | 1723.41 | 1578.78 | 123.98 | 144.63 | — | — | 20.94 |
| stream | pi | 547.64 | 515.64 | 29.59 | 32 | — | — | 3.56 |
| stream | pi-bolt | 282.19 | 244.1 | 36.5 | 38.09 | — | — | 30.03 |
| tool | codex | 191.68 | 102.24 | 76.79 | 89.44 | — | — | 0.78 |
| tool | fx | 55.93 | 11.72 | 41.87 | 44.2 | — | — | 0.38 |
| tool | lumen | 27.36 | 11.66 | 13.61 | 15.7 | — | — | 0.3 |
| tool | opencode | 985.06 | 857.71 | 102.79 | 127.35 | — | — | 15.97 |
| tool | pi | 376.92 | 331.96 | 42.76 | 44.96 | — | — | 0.82 |
| tool | pi-bolt | 65.58 | 39.42 | 24.31 | 26.16 | — | — | 16.64 |

### Resources · medians except peak

| Task | Agent | Max peak MiB | Idle MiB | CPU ms | Write B | Context switches |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| cancel | codex | 193.8 | 193.8 | 230 | 3006464 | 5740 |
| cancel | fx | 38.08 | 38.08 | 0 | 262144 | 252 |
| cancel | lumen | 30.52 | 30.52 | 0 | 270336 | 216 |
| cancel | opencode | 432.39 | 395.45 | 2480 | 23814144 | 9831 |
| cancel | pi | 132.94 | 130.2 | 490 | 282624 | 1729 |
| cancel | pi-bolt | 72.43 | 72.43 | 20 | 278528 | 252 |
| resume | codex | 193.69 | 193.69 | 280 | 3395584 | 7307 |
| resume | fx | 38.1 | 28.27 | 0 | 327680 | 320 |
| resume | lumen | 30.63 | 30.63 | 0 | 335872 | 259 |
| resume | opencode | 433.34 | 402.77 | 5000 | 24010752 | 17654 |
| resume | pi | 132.71 | 120.09 | 820 | 335872 | 2749 |
| resume | pi-bolt | 71.85 | 64.57 | 30 | 331776 | 334 |
| stream | codex | 191.53 | 191.53 | 290 | 2551808 | 4332 |
| stream | fx | 38.01 | 38.01 | 0 | 237568 | 211 |
| stream | lumen | 30.77 | 30.32 | 10 | 237568 | 148 |
| stream | opencode | 433.63 | 418.05 | 3210 | 23568384 | 8948 |
| stream | pi | 131.23 | 128.9 | 700 | 249856 | 1707 |
| stream | pi-bolt | 72.03 | 72.03 | 270 | 249856 | 210 |
| tool | codex | 198.01 | 198.01 | 190 | 2691072 | 4876 |
| tool | fx | 39.41 | 39.41 | 0 | 258048 | 256 |
| tool | lumen | 30.98 | 30.52 | 0 | 249856 | 193 |
| tool | opencode | 432.15 | 408.22 | 2150 | 23654400 | 9464 |
| tool | pi | 134.5 | 131.38 | 470 | 253952 | 1691 |
| tool | pi-bolt | 73.4 | 73.4 | 30 | 249856 | 229 |
