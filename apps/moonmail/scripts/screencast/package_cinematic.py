#!/usr/bin/env python3
"""Add a cinematic Moonmail brand intro and outro to rendered screencasts.

Uses Moonmail's official icons (wax-seal, moon-at, orbit) and palette from
apps/moonmail/assets/icons/wax-seal.svg to render 1920x1080 @ 60 fps intro
and outro sequences with warm stereo sound design, then cross-dissolves them
into and out of the main and captioned MP4s and shifts the SRT timings.
"""

import argparse
import math
import re
import shutil
import subprocess
import tempfile
import wave
from pathlib import Path

import numpy as np

W, H, FPS = 1920, 1080, 60
INTRO_DUR = 4.2
OUTRO_DUR = 5.2
XFADE = 0.6
FONT = "/System/Library/Fonts/SFNS.ttf"
ROOT = Path(__file__).resolve().parents[2]
ICONS = ROOT / "crates/moonmail-app/icons"


def ease_out_cubic(t):
    t = max(0.0, min(1.0, t))
    return 1.0 - (1.0 - t) ** 3


def ease_in_out(t):
    t = max(0.0, min(1.0, t))
    return t * t * (3.0 - 2.0 * t)


def ramp(t, start, end):
    if end <= start:
        return 1.0 if t >= start else 0.0
    return max(0.0, min(1.0, (t - start) / (end - start)))


def load_rgba(path):
    out = subprocess.run(
        ["magick", str(path), "-depth", "8", "RGBA:-"],
        check=True, capture_output=True,
    ).stdout
    dims = subprocess.run(
        ["magick", "identify", "-format", "%w %h", str(path)],
        check=True, capture_output=True, text=True,
    ).stdout.split()
    w, h = int(dims[0]), int(dims[1])
    arr = np.frombuffer(out, dtype=np.uint8).reshape((h, w, 4)).astype(np.float32) / 255.0
    return arr


def render_text_layer(text, size, color, out_path, kerning=0.0, weight_stroke=0.0):
    cmd = [
        "magick", "-background", "none", "-fill", color,
        "-font", FONT, "-pointsize", str(size),
        "-kerning", str(kerning),
    ]
    if weight_stroke > 0:
        cmd += ["-stroke", color, "-strokewidth", str(weight_stroke)]
    cmd += [
        f"label:{text}",
        "-bordercolor", "none", "-border", "24x16",
        "(", "+clone", "-background", "black", "-shadow", "60x14+0+6", ")",
        "+swap", "-background", "none", "-layers", "merge", "+repage",
        f"PNG32:{out_path}",
    ]
    subprocess.run(cmd, check=True)
    return load_rgba(out_path)


def render_pill_layer(text, out_path):
    subprocess.run([
        "magick", "-background", "none", "-fill", "#f6e7c8",
        "-font", FONT, "-pointsize", "28", "-kerning", "0.8",
        f"label:{text}", "-bordercolor", "none", "-border", "28x14",
        "(", "+clone", "-alpha", "extract",
        "-fill", "none", "-draw", "color 0,0 reset", ")",
        "-delete", "1",
        str(out_path),
    ], check=True)
    # Draw crisp rounded pill with subtle cream border and translucent teal/espresso fill
    dims = subprocess.run(
        ["magick", "identify", "-format", "%w %h", str(out_path)],
        check=True, capture_output=True, text=True,
    ).stdout.split()
    w, h = int(dims[0]), int(dims[1])
    r = h // 2
    subprocess.run([
        "magick", "-size", f"{w}x{h}", "xc:none",
        "-fill", "rgba(46,100,98,0.28)", "-stroke", "rgba(246,231,200,0.34)", "-strokewidth", "2",
        "-draw", f"roundrectangle 2,2 {w-3},{h-3} {r},{r}",
        str(out_path), "-gravity", "center", "-composite",
        f"PNG32:{out_path}",
    ], check=True)
    return load_rgba(out_path)


