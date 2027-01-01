# ACP harness scorecard

Per-pass costs include failed attempts and exclude skips. Elapsed time excludes startup. Total time includes startup, turns and any resume for successful attempts. Fresh input excludes cache reads. Output includes thought tokens.

Distributions show median / nearest-rank p95 or a single observation. Parentheses show sample counts for partial coverage. — means unavailable or undefined.

## Offline · simulated usage · claude-sonnet-4-6 · messages-adapter

### Scorecard

| Task | Agent | Pass/attempts | Pass % | Skip | ms/pass | Tokens/pass | Req/pass | Tools/pass |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cancel | claude | 1/1 | 100% | 0 | 62.17 | — | 2 | 0 |
| resume | claude | 1/1 | 100% | 0 | 75.62 | — | 2 | 0 |
| stream | claude | 1/1 | 100% | 0 | 66.49 | — | 1 | 0 |
| tool | claude | 1/1 | 100% | 0 | 69.59 | — | 2 | 1 |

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
| cancel | claude | 143.47 | 81.3 | 35.54 | 62.17 | 10.92 | — | 1.72 |
| resume | claude | 357 | 98.41 | 34.55 | 75.62 | — | 182.97 | 1.58 |
| stream | claude | 150.55 | 84.06 | 40.12 | 66.49 | — | — | 4.13 |
| tool | claude | 175.03 | 105.44 | 63.24 | 69.59 | — | — | 1.27 |

### Resources · medians except peak

| Task | Agent | Max peak MiB | Idle MiB | CPU ms | Write B | Context switches |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| cancel | claude | 173.99 | 173.17 | 160 | 0 | 884 |
| resume | claude | 167.14 | 164.87 | 400 | 0 | 1389 |
| stream | claude | 167.24 | 163.77 | 180 | 0 | 735 |
| tool | claude | 170.1 | 168.59 | 190 | 0 | 885 |

## Offline · simulated usage · gpt-5.4 · responses

### Scorecard

| Task | Agent | Pass/attempts | Pass % | Skip | ms/pass | Tokens/pass | Req/pass | Tools/pass |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cancel | codex | 1/1 | 100% | 0 | 110.07 | — | 2 | 0 |
| cancel | fx | 1/1 | 100% | 0 | 51.23 | — | 2 | 0 |
| cancel | lumen | 1/1 | 100% | 0 | 15.32 | — | 2 | 0 |
| cancel | opencode | 1/1 | 100% | 0 | 166.16 | — | 2 | 0 |
| cancel | pi | 1/1 | 100% | 0 | 39.53 | — | 2 | 0 |
| resume | codex | 1/1 | 100% | 0 | 132.42 | — | 2 | 0 |
| resume | fx | 1/1 | 100% | 0 | 77.25 | — | 2 | 0 |
| resume | lumen | 1/1 | 100% | 0 | 29.28 | — | 2 | 0 |
| resume | opencode | 1/1 | 100% | 0 | 248.1 | — | 2 | 0 |
| resume | pi | 1/1 | 100% | 0 | 61.89 | — | 2 | 0 |
| stream | codex | 1/1 | 100% | 0 | 82.56 | — | 1 | 0 |
| stream | fx | 1/1 | 100% | 0 | 34.22 | — | 1 | 0 |
| stream | lumen | 1/1 | 100% | 0 | 10.27 | — | 1 | 0 |
| stream | opencode | 1/1 | 100% | 0 | 108.53 | — | 1 | 0 |
| stream | pi | 1/1 | 100% | 0 | 30.91 | — | 1 | 0 |
| tool | codex | 1/1 | 100% | 0 | 141.81 | — | 2 | 1 |
| tool | fx | 1/1 | 100% | 0 | 42.86 | — | 2 | 1 |
| tool | lumen | 1/1 | 100% | 0 | 15.05 | — | 2 | 1 |
| tool | opencode | 1/1 | 100% | 0 | 139.1 | — | 2 | 1 |
| tool | pi | 1/1 | 100% | 0 | 36.95 | — | 2 | 1 |

### Fixture accounting · synthetic tokens

| Task | Agent | Expected | ACP reported |
| --- | --- | ---: | ---: |
| resume | codex | 240 | 240 |
| resume | fx | 240 | 240 |
| resume | lumen | 240 | 240 |
| resume | opencode | 240 | 240 |
| resume | pi | 240 | 240 |
| stream | codex | 120 | 120 |
| stream | fx | 120 | 120 |
| stream | lumen | 120 | 120 |
| stream | opencode | 120 | 120 |
| stream | pi | 120 | 120 |
| tool | codex | 240 | 240 |
| tool | fx | 240 | 240 |
| tool | lumen | 240 | 240 |
| tool | opencode | 240 | 240 |
| tool | pi | 240 | 240 |

### Usage per pass

