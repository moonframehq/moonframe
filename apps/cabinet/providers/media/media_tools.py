"""The few outside programs the previews may run: `ffprobe`, `ffmpeg` and
`sips`, found on the usual paths, each with a fixed argument list and the
selected file as the one absolute-path argument (never a shell, never a
command from a file). Every call has a time limit and bounded output."""

import hashlib
import json
import os
import shutil
import subprocess

TIMEOUT = 15
SEARCH = ("/opt/homebrew/bin", "/usr/local/bin", "/usr/bin")
FRAME_WIDTH = 640
PEAK_SECONDS = 600
KEEP_FILES = 64


def find(name):
    for folder in SEARCH:
        candidate = os.path.join(folder, name)
        if os.path.isfile(candidate) and os.access(candidate, os.X_OK):
            return candidate
    return shutil.which(name)


def run(argv, limit=1 << 20):
    """Output bytes, or None when it fails or runs past its time."""
    try:
        done = subprocess.run(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                              timeout=TIMEOUT, check=False)
    except (OSError, subprocess.SubprocessError):
        return None
    return done.stdout[:limit] if done.returncode == 0 else None


def cache_dir():
    profile = "".join(c for c in os.environ.get("MOONFRAME_PROFILE", "cabinet") if c.isalnum() or c in "-_")
    base = os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache")
    path = os.path.join(base, "moonframe", "images", "cabinet-media-" + profile)
    os.makedirs(path, mode=0o700, exist_ok=True)
    return path


def prune(folder, keep=KEEP_FILES):
    try:
        files = sorted((os.path.join(folder, n) for n in os.listdir(folder)), key=os.path.getmtime)
        for old in files[:-keep]:
            os.unlink(old)
    except OSError:
        pass


def cache_name(path, tag):
    st = os.stat(path)
    key = f"{path}\0{st.st_mtime_ns}\0{st.st_size}\0{tag}".encode()
    return hashlib.sha256(key).hexdigest()[:24]


def probe(path):
    """Duration, codec and size of a movie or sound by `ffprobe`, or {}."""
    tool = find("ffprobe")
    if not tool:
        return {}
    out = run([tool, "-v", "error", "-print_format", "json", "-show_format", "-show_streams", path])
    if not out:
        return {}
    try:
        data = json.loads(out)
    except ValueError:
        return {}
    info = {}
    fmt = data.get("format") or {}
    try:
        info["duration"] = float(fmt.get("duration"))
    except (TypeError, ValueError):
        pass
    for stream in data.get("streams") or []:
        kind = stream.get("codec_type")
        if kind == "video" and "video" not in info and stream.get("disposition", {}).get("attached_pic") != 1:
            info["video"] = stream.get("codec_name")
            info["width"], info["height"] = stream.get("width"), stream.get("height")
        elif kind == "audio" and "audio" not in info:
            info["audio"] = stream.get("codec_name")
            info["rate"] = stream.get("sample_rate")
            info["channels"] = stream.get("channels")
    return info


def frame(path, seconds):
    """A JPEG of the frame at `seconds`, from the cache or by one `ffmpeg`
    call; its path, or None."""
    tool = find("ffmpeg")
    if not tool:
        return None
    folder = cache_dir()
    out = os.path.join(folder, cache_name(path, f"f{seconds:.2f}") + ".jpg")
    if os.path.isfile(out):
        os.utime(out)
        return out
    data = run([tool, "-nostdin", "-v", "error", "-ss", f"{max(seconds, 0):.3f}", "-i", path, "-frames:v", "1",
                "-vf", f"scale={FRAME_WIDTH}:-2", "-f", "image2pipe", "-c:v", "mjpeg", "-"], limit=8 << 20)
    if not data:
        return None
    tmp = out + ".part"
    with open(tmp, "wb") as f:
        f.write(data)
    os.replace(tmp, out)
    prune(folder)
    return out


def audio_pcm(path):
    """Mono 8 kHz signed 16-bit samples of the first ten minutes, or None."""
    tool = find("ffmpeg")
    if not tool:
        return None
    return run([tool, "-nostdin", "-v", "error", "-t", str(PEAK_SECONDS), "-i", path, "-vn", "-ac", "1", "-ar",
                "8000", "-f", "s16le", "-"], limit=PEAK_SECONDS * 16000)


def pdf_page_image(path):
    """The first page of a PDF as a PNG by `sips` (macOS), or None."""
    tool = find("sips")
    if not tool:
        return None
    folder = cache_dir()
    out = os.path.join(folder, cache_name(path, "p1") + ".png")
    if os.path.isfile(out):
        os.utime(out)
        return out
    if run([tool, "-s", "format", "png", "-Z", "720", path, "--out", out]) is None or not os.path.isfile(out):
        return None
    prune(folder)
    return out


def image_size(path):
    """Pixel size by `sips`, for formats the header reader skips (HEIC...)."""
    tool = find("sips")
    out = tool and run([tool, "-g", "pixelWidth", "-g", "pixelHeight", path])
    if not out:
        return None
    vals = {}
    for line in out.decode("utf-8", "replace").splitlines():
        if ":" in line:
            k, v = line.strip().split(":", 1)
            vals[k] = v.strip()
    try:
        return int(vals["pixelWidth"]), int(vals["pixelHeight"])
    except (KeyError, ValueError):
        return None