def render_icon_layer(src_png, size, out_path):
    subprocess.run([
        "magick", str(src_png), "-resize", f"{size}x{size}",
        "-bordercolor", "none", "-border", "36x36",
        "(", "+clone", "-background", "black", "-shadow", "70x22+0+14", ")",
        "+swap", "-background", "none", "-layers", "merge", "+repage",
        f"PNG32:{out_path}",
    ], check=True)
    return load_rgba(out_path)


def scale_rgba(img, scale):
    if abs(scale - 1.0) < 1e-3:
        return img
    h, w, _ = img.shape
    nh, nw = max(2, int(round(h * scale))), max(2, int(round(w * scale)))
    # Bilinear resize in pure numpy
    ys = np.linspace(0, h - 1, nh, dtype=np.float32)
    xs = np.linspace(0, w - 1, nw, dtype=np.float32)
    y0 = np.floor(ys).astype(np.int32)
    x0 = np.floor(xs).astype(np.int32)
    y1 = np.minimum(y0 + 1, h - 1)
    x1 = np.minimum(x0 + 1, w - 1)
    wy = (ys - y0)[:, None, None]
    wx = (xs - x0)[None, :, None]
    top = img[y0][:, x0] * (1.0 - wx) + img[y0][:, x1] * wx
    bot = img[y1][:, x0] * (1.0 - wx) + img[y1][:, x1] * wx
    return top * (1.0 - wy) + bot * wy


def blit(canvas, layer, cx, cy, alpha=1.0):
    if alpha <= 1e-4:
        return
    lh, lw, _ = layer.shape
    x0 = int(round(cx - lw / 2.0))
    y0 = int(round(cy - lh / 2.0))
    x1, y1 = x0 + lw, y0 + lh
    cx0, cy0 = max(0, x0), max(0, y0)
    cx1, cy1 = min(W, x1), min(H, y1)
    if cx0 >= cx1 or cy0 >= cy1:
        return
    sub = layer[cy0 - y0:cy1 - y0, cx0 - x0:cx1 - x0]
    a = sub[:, :, 3:4] * alpha
    dst = canvas[cy0:cy1, cx0:cx1]
    canvas[cy0:cy1, cx0:cx1] = dst * (1.0 - a) + sub[:, :, :3] * a


def make_backdrop_fields():
    yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
    nx = (xx - W * 0.5) / (W * 0.5)
    ny = (yy - H * 0.5) / (H * 0.5)
    r2 = nx * nx + ny * ny
    # Base espresso vignette (#1b130e center -> #0e0a08 corners)
    vig = np.exp(-r2 * 0.95)[:, :, None]
    base = np.array([0.055, 0.040, 0.032], dtype=np.float32) + vig * np.array(
        [0.055, 0.038, 0.028], dtype=np.float32
    )
    # Soft teal bloom slightly upper-left, warm gold bloom slightly lower-right
    teal_d2 = ((nx + 0.14) ** 2 + (ny + 0.12) ** 2)
    gold_d2 = ((nx - 0.16) ** 2 + (ny - 0.10) ** 2)
    center_d2 = (nx * 1.15) ** 2 + (ny + 0.12) ** 2
    teal_glow = np.exp(-teal_d2 * 2.2)[:, :, None] * np.array([0.18, 0.39, 0.38], dtype=np.float32)
    gold_glow = np.exp(-gold_d2 * 2.6)[:, :, None] * np.array([0.95, 0.64, 0.22], dtype=np.float32)
    halo = np.exp(-center_d2 * 5.2)[:, :, None] * np.array([0.95, 0.55, 0.20], dtype=np.float32)
    return base, teal_glow, gold_glow, halo, xx


def draw_accent_rule(canvas, cx, cy, half_width, alpha):
    if half_width < 2 or alpha <= 1e-4:
        return
    x0 = max(0, int(round(cx - half_width)))
    x1 = min(W, int(round(cx + half_width)))
    y0 = max(0, int(round(cy - 1)))
    y1 = min(H, y0 + 3)
    span = np.linspace(0.0, 1.0, x1 - x0, dtype=np.float32)
    # Tapered gradient: gold (#f2b33d) -> terracotta (#e8642c) -> rust (#c63d26)
    edge = np.sin(span * math.pi)[:, None] * alpha
    c1 = np.array([0.949, 0.702, 0.239], dtype=np.float32)
    c2 = np.array([0.910, 0.392, 0.173], dtype=np.float32)
    grad = c1 * (1.0 - span[:, None]) + c2 * span[:, None]
    for y in range(y0, y1):
        row_a = edge * (1.0 if y == y0 + 1 else 0.55)
        canvas[y, x0:x1] = canvas[y, x0:x1] * (1.0 - row_a) + grad * row_a


