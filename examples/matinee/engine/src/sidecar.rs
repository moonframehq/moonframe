//! Local subtitle files, decoded once so seeks can show cues that began
//! before the new playback position.
use {
    crate::subtitles::{Subtitles, Transfer},
    ffmpeg_next as ffmpeg,
    std::{
        fs,
        path::{Path, PathBuf},
    },
};

fn supported(path: &Path) -> bool {
    path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "srt" | "ass" | "ssa" | "vtt"
        )
    })
}

fn matches_video(stem: &str, path: &Path) -> bool {
    supported(path)
        && path.file_stem().and_then(|s| s.to_str()).is_some_and(|s| {
            s == stem
                || s.strip_prefix(stem)
                    .is_some_and(|suffix| suffix.starts_with('.'))
        })
}

pub fn discover(file: &str) -> Vec<PathBuf> {
    if file.contains("://") {
        return Vec::new();
    }
    let path = Path::new(file);
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| matches_video(stem, p) && p.is_file())
        .take(32)
        .collect();
    files.sort();
    files
}

pub fn load(path: &Path, transfer: Transfer) -> Result<Subtitles, String> {
    if !supported(path)
        || !fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= 16 * 1024 * 1024)
    {
        return Err("Choose an SRT, ASS, SSA or VTT file up to 16 MB".into());
    }
    let mut opts = ffmpeg::Dictionary::new();
    opts.set("format_whitelist", "srt,ass,webvtt");
    opts.set("protocol_whitelist", "file");
    let mut input =
        ffmpeg::format::input_with_dictionary(path, opts).map_err(|e| format!("Subtitles: {e}"))?;
    let index = input
        .streams()
        .best(ffmpeg::media::Type::Subtitle)
        .ok_or("No subtitle stream")?
        .index();
    let mut subs = Subtitles::open(&input, index, (0, 0), transfer)?;
    let mut packet = ffmpeg::Packet::empty();
    let mut cues = 0;
    loop {
        match packet.read(&mut input) {
            Ok(()) if packet.stream() == index => {
                subs.feed(&packet, 0.);
                cues += 1;
            },
            Ok(()) => {},
            Err(ffmpeg::Error::Eof) => break,
            Err(error) => return Err(format!("Subtitles: {error}")),
        }
        packet = ffmpeg::Packet::empty();
    }
    if cues == 0 {
        return Err("No subtitle cues".into());
    }
    Ok(subs)
}

#[cfg(test)]
mod tests {
    use crate::sidecar::matches_video;
    #[test]
    fn matches_only_the_current_film() {
        for file in ["Film.srt", "Film.en.forced.ASS", "Film.vtt"] {
            assert!(matches_video("Film", file.as_ref()));
        }
        for file in ["Film 2.srt", "Film.mkv", "Another.srt"] {
            assert!(!matches_video("Film", file.as_ref()));
        }
    }
}
