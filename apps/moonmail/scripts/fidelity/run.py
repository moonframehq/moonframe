#!/usr/bin/env python3
"""Pixel-fidelity harness comparing Moonmail's GPUI litehtml reader against WKWebView.

Renders the synthetic email corpus with both engines at identical viewport
dimensions, computes per-page visual diff scores, writes side-by-side
comparison PNGs (GPUI | WKWebView | Diff heatmap) sorted worst-first, and
emits JSON + Markdown reports.
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

SCRIPT_DIR = pathlib.Path(__file__).resolve().parent
APP_ROOT = SCRIPT_DIR.parent.parent
CORPUS_DIR = SCRIPT_DIR / "corpus"
SWIFT_PEER = SCRIPT_DIR / "webkit_render.swift"


def run_cmd(cmd: list[str], cwd: pathlib.Path | None = None) -> None:
    subprocess.run(cmd, cwd=cwd, check=True)


def find_label_font() -> str | None:
    for candidate in (
        "/System/Library/Fonts/Helvetica.ttc",
        "/System/Library/Fonts/SFNS.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ):
        if pathlib.Path(candidate).exists():
            return candidate
    return None


def compute_diff(
    gpui_png: pathlib.Path,
    webkit_png: pathlib.Path,
    pair_png: pathlib.Path,
    width: int,
    height: int,
    fuzz_pct: float,
) -> dict[str, float]:
    """Compare two PNGs using ImageMagick and write a 3-up side-by-side comparison."""
    with tempfile.TemporaryDirectory() as tmp:
        tmp_dir = pathlib.Path(tmp)
        norm_gpui = tmp_dir / "gpui.png"
        norm_wk = tmp_dir / "webkit.png"
        diff_img = tmp_dir / "diff.png"

        # Normalize both renders to identical dimensions and opaque RGB over white.
        for src, dst in ((gpui_png, norm_gpui), (webkit_png, norm_wk)):
            run_cmd(
                [
                    "magick",
                    str(src),
                    "-background",
                    "white",
                    "-alpha",
                    "remove",
                    "-alpha",
                    "off",
                    "-resize",
                    f"{width}x{height}!",
                    str(dst),
                ]
            )

        # Count pixels differing by more than `fuzz_pct` (AE metric).
        ae_proc = subprocess.run(
            [
                "magick",
                "compare",
                "-metric",
                "AE",
                "-fuzz",
                f"{fuzz_pct}%",
                str(norm_gpui),
                str(norm_wk),
                str(diff_img),
            ],
            capture_output=True,
            text=True,
        )
        # ImageMagick compare exits 0 on identical, 1 on differences, >1 on error.
        if ae_proc.returncode > 1:
            raise RuntimeError(f"magick compare AE failed: {ae_proc.stderr.strip()}")
        ae_text = ae_proc.stderr.strip().split()[0]
        diff_pixels = float(ae_text)
        total_pixels = float(width * height)
        diff_pct = (diff_pixels / total_pixels) * 100.0

        # Compute normalized RMSE (0..1).
        rmse_proc = subprocess.run(
            [
                "magick",
                "compare",
                "-metric",
                "RMSE",
                str(norm_gpui),
                str(norm_wk),
                "null:",
            ],
            capture_output=True,
            text=True,
        )
        if rmse_proc.returncode > 1:
            raise RuntimeError(f"magick compare RMSE failed: {rmse_proc.stderr.strip()}")
        rmse_raw = rmse_proc.stderr.strip()
        rmse_norm = 0.0
        if "(" in rmse_raw and ")" in rmse_raw:
            rmse_norm = float(rmse_raw.split("(")[1].split(")")[0])

        # Build 3-up side-by-side comparison: GPUI | WKWebView | Diff.
        font = find_label_font()
        if font:
            def panel(path: pathlib.Path, title: str) -> list[str]:
                return [
                    "(",
                    str(path),
                    "-gravity",
                    "North",
                    "-background",
                    "#1e293b",
                    "-fill",
                    "white",
                    "-font",
                    font,
                    "-pointsize",
                    "13",
                    "-splice",
                    "0x26",
                    "-annotate",
                    "+0+6",
                    title,
                    ")",
                ]

            cmd = [
                "magick",
                *panel(norm_gpui, "GPUI (litehtml)"),
                *panel(norm_wk, "WKWebView"),
                *panel(diff_img, f"Diff ({diff_pct:.2f}%)"),
                "+append",
                str(pair_png),
            ]
        else:
            cmd = [
                "magick",
                str(norm_gpui),
                str(norm_wk),
                str(diff_img),
                "+append",
                str(pair_png),
            ]
        run_cmd(cmd)

        return {
            "diff_pixels": diff_pixels,
            "total_pixels": total_pixels,
            "diff_pct": round(diff_pct, 4),
            "rmse": round(rmse_norm, 5),
        }


def render_webkit_batch(
    peer_bin: pathlib.Path,
    jobs: list[dict[str, object]],
) -> dict[str, int]:
    """Run all WKWebView snapshots through a single warm Swift peer process."""
    proc = subprocess.Popen(
        [str(peer_bin)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
    )
    assert proc.stdin is not None and proc.stdout is not None
    timings: dict[str, int] = {}
    for job in jobs:
        proc.stdin.write(json.dumps(job) + "\n")
        proc.stdin.flush()
        line = proc.stdout.readline()
        if not line:
            raise RuntimeError(f"WKWebView peer exited early on {job['name']}")
        reply = json.loads(line)
        timings[str(job["name"])] = int(reply["us"])
    proc.stdin.close()
    rc = proc.wait()
    if rc != 0:
        raise RuntimeError(f"WKWebView peer exited with status {rc}")
    return timings


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--out",
        type=pathlib.Path,
        default=APP_ROOT / "target" / "fidelity",
        help="Output directory for renders, side-by-side pairs, and reports",
    )
    parser.add_argument("--width", type=int, default=720, help="Viewport width in CSS px")
    parser.add_argument("--height", type=int, default=540, help="Viewport height in CSS px")
    parser.add_argument("--dark", action="store_true", help="Render in dark color scheme")
    parser.add_argument(
        "--fuzz",
        type=float,
        default=5.0,
        help="Per-channel ImageMagick fuzz percentage for antialiasing tolerance",
    )
    parser.add_argument(
        "--gpui-only",
        action="store_true",
        help="Skip WKWebView reference renders (for Linux/Windows)",
    )
    parser.add_argument(
        "--only",
        type=str,
        default="",
        help="Optional substring filter on template filename",
    )
    args = parser.parse_args()

    out_dir = args.out.resolve()
    gpui_dir = out_dir / "gpui"
    wk_dir = out_dir / "webkit"
    html_dir = out_dir / "html"
    pairs_dir = out_dir / "pairs"
    for d in (out_dir, gpui_dir, wk_dir, html_dir, pairs_dir):
        d.mkdir(parents=True, exist_ok=True)

    templates = sorted(CORPUS_DIR.glob("*.html"))
    if args.only:
        templates = [p for p in templates if args.only in p.stem]
    if not templates:
        print("No corpus templates matched.", file=sys.stderr)
        return 1

    # 1. Build moonmail-app with capture feature.
    print("Building moonmail-app (--features capture)...")
    run_cmd(
        [
            "cargo",
            "build",
            "--locked",
            "-p",
            "moonmail-app",
            "--features",
            "capture",
        ],
        cwd=APP_ROOT,
    )
    target_dir = pathlib.Path(
        os.environ.get("CARGO_TARGET_DIR") or str(APP_ROOT.parent.parent / "target")
    )
    moonmail_bin = target_dir / "debug" / "moonmail"

    # 2. Write manifest and invoke GPUI litehtml renderer (which also exports the
    #    exact sanitized HTML documents used for WKWebView parity).
    manifest_path = out_dir / "manifest.json"
    manifest = {
        "width": args.width,
        "height": args.height,
        "dark": args.dark,
        "gpui_dir": str(gpui_dir),
        "html_dir": str(html_dir),
        "cases": [{"name": p.stem, "path": str(p.resolve())} for p in templates],
    }
    manifest_path.write_text(json.dumps(manifest, indent=2), encoding="utf-8")

    gpui_results_path = out_dir / "gpui-results.json"
    print(f"Rendering {len(templates)} templates with GPUI litehtml...")
    run_cmd(
        [
            str(moonmail_bin),
            "reader-fidelity",
            str(manifest_path),
            str(gpui_results_path),
        ],
        cwd=APP_ROOT,
    )
    gpui_results = {
        entry["name"]: entry
        for entry in json.loads(gpui_results_path.read_text(encoding="utf-8"))
    }

    if args.gpui_only or sys.platform != "darwin":
        print(f"GPUI-only renders written to {gpui_dir}")
        return 0

    if shutil.which("magick") is None:
        print("ImageMagick (`magick`) is required for pixel diffs.", file=sys.stderr)
        return 2

    # 3. Compile and run WKWebView reference peer.
    peer_bin = out_dir / "webkit-fidelity-peer"
    print("Compiling WKWebView reference peer...")
    run_cmd(["swiftc", "-O", str(SWIFT_PEER), "-o", str(peer_bin)])

    wk_jobs = [
        {
            "name": p.stem,
            "html_path": str(html_dir / f"{p.stem}.html"),
            "out_png": str(wk_dir / f"{p.stem}.png"),
            "width": args.width,
            "height": args.height,
            "dark": args.dark,
        }
        for p in templates
    ]
    print(f"Rendering {len(templates)} templates with WKWebView...")
    wk_timings = render_webkit_batch(peer_bin, wk_jobs)

    # 4. Score diffs and collect results worst-first.
    rows: list[dict[str, object]] = []
    for p in templates:
        name = p.stem
        gpui_png = gpui_dir / f"{name}.png"
        wk_png = wk_dir / f"{name}.png"
        raw_pair = pairs_dir / f"tmp_{name}.png"
        metrics = compute_diff(gpui_png, wk_png, raw_pair, args.width, args.height, args.fuzz)
        gpui_info = gpui_results.get(name, {})
        rows.append(
            {
                "name": name,
                "diff_pct": metrics["diff_pct"],
                "rmse": metrics["rmse"],
                "gpui_layout_us": gpui_info.get("layout_us", 0),
                "gpui_frame_us": gpui_info.get("frame_us", 0),
                "webkit_us": wk_timings.get(name, 0),
                "raw_pair": str(raw_pair),
            }
        )

    rows.sort(key=lambda r: float(r["diff_pct"]), reverse=True)

    # Rename pairs with worst-first rank prefix (01_worst_..., 02_...).
    for idx, row in enumerate(rows, start=1):
        old_path = pathlib.Path(str(row.pop("raw_pair")))
        ranked = pairs_dir / f"{idx:02d}_{row['name']}_{row['diff_pct']:.2f}pct.png"
        old_path.rename(ranked)
        row["pair_png"] = str(ranked)

    avg_diff = sum(float(r["diff_pct"]) for r in rows) / max(len(rows), 1)
    report = {
        "width": args.width,
        "height": args.height,
        "dark": args.dark,
        "fuzz_pct": args.fuzz,
        "average_diff_pct": round(avg_diff, 4),
        "cases": rows,
    }
    (out_dir / "report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")

    md_lines = [
        f"# Moonmail Pixel-Fidelity Report ({args.width}x{args.height}, {'dark' if args.dark else 'light'})",
        "",
        f"Average diff (fuzz {args.fuzz:.1f}%): **{avg_diff:.2f}%** across {len(rows)} templates (sorted worst-first).",
        "",
        "| Rank | Template | Diff % | RMSE | GPUI frame (ms) | WKWebView (ms) | Pair |",
        "|---:|---|---:|---:|---:|---:|---|",
    ]
    for idx, row in enumerate(rows, start=1):
        gpui_ms = float(row["gpui_frame_us"]) / 1000.0
        wk_ms = float(row["webkit_us"]) / 1000.0
        pair_name = pathlib.Path(str(row["pair_png"])).name
        md_lines.append(
            f"| {idx} | `{row['name']}` | {row['diff_pct']:.2f}% | {row['rmse']:.4f} "
            f"| {gpui_ms:.2f} | {wk_ms:.2f} | `pairs/{pair_name}` |"
        )
    report_md = "\n".join(md_lines) + "\n"
    (out_dir / "report.md").write_text(report_md, encoding="utf-8")
    print()
    print(report_md)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