def synth_cinematic_wav(path, dur, kind="intro"):
    sr = 48000
    n = int(round(dur * sr))
    t = np.linspace(0.0, dur, n, endpoint=False, dtype=np.float64)
    # Warm Dmaj9 chord frequencies (Hz): D2, A2, D3, F#3, A3, E4, A4
    if kind == "intro":
        notes = [(73.42, 0.24, 0.0), (146.83, 0.22, 0.10), (220.00, 0.18, 0.25),
                 (293.66, 0.16, 0.45), (369.99, 0.13, 0.65), (659.25, 0.08, 0.90)]
    else:
        notes = [(73.42, 0.24, 0.0), (146.83, 0.20, 0.15), (220.00, 0.18, 0.35),
                 (293.66, 0.15, 0.60), (369.99, 0.12, 0.90), (587.33, 0.09, 1.15)]
    left = np.zeros(n, dtype=np.float64)
    right = np.zeros(n, dtype=np.float64)
    for idx, (freq, amp, onset) in enumerate(notes):
        dt = np.maximum(0.0, t - onset)
        active = (t >= onset).astype(np.float64)
        # Smooth attack + warm exponential release
        att = 1.0 - np.exp(-dt * (2.2 if idx < 2 else 3.2))
        rel = np.exp(-dt * (0.42 if idx < 3 else 0.65))
        env = active * att * rel
        # Gentle stereo detune for lush cinematic width
        detune = 0.0022 * (1 if idx % 2 == 0 else -1)
        wave_l = np.sin(2.0 * math.pi * freq * (1.0 - detune) * dt) + 0.18 * np.sin(
            4.0 * math.pi * freq * dt
        )
        wave_r = np.sin(2.0 * math.pi * freq * (1.0 + detune) * dt) + 0.18 * np.sin(
            4.0 * math.pi * freq * dt
        )
        pan = 0.5 + 0.18 * (1 if idx % 2 == 0 else -1)
        left += amp * env * wave_l * (1.0 - pan * 0.4)
        right += amp * env * wave_r * (0.6 + pan * 0.4)

    # Gentle fade-in and fade-out envelope so transitions are completely click-free
    fade_in = np.minimum(1.0, t / 0.35)
    fade_out = np.minimum(1.0, np.maximum(0.0, (dur - t) / (1.1 if kind == "outro" else 0.9)))
    env_master = fade_in * (fade_out ** 1.4)
    stereo = np.stack([left * env_master, right * env_master], axis=1)
    peak = np.max(np.abs(stereo)) or 1.0
    # Tasteful background level (-18 dBFS peak) so narration stays front and center
    stereo = (stereo / peak) * 0.22
    pcm = np.clip(stereo * 32767.0, -32768, 32767).astype(np.int16)
    with wave.open(str(path), "wb") as wf:
        wf.setnchannels(2)
        wf.setsampwidth(2)
        wf.setframerate(sr)
        wf.writeframes(pcm.tobytes())


