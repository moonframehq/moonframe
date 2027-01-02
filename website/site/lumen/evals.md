# ACP harness scorecard

Per-pass costs include failed attempts and exclude skips. Elapsed time excludes startup. Total time includes startup, turns and any resume for successful attempts. Fresh input excludes cache reads. Output includes thought tokens.

Distributions show median / nearest-rank p95 or a single observation. Parentheses show sample counts for partial coverage. — means unavailable or undefined.

## Offline · simulated usage · claude-sonnet-4-6 · messages-adapter

### Scorecard

| Task | Agent | Pass/attempts | Pass % | Skip | ms/pass | Tokens/pass | Req/pass | Tools/pass |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cancel | claude | 1/1 | 100% | 0 | 488.31 | — | 2 | 0 |
| resume | claude | 1/1 | 100% | 0 | 77.56 | — | 2 | 0 |
| stream | claude | 1/1 | 100% | 0 | 42.23 | — | 1 | 0 |
| tool | claude | 1/1 | 100% | 0 | 60.28 | — | 2 | 1 |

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
| cancel | claude | 584.7 | 96.39 | 458.27 | 488.31 | 9.35 | — | 253.53 |
| resume | claude | 265.45 | 87.56 | 33.52 | 77.56 | — | 100.33 | 1.68 |
| stream | claude | 142.53 | 100.3 | 31.53 | 42.23 | — | — | 1.69 |
| tool | claude | 142.49 | 82.21 | 54.68 | 60.28 | — | — | 1.15 |

### Resources · medians except peak

| Task | Agent | Max peak MiB | Idle MiB | CPU ms | Write B | Context switches |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| cancel | claude | 171.94 | 171.8 | 180 | 577536 | 1059 |
| resume | claude | 167 | 164.78 | 290 | 651264 | 1462 |
| stream | claude | 167.12 | 164.92 | 140 | 540672 | 1032 |
| tool | claude | 169.44 | 168.62 | 150 | 544768 | 931 |

## Offline · simulated usage · gpt-5.4 · responses

### Scorecard

| Task | Agent | Pass/attempts | Pass % | Skip | ms/pass | Tokens/pass | Req/pass | Tools/pass |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cancel | codex | 1/1 | 100% | 0 | 105.5 | — | 2 | 0 |
| cancel | fx | 1/1 | 100% | 0 | 56.36 | — | 2 | 0 |
| cancel | lumen | 1/1 | 100% | 0 | 30.03 | — | 2 | 0 |
| cancel | opencode | 1/1 | 100% | 0 | 158.57 | — | 2 | 0 |
| cancel | pi | 1/1 | 100% | 0 | 47.42 | — | 2 | 0 |
| cancel | pi-bolt | 1/1 | 100% | 0 | 16.46 | — | 2 | 0 |
| resume | codex | 1/1 | 100% | 0 | 94.11 | — | 2 | 0 |
| resume | fx | 1/1 | 100% | 0 | 56.02 | — | 2 | 0 |
| resume | lumen | 1/1 | 100% | 0 | 32.81 | — | 2 | 0 |
| resume | opencode | 1/1 | 100% | 0 | 181.83 | — | 2 | 0 |
| resume | pi | 1/1 | 100% | 0 | 56.7 | — | 2 | 0 |
| resume | pi-bolt | 1/1 | 100% | 0 | 15.49 | — | 2 | 0 |
| stream | codex | 1/1 | 100% | 0 | 60.39 | — | 1 | 0 |
| stream | fx | 1/1 | 100% | 0 | 40.62 | — | 1 | 0 |
| stream | lumen | 1/1 | 100% | 0 | 17.3 | — | 1 | 0 |
| stream | opencode | 1/1 | 100% | 0 | 127.65 | — | 1 | 0 |
| stream | pi | 1/1 | 100% | 0 | 30.3 | — | 1 | 0 |
| stream | pi-bolt | 1/1 | 100% | 0 | 7.45 | — | 1 | 0 |
| tool | codex | 1/1 | 100% | 0 | 82.3 | — | 2 | 1 |
| tool | fx | 1/1 | 100% | 0 | 47.5 | — | 2 | 1 |
| tool | lumen | 1/1 | 100% | 0 | 26.77 | — | 2 | 1 |
| tool | opencode | 1/1 | 100% | 0 | 192.53 | — | 2 | 1 |
| tool | pi | 1/1 | 100% | 0 | 40.46 | — | 2 | 1 |
| tool | pi-bolt | 1/1 | 100% | 0 | 27.65 | — | 2 | 1 |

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
| cancel | codex | 219.9 | 114.4 | 50.52 | 105.5 | 10.18 | — | 1.44 |
| cancel | fx | 68.12 | 11.76 | 36.46 | 56.36 | 10.5 | — | 0.39 |
| cancel | lumen | 41.62 | 11.6 | 16.68 | 30.03 | 3.6 | — | 1.31 |
| cancel | opencode | 1278.18 | 1119.61 | 79.42 | 158.57 | 22.04 | — | 11.75 |
| cancel | pi | 441.01 | 393.59 | 29.06 | 47.42 | 7.06 | — | 3.96 |
| cancel | pi-bolt | 51.21 | 34.75 | 5.88 | 16.46 | 3.61 | — | 0.57 |
| resume | codex | 273.74 | 112.27 | 42.87 | 94.11 | — | 67.36 | 1.18 |
| resume | fx | 79.62 | 11.62 | 37.12 | 56.02 | — | 11.99 | 0.51 |
| resume | lumen | 56.79 | 11.87 | 16.3 | 32.81 | — | 12.11 | 1.29 |
| resume | opencode | 2127.42 | 958.73 | 61.74 | 181.83 | — | 986.86 | 10.95 |
| resume | pi | 748.32 | 358.88 | 26.85 | 56.7 | — | 332.75 | 3.69 |
| resume | pi-bolt | 60.97 | 29.26 | 6.1 | 15.49 | — | 16.22 | 0.63 |
| stream | codex | 176.27 | 115.88 | 47.86 | 60.39 | — | — | 1.31 |
| stream | fx | 52.28 | 11.66 | 36.49 | 40.62 | — | — | 0.47 |
| stream | lumen | 29.12 | 11.82 | 15.16 | 17.3 | — | — | 1.45 |
| stream | opencode | 2584.11 | 2456.46 | 83.06 | 127.65 | — | — | 13.11 |
| stream | pi | 419.47 | 389.18 | 26.21 | 30.3 | — | — | 3.59 |
| stream | pi-bolt | 40.1 | 32.65 | 5.79 | 7.45 | — | — | 0.65 |
| tool | codex | 195.89 | 113.59 | 68.28 | 82.3 | — | — | 0.89 |
| tool | fx | 59.37 | 11.87 | 44.6 | 47.5 | — | — | 0.39 |
| tool | lumen | 38.3 | 11.53 | 23.85 | 26.77 | — | — | 1.34 |
| tool | opencode | 1270.67 | 1078.14 | 163.59 | 192.53 | — | — | 11.27 |
| tool | pi | 374.55 | 334.08 | 37.94 | 40.46 | — | — | 0.96 |
| tool | pi-bolt | 65.49 | 37.84 | 25.73 | 27.65 | — | — | 16.71 |