| Task | Agent | Prompt B | Output B |
| --- | --- | ---: | ---: |
| cancel | codex | 108893 | 937 |
| cancel | fx | 75737 | 937 |
| cancel | lumen | 56701 | 937 |
| cancel | opencode | 52307 | 937 |
| cancel | pi | 11137 | 937 |
| resume | codex | 109033 | 1844 |
| resume | fx | 75793 | 1844 |
| resume | lumen | 57239 | 1844 |
| resume | opencode | 52686 | 1844 |
| resume | pi | 11650 | 1844 |
| stream | codex | 53915 | 922 |
| stream | fx | 37338 | 922 |
| stream | lumen | 28080 | 922 |
| stream | opencode | 25778 | 922 |
| stream | pi | 5260 | 922 |
| tool | codex | 108209 | 922 |
| tool | fx | 74983 | 922 |
| tool | lumen | 56434 | 922 |
| tool | opencode | 51878 | 922 |
| tool | pi | 10808 | 922 |

### Distributions · p50 / p95

| Task | Agent | Total ms | Startup ms | First text ms | Elapsed ms | Cancel ms | Resume ms | Delivery ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cancel | codex | 207.48 | 97.41 | 58.27 | 110.07 | 12.09 | — | 1.52 |
| cancel | fx | 62.7 | 11.47 | 31.52 | 51.23 | 9.73 | — | 0.49 |
| cancel | lumen | 27.33 | 12.01 | 11.39 | 15.32 | 0.8 | — | 0.62 |
| cancel | opencode | 1094.42 | 928.26 | 77.28 | 166.16 | 33.64 | — | 15.03 |
| cancel | pi | 409.55 | 370.02 | 27.54 | 39.53 | 2.98 | — | 7.72 |
| resume | codex | 347.22 | 111.39 | 47.57 | 132.42 | — | 103.42 | 1.16 |
| resume | fx | 107.33 | 15.31 | 36.62 | 77.25 | — | 14.78 | 0.65 |
| resume | lumen | 53.02 | 11.54 | 14.36 | 29.28 | — | 12.19 | 0.66 |
| resume | opencode | 2792.71 | 1076.81 | 99.46 | 248.1 | — | 1467.8 | 12.6 |
| resume | pi | 816.61 | 390.41 | 25.51 | 61.89 | — | 364.31 | 4.57 |
| stream | codex | 176.34 | 93.78 | 53.53 | 82.56 | — | — | 1.87 |
| stream | fx | 46.09 | 11.88 | 29.7 | 34.22 | — | — | 0.44 |
| stream | lumen | 22.37 | 12.1 | 8.73 | 10.27 | — | — | 0.6 |
| stream | opencode | 1170.1 | 1061.57 | 77.74 | 108.53 | — | — | 14.74 |
| stream | pi | 420.01 | 389.1 | 26.99 | 30.91 | — | — | 4.79 |
| tool | codex | 238.6 | 96.79 | 106.91 | 141.81 | — | — | 3.1 |
| tool | fx | 54.74 | 11.88 | 38.16 | 42.86 | — | — | 0.55 |
| tool | lumen | 27.01 | 11.96 | 13.4 | 15.05 | — | — | 0.47 |
| tool | opencode | 1088.82 | 949.72 | 112.68 | 139.1 | — | — | 7.84 |
| tool | pi | 410.8 | 373.85 | 35.16 | 36.95 | — | — | 0.74 |

### Resources · medians except peak

| Task | Agent | Max peak MiB | Idle MiB | CPU ms | Write B | Context switches |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| cancel | codex | 193.85 | 193.85 | 260 | 0 | 5107 |
| cancel | fx | 38.91 | 38.91 | 0 | 0 | 222 |
| cancel | lumen | 29.8 | 29.8 | 10 | 0 | 132 |
| cancel | opencode | 452.37 | 394.3 | 2480 | 0 | 8978 |
| cancel | pi | 133 | 129.12 | 550 | 0 | 1613 |
| resume | codex | 192.85 | 192.85 | 430 | 0 | 7524 |
| resume | fx | 38.71 | 28.35 | 10 | 0 | 252 |
| resume | lumen | 30.1 | 30.1 | 20 | 0 | 184 |
| resume | opencode | 427.15 | 391.95 | 6070 | 0 | 17186 |
| resume | pi | 131.38 | 120.21 | 1080 | 0 | 3054 |
| stream | codex | 190.77 | 190.77 | 200 | 0 | 4266 |
| stream | fx | 38.83 | 38.3 | 0 | 0 | 167 |
| stream | lumen | 30.4 | 30.1 | 10 | 0 | 97 |
| stream | opencode | 445.42 | 399.43 | 2700 | 0 | 8481 |
| stream | pi | 131.19 | 128.82 | 570 | 0 | 1438 |
| tool | codex | 198.24 | 198.24 | 290 | 0 | 4482 |
| tool | fx | 39.24 | 39.24 | 0 | 0 | 188 |
| tool | lumen | 30.24 | 29.93 | 0 | 0 | 135 |
| tool | opencode | 434.65 | 401.01 | 2580 | 0 | 9309 |
| tool | pi | 134.2 | 131.21 | 550 | 0 | 1593 |