def render_intro(out_mp4, tmp):
    base, teal_glow, gold_glow, halo, _ = make_backdrop_fields()
    icon = render_icon_layer(ICONS / "wax-seal.png", 296, tmp / "intro-icon.png")
    wordmark = render_text_layer("Moonmail", 104, "#f6e7c8", tmp / "intro-title.png", kerning=2.5, weight_stroke=1.2)
    subtitle = render_text_layer(
        "Local-first mail  ·  Built on Moonframe", 34, "#cfc2ad", tmp / "intro-sub.png", kerning=0.8
    )
    wav = tmp / "intro.wav"
    synth_cinematic_wav(wav, INTRO_DUR, "intro")

    proc = subprocess.Popen(
        [
            "ffmpeg", "-y", "-hide_banner", "-loglevel", "error",
            "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-",
            "-i", str(wav),
            "-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p",
            "-c:a", "aac", "-b:a", "160k", "-ar", "48000",
            "-shortest", str(out_mp4),
        ],
        stdin=subprocess.PIPE,
    )
    n_frames = int(round(INTRO_DUR * FPS))
    for i in range(n_frames):
        t = i / FPS
        bloom = ease_out_cubic(ramp(t, 0.0, 1.8))
        drift = 0.08 * math.sin(t * 1.1)
        frame = base + teal_glow * (0.28 * bloom + 0.04 * drift) + gold_glow * (0.14 * bloom - 0.03 * drift)

        # Warm pulse behind the wax seal icon
        halo_a = 0.22 * ease_out_cubic(ramp(t, 0.2, 1.3)) * (0.88 + 0.12 * math.sin(t * 1.6))
        frame = frame + halo * halo_a

        # Wax seal icon scales smoothly 0.84 -> 1.00
        ic_p = ease_out_cubic(ramp(t, 0.22, 1.28))
        if ic_p > 0:
            sc = 0.84 + 0.16 * ic_p
            blit(frame, scale_rgba(icon, sc), W * 0.5, H * 0.40 + (1.0 - ic_p) * 14.0, alpha=ic_p)

        # Wordmark glides up cleanly
        wm_p = ease_out_cubic(ramp(t, 0.95, 1.95))
        if wm_p > 0:
            blit(frame, wordmark, W * 0.5, H * 0.625 + (1.0 - wm_p) * 24.0, alpha=wm_p)

        # Thin sunset-gold accent bar expands from center
        rule_p = ease_out_cubic(ramp(t, 1.35, 2.25))
        draw_accent_rule(frame, W * 0.5, H * 0.705, 165.0 * rule_p, rule_p * 0.92)

        # Subtitle
        sub_p = ease_out_cubic(ramp(t, 1.55, 2.45))
        if sub_p > 0:
            blit(frame, subtitle, W * 0.5, H * 0.765 + (1.0 - sub_p) * 16.0, alpha=sub_p)

        rgb = np.clip(frame * 255.0, 0, 255).astype(np.uint8)
        proc.stdin.write(rgb.tobytes())
    proc.stdin.close()
    if proc.wait() != 0:
        raise RuntimeError("ffmpeg failed rendering intro")


