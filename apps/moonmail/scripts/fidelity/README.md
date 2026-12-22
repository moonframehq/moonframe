# Moonmail Pixel-Fidelity Harness

Compares Moonmail's native GPUI `litehtml` reader (`moonframe-html` + the `moonframe-html-view` GPUI
display-list painter) against macOS `WKWebView` on a synthetic corpus of HTML
email templates.

## Running

```bash
cd apps/moonmail
python3 scripts/fidelity/run.py
```

Options:

- `--width 720 --height 540`: viewport dimensions in CSS pixels
- `--dark`: evaluate `@media (prefers-color-scheme: dark)` in dark mode
- `--fuzz 5.0`: per-channel antialiasing tolerance passed to ImageMagick `compare`
- `--only receipt`: filter templates by substring
- `--gpui-only`: render GPUI snapshots without requiring macOS `WKWebView`

## Outputs (`target/fidelity/`)

- `gpui/*.png`: headless GPUI litehtml renders
- `webkit/*.png`: offscreen WKWebView reference renders
- `pairs/01_<worst>_<pct>pct.png`: 3-up side-by-side PNGs (`GPUI | WKWebView | Diff`) sorted worst-first
- `report.json` and `report.md`: per-page diff percentage, RMSE, and layout/paint timings