### Resources · medians except peak

| Task | Agent | Max peak MiB | Idle MiB | CPU ms | Write B | Context switches |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| cancel | codex | 192.09 | 192.09 | 220 | 3006464 | 5409 |
| cancel | fx | 38.57 | 38.57 | 0 | 262144 | 255 |
| cancel | lumen | 29.71 | 29.71 | 0 | 282624 | 207 |
| cancel | opencode | 417.53 | 393.22 | 2900 | 23814144 | 9624 |
| cancel | pi | 129.68 | 129.68 | 570 | 282624 | 1589 |
| cancel | pi-bolt | 72.68 | 72.68 | 30 | 278528 | 250 |
| resume | codex | 192.85 | 192.85 | 300 | 3395584 | 7317 |
| resume | fx | 38.22 | 28.38 | 0 | 327680 | 329 |
| resume | lumen | 29.74 | 29.74 | 0 | 352256 | 265 |
| resume | opencode | 450.51 | 400.46 | 4800 | 24014848 | 18771 |
| resume | pi | 132.51 | 120.43 | 970 | 335872 | 2986 |
| resume | pi-bolt | 71.66 | 64.1 | 30 | 331776 | 332 |
| stream | codex | 192.54 | 192.54 | 180 | 2551808 | 4219 |
| stream | fx | 37.96 | 37.96 | 0 | 237568 | 203 |
| stream | lumen | 29.92 | 29.58 | 0 | 245760 | 143 |
| stream | opencode | 405.1 | 389.41 | 5330 | 23539712 | 10132 |
| stream | pi | 130.65 | 128.71 | 560 | 249856 | 1625 |
| stream | pi-bolt | 71.36 | 71.36 | 20 | 249856 | 209 |
| tool | codex | 198.44 | 198.44 | 220 | 2666496 | 4899 |
| tool | fx | 39.67 | 39.67 | 0 | 258048 | 274 |
| tool | lumen | 30.4 | 30.07 | 0 | 253952 | 196 |
| tool | opencode | 423.86 | 399.13 | 2790 | 23654400 | 9339 |
| tool | pi | 134.38 | 131.35 | 490 | 253952 | 1817 |
| tool | pi-bolt | 73.37 | 73.25 | 40 | 249856 | 250 |