def render_outro(out_mp4, tmp):
    base, teal_glow, gold_glow, halo, _ = make_backdrop_fields()
    ic_center = render_icon_layer(ICONS / "wax-seal.png", 230, tmp / "out-wax.png")
    ic_left = render_icon_layer(ICONS / "moon-at.png", 172, tmp / "out-at.png")
    ic_right = render_icon_layer(ICONS / "orbit.png", 172, tmp / "out-orbit.png")
    wordmark = render_text_layer("Moonmail", 92, "#f6e7c8", tmp / "out-title.png", kerning=2.2, weight_stroke=1.0)
    tagline = render_text_layer("Your archive stays on your machine.", 36, "#dfd3be", tmp / "out-tag.png", kerning=0.6)
    p1 = render_pill_layer("JMAP & IMAP · Calendars", tmp / "pill1.png")
    p2 = render_pill_layer("GPUI & Rune", tmp / "pill2.png")
    p3 = render_pill_layer("MCP & ACP Agents", tmp / "pill3.png")
    footer = render_text_layer("Built on Moonframe  ·  moonframe.dev", 28, "#a99b86", tmp / "out-foot.png", kerning=1.2)

    wav = tmp / "outro.wav"
    synth_cinematic_wav(wav, OUTRO_DUR, "outro")

    proc = subprocess.Popen(
        [
            "ffmpeg", "-y", "-hide_banner", "-loglevel", "error",
            "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-",
            "-i", str(wav),
            "-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p",
            "-c:a", "aac", "-b:a", "160k", "-ar", "48000",
            "-shortest", str(out_mp4),
        ],
        stdin=subprocess.PIPE,
    )
    n_frames = int(round(OUTRO_DUR * FPS))
    for i in range(n_frames):
        t = i / FPS
        fade_out = 1.0 - ease_in_out(ramp(t, OUTRO_DUR - 0.85, OUTRO_DUR))
        bloom = ease_out_cubic(ramp(t, 0.0, 1.4))
        drift = 0.08 * math.sin(t * 1.0)
        frame = base + teal_glow * (0.28 * bloom + 0.04 * drift) + gold_glow * (0.15 * bloom - 0.03 * drift)
        frame = frame + halo * (0.20 * ease_out_cubic(ramp(t, 0.3, 1.3)))

        # Fan out side icons smoothly from behind the central wax seal
        fan_p = ease_out_cubic(ramp(t, 0.55, 1.65))
        side_a = ease_out_cubic(ramp(t, 0.60, 1.40)) * 0.92
        if side_a > 0:
            blit(frame, ic_left, W * 0.5 - 225.0 * fan_p, H * 0.335 + 10.0, alpha=side_a)
            blit(frame, ic_right, W * 0.5 + 225.0 * fan_p, H * 0.335 + 10.0, alpha=side_a)

        c_p = ease_out_cubic(ramp(t, 0.25, 1.25))
        if c_p > 0:
            blit(frame, scale_rgba(ic_center, 0.88 + 0.12 * c_p), W * 0.5, H * 0.33, alpha=c_p)

        wm_p = ease_out_cubic(ramp(t, 0.90, 1.85))
        if wm_p > 0:
            blit(frame, wordmark, W * 0.5, H * 0.535 + (1.0 - wm_p) * 20.0, alpha=wm_p)

        tag_p = ease_out_cubic(ramp(t, 1.30, 2.20))
        if tag_p > 0:
            blit(frame, tagline, W * 0.5, H * 0.625 + (1.0 - tag_p) * 16.0, alpha=tag_p)

        # Feature pills staggered subtly
        pills = [(p1, W * 0.5 - 385, 1.65), (p2, W * 0.5 + 35, 1.80), (p3, W * 0.5 + 390, 1.95)]
        for pl, px, start in pills:
            pp = ease_out_cubic(ramp(t, start, start + 0.75))
            if pp > 0:
                blit(frame, pl, px, H * 0.725 + (1.0 - pp) * 14.0, alpha=pp)

        rule_p = ease_out_cubic(ramp(t, 2.10, 2.90))
        draw_accent_rule(frame, W * 0.5, H * 0.805, 130.0 * rule_p, rule_p * 0.75)

        ft_p = ease_out_cubic(ramp(t, 2.25, 3.05))
        if ft_p > 0:
            blit(frame, footer, W * 0.5, H * 0.865 + (1.0 - ft_p) * 12.0, alpha=ft_p)

        frame = frame * fade_out + np.array([0.04, 0.03, 0.025], dtype=np.float32) * (1.0 - fade_out)
        rgb = np.clip(frame * 255.0, 0, 255).astype(np.uint8)
        proc.stdin.write(rgb.tobytes())
    proc.stdin.close()
    if proc.wait() != 0:
        raise RuntimeError("ffmpeg failed rendering outro")


def probe_duration(path):
    return float(
        subprocess.run(
            ["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", str(path)],
            check=True, capture_output=True, text=True,
        ).stdout.strip()
    )


