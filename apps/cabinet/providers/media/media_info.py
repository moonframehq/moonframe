"""Header-only readers for Cabinet's media previews. Standard library only,
each bounded in bytes read and entries listed; nothing is extracted, decoded
whole or executed."""

import os
import struct
import tarfile
import zipfile

MAX_TEXT = 64 * 1024
MAX_ENTRIES = 200
MAX_SCAN = 8 * 1024 * 1024

IMAGE_EXT = {"png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "heif", "tif", "tiff", "avif"}
VIDEO_EXT = {"mp4", "m4v", "mov", "mkv", "webm", "avi", "mpg", "mpeg"}
AUDIO_EXT = {"mp3", "wav", "m4a", "aac", "flac", "ogg", "opus", "aiff", "aif"}
ARCHIVE_EXT = {"zip", "jar", "tar", "tgz", "gz", "tbz", "bz2", "txz", "xz"}
FONT_EXT = {"ttf", "otf", "ttc", "woff", "woff2"}
MARKDOWN_EXT = {"md", "markdown", "mdx"}
CODE_EXT = {
    "rs", "py", "js", "ts", "tsx", "jsx", "luau", "lua", "go", "c", "h", "cpp", "hpp", "swift", "java", "kt",
    "rb", "sh", "zsh", "json", "toml", "yaml", "yml", "css", "html", "xml", "sql", "txt", "log", "csv", "ini",
}


def ext_of(path):
    return os.path.splitext(path)[1].lstrip(".").lower()


def kind_of(path):
    ext = ext_of(path)
    if ext == "pdf":
        return "pdf"
    for name, group in (("image", IMAGE_EXT), ("video", VIDEO_EXT), ("audio", AUDIO_EXT), ("archive", ARCHIVE_EXT),
                        ("font", FONT_EXT), ("markdown", MARKDOWN_EXT), ("code", CODE_EXT)):
        if ext in group:
            return name
    return "other"


def size_label(n):
    value = float(n)
    for unit in ("bytes", "KB", "MB", "GB", "TB"):
        if value < 1000 or unit == "TB":
            return f"{int(value)} bytes" if unit == "bytes" else f"{value:.1f} {unit}"
        value /= 1000


def duration_label(seconds):
    total = int(round(seconds))
    h, rest = divmod(total, 3600)
    m, s = divmod(rest, 60)
    return f"{h}:{m:02d}:{s:02d}" if h else f"{m}:{s:02d}"


def image_size(path):
    """(width, height) from the header of PNG, GIF, BMP, WebP or JPEG, else None."""
    with open(path, "rb") as f:
        head = f.read(32)
        if head[:8] == b"\x89PNG\r\n\x1a\n" and len(head) >= 24:
            return struct.unpack(">II", head[16:24])
        if head[:6] in (b"GIF87a", b"GIF89a"):
            return struct.unpack("<HH", head[6:10])
        if head[:2] == b"BM" and len(head) >= 26:
            w, h = struct.unpack("<ii", head[18:26])
            return w, abs(h)
        if head[:4] == b"RIFF" and head[8:12] == b"WEBP":
            kind = head[12:16]
            if kind == b"VP8X":
                return 1 + int.from_bytes(head[24:27], "little"), 1 + int.from_bytes(head[27:30], "little")
            if kind == b"VP8L":
                bits = int.from_bytes(head[21:25], "little")
                return (bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1
            if kind == b"VP8 ":
                return struct.unpack("<HH", head[26:30])[0] & 0x3FFF, struct.unpack("<HH", head[26:30])[1] & 0x3FFF
            return None
        if head[:2] == b"\xff\xd8":
            f.seek(2)
            for _ in range(256):
                marker = f.read(2)
                if len(marker) < 2 or marker[0] != 0xFF:
                    return None
                code = marker[1]
                if code in (0xD8, 0x01) or 0xD0 <= code <= 0xD7:
                    continue
                raw = f.read(2)
                if len(raw) < 2:
                    return None
                length = struct.unpack(">H", raw)[0]
                if code in (0xC0, 0xC1, 0xC2, 0xC3, 0xC5, 0xC6, 0xC7, 0xC9, 0xCA, 0xCB, 0xCD, 0xCE, 0xCF):
                    data = f.read(5)
                    if len(data) < 5:
                        return None
                    h, w = struct.unpack(">HH", data[1:5])
                    return w, h
                f.seek(length - 2, 1)
    return None


def pdf_pages(path):
    """The page count from the largest /Count of a /Pages node found in the
    first 8 MB and the last 8 MB, or None (compressed object streams)."""
    size = os.path.getsize(path)
    chunks = []
    with open(path, "rb") as f:
        chunks.append(f.read(MAX_SCAN))
        if size > MAX_SCAN:
            f.seek(max(size - MAX_SCAN, MAX_SCAN))
            chunks.append(f.read(MAX_SCAN))
    best = None
    import re

    for data in chunks:
        for m in re.finditer(rb"/Type\s*/Pages\b[^>]*?/Count\s+(\d+)|/Count\s+(\d+)[^>]*?/Type\s*/Pages\b", data):
            n = int(m.group(1) or m.group(2))
            if best is None or n > best:
                best = n
    return best


def pdf_version(path):
    with open(path, "rb") as f:
        head = f.read(16)
    return head[5:8].decode("ascii", "replace") if head.startswith(b"%PDF-") else None


def wav_peaks(path, buckets=96):
    """(peaks 0..1, seconds) of a PCM 8/16-bit WAV, read in a streaming way."""
    import wave

    with wave.open(path, "rb") as w:
        n, width, ch, rate = w.getnframes(), w.getsampwidth(), w.getnchannels(), w.getframerate()
        if width not in (1, 2) or n == 0 or rate == 0:
            return None
        peaks = []
        for i in range(buckets):
            start, end = n * i // buckets, n * (i + 1) // buckets
            count = max(end - start, 0)
            if count == 0:
                peaks.append(0.0)
                continue
            w.setpos(start)
            take = min(count, 2048)  # a bounded sample from the start of each bucket
            data = w.readframes(take)
            if width == 1:
                top = max((abs(b - 128) for b in data), default=0) / 128
            else:
                vals = struct.unpack("<%dh" % (len(data) // 2), data[: len(data) // 2 * 2])
                top = max((abs(v) for v in vals), default=0) / 32768
            peaks.append(round(min(top, 1.0), 3))
        return peaks, n / rate


def pcm_peaks(data, buckets=96):
    """Peaks of mono signed 16-bit little endian samples."""
    n = len(data) // 2
    if n == 0:
        return [0.0] * buckets
    vals = struct.unpack("<%dh" % n, data[: n * 2])
    out = []
    for i in range(buckets):
        part = vals[n * i // buckets: n * (i + 1) // buckets]
        out.append(round(min(max((abs(v) for v in part), default=0) / 32768, 1.0), 3))
    return out


def archive_entries(path):
    """(entries, total) with name, size and dir, listed without extracting."""
    ext = ext_of(path)
    entries, total = [], 0
    if ext in ("zip", "jar") and zipfile.is_zipfile(path):
        with zipfile.ZipFile(path) as z:
            for info in z.infolist():
                total += 1
                if len(entries) < MAX_ENTRIES:
                    entries.append({"name": info.filename, "size": info.file_size, "dir": info.is_dir()})
        return entries, total
    if tarfile.is_tarfile(path):
        with tarfile.open(path) as t:
            for member in t:
                total += 1
                if len(entries) < MAX_ENTRIES:
                    entries.append({"name": member.name, "size": member.size, "dir": member.isdir()})
                if total >= 100000:
                    break
        return entries, total
    return None


def font_info(path):
    """Family, style, full name and glyph count from an sfnt's tables."""
    with open(path, "rb") as f:
        head = f.read(12)
        if head[:4] == b"ttcf":
            f.seek(12)
            offset = struct.unpack(">I", f.read(4))[0]
            f.seek(offset)
            head = f.read(12)
        if head[:4] not in (b"\x00\x01\x00\x00", b"OTTO", b"true"):
            return None
        count = struct.unpack(">H", head[4:6])[0]
        tables = {}
        for _ in range(min(count, 64)):
            tag, _sum, off, length = struct.unpack(">4sIII", f.read(16))
            tables[tag] = (off, length)
        out = {"format": "OpenType (CFF)" if head[:4] == b"OTTO" else "TrueType"}
        if b"maxp" in tables:
            f.seek(tables[b"maxp"][0] + 4)
            out["glyphs"] = struct.unpack(">H", f.read(2))[0]
        if b"name" in tables and tables[b"name"][1] <= 262144:
            off, length = tables[b"name"]
            f.seek(off)
            data = f.read(length)
            _fmt, n, string_off = struct.unpack(">HHH", data[:6])
            names = {}
            for i in range(min(n, 400)):
                rec = data[6 + 12 * i: 18 + 12 * i]
                if len(rec) < 12:
                    break
                plat, _enc, _lang, name_id, ln, o = struct.unpack(">HHHHHH", rec)
                raw = data[string_off + o: string_off + o + ln]
                text = raw.decode("utf-16-be", "replace") if plat in (0, 3) else raw.decode("mac_roman", "replace")
                if text and (name_id not in names or plat == 3):
                    names[name_id] = text
            out.update(family=names.get(1), style=names.get(2), full=names.get(4))
        return out


def read_text(path, limit=MAX_TEXT):
    """(text, truncated, lines) of a UTF-8-ish file, or None when binary."""
    with open(path, "rb") as f:
        data = f.read(limit + 1)
    if b"\x00" in data[:8192]:
        return None
    truncated = len(data) > limit
    text = data[:limit].decode("utf-8", "replace")
    return text, truncated, text.count("\n") + (0 if text.endswith("\n") or not text else 1)