def splice(intro_mp4, main_mp4, outro_mp4, out_mp4):
    d_intro = probe_duration(intro_mp4)
    d_main = probe_duration(main_mp4)
    off1 = d_intro - XFADE
    off2 = off1 + d_main - XFADE
    ms_main = int(round(off1 * 1000))
    ms_outro = int(round(off2 * 1000))
    fc = (
        f"[0:v]fps={FPS},format=yuv420p,settb=AVTB[v0];"
        f"[1:v]fps={FPS},format=yuv420p,settb=AVTB[v1];"
        f"[2:v]fps={FPS},format=yuv420p,settb=AVTB[v2];"
        f"[v0][v1]xfade=transition=fade:duration={XFADE:.3f}:offset={off1:.3f}[v01];"
        f"[v01][v2]xfade=transition=fade:duration={XFADE:.3f}:offset={off2:.3f}[vout];"
        f"[0:a]aresample=48000,aformat=channel_layouts=stereo[a0];"
        f"[1:a]aresample=48000,aformat=channel_layouts=stereo,adelay={ms_main}|{ms_main}[a1];"
        f"[2:a]aresample=48000,aformat=channel_layouts=stereo,adelay={ms_outro}|{ms_outro}[a2];"
        f"[a0][a1][a2]amix=inputs=3:duration=longest:normalize=0[aout]"
    )
    subprocess.run(
        [
            "ffmpeg", "-y", "-hide_banner", "-loglevel", "error",
            "-i", str(intro_mp4), "-i", str(main_mp4), "-i", str(outro_mp4),
            "-filter_complex", fc,
            "-map", "[vout]", "-map", "[aout]",
            "-c:v", "libx264", "-preset", "slow", "-crf", "20", "-pix_fmt", "yuv420p",
            "-r", str(FPS), "-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart",
            str(out_mp4),
        ],
        check=True,
    )


def shift_srt(src_srt, dst_srt, offset_sec):
    def fmt(ms):
        ms = max(0, int(round(ms)))
        return f"{ms // 3600000:02}:{ms // 60000 % 60:02}:{ms // 1000 % 60:02},{ms % 1000:03}"

    def repl(match):
        h, m, s, ms = map(int, match.groups())
        total = ((h * 3600 + m * 60 + s) * 1000 + ms) + offset_sec * 1000.0
        return fmt(total)

    text = Path(src_srt).read_text()
    shifted = re.sub(r"(\d{2}):(\d{2}):(\d{2}),(\d{3})", repl, text)
    Path(dst_srt).write_text(shifted)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--out", type=Path, default=Path("target/screencasts"))
    p.add_argument("--variant", default="default")
    p.add_argument("--provider", default="elevenlabs-eric")
    p.add_argument("--feature", default="moonmail-overview")
    p.add_argument("--lang", default="en")
    p.add_argument("--fresh", action="store_true", help="Refresh cached raw MP4/SRT backups from current outputs")
    a = p.parse_args()

    out_dir = a.out / a.variant / a.provider
    work_dir = a.out / "work" / a.feature / a.variant / "cinematic"
    work_dir.mkdir(parents=True, exist_ok=True)

    main_mp4 = out_dir / f"{a.feature}.{a.lang}.mp4"
    cap_mp4 = out_dir / f"{a.feature}.{a.lang}.captioned.mp4"
    srt_path = out_dir / f"{a.feature}.{a.lang}.srt"

    # Preserve un-packaged originals once so re-runs stay idempotent (or refresh with --fresh)
    raw_main = work_dir / f"raw-{main_mp4.name}"
    raw_cap = work_dir / f"raw-{cap_mp4.name}"
    raw_srt = work_dir / f"raw-{srt_path.name}"
    if a.fresh or not raw_main.exists():
        shutil.copy2(main_mp4, raw_main)
    if cap_mp4.exists() and (a.fresh or not raw_cap.exists()):
        shutil.copy2(cap_mp4, raw_cap)
    if srt_path.exists() and (a.fresh or not raw_srt.exists()):
        shutil.copy2(srt_path, raw_srt)

    intro_mp4 = work_dir / "intro.mp4"
    outro_mp4 = work_dir / "outro.mp4"
    with tempfile.TemporaryDirectory() as tmp:
        tmp_path = Path(tmp)
        print("Rendering cinematic intro (4.2 s @ 60 fps)...")
        render_intro(intro_mp4, tmp_path)
        print("Rendering cinematic outro (5.2 s @ 60 fps)...")
        render_outro(outro_mp4, tmp_path)

    print("Splicing main MP4...")
    splice(intro_mp4, raw_main, outro_mp4, main_mp4)
    if raw_cap.exists():
        print("Splicing captioned MP4...")
        splice(intro_mp4, raw_cap, outro_mp4, cap_mp4)
    if raw_srt.exists():
        shift_srt(raw_srt, srt_path, INTRO_DUR - XFADE)

    print("Done:", main_mp4)
    if cap_mp4.exists():
        print("Done:", cap_mp4)


if __name__ == "__main__":
    main()
