//! Optional, read-only metadata and stills. Run on the edit worker only on
//! import or explicit Preview. No shared player, image cache or temp file.

use {
    super::{PICK, Project, approved, reply},
    moonframe_core::Data,
    moonframe_edit::{Media, Op, TrackKind},
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        io::Read,
        path::Path,
        process::{Command, Stdio},
        time::{Duration, Instant},
    },
};

const WAIT: Duration = Duration::from_secs(4);
const AUDIO: &[&str] = &["aac", "aif", "aiff", "flac", "m4a", "mp3", "ogg", "wav"];
const VIDEO: &[&str] = &["avi", "m4v", "mkv", "mov", "mp4", "mxf", "webm"];

impl Project {
    pub(super) fn import(&mut self, paths: &[Value]) -> Result<(), String> {
        if paths.is_empty() || paths.len() > 64 {
            return Err("Choose between 1 and 64 media files.".into());
        }
        let mut picked = BTreeMap::new();
        for path in paths {
            let path = path.as_str().ok_or(PICK)?;
            picked.insert(path.to_owned(), approved(Path::new(path))?);
        }
        let mut ops = Vec::new();
        let deadline = Instant::now() + WAIT;
        for (path, real) in &picked {
            let extension = real
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let video = VIDEO.contains(&extension.as_str());
            if !video && !AUDIO.contains(&extension.as_str()) {
                return Err("Choose a supported audio or video file.".into());
            }
            // Picking a source again after reopening enables its preview
            // without duplicating the entry or replacing authored metadata.
            if self
                .edit
                .editor
                .document
                .media
                .values()
                .any(|media| media.path == *path)
            {
                continue;
            }
            let mut media = Media {
                path: path.clone(),
                name: real.file_name().map(|s| s.to_string_lossy().into_owned()),
                video,
                audio: true,
                ..Media::default()
            };
            if let Some(info) = probe(real, deadline) {
                describe(&mut media, &info);
            }
            ops.push(Op::AddMedia {
                id: String::new(),
                media: Box::new(media),
            });
        }
        if !ops.is_empty() {
            self.apply(&ops, Some("Import media"))?;
        }
        self.picked.extend(picked);
        Ok(())
    }

    pub(super) fn preview(&self) -> Result<Data, String> {
        let doc = &self.edit.editor.document;
        let at = self.edit.playhead;
        let clip = doc
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Video && !track.hidden)
            .find_map(|track| doc.clip_at(&track.id, at))
            .ok_or("Move the playhead onto a video clip.")?;
        let source = clip
            .media
            .as_ref()
            .and_then(|id| doc.media.get(id))
            .ok_or("This shot has no source.")?;
        let real = self
            .picked
            .get(&source.path)
            .ok_or("Import this source again to enable its preview.")?;
        let time = (clip.source_in() + at - clip.start).max(0.);
        let mut command =
            reader("ffmpeg", real).ok_or("Still preview needs FFmpeg and a readable source.")?;
        command.args([
            "-nostdin",
            "-threads",
            "1",
            "-ss",
            &format!("{time:.6}"),
            "-i",
            "/dev/stdin",
            "-map",
            "0:v:0",
            "-frames:v",
            "1",
            "-vf",
            "scale=640:360:force_original_aspect_ratio=decrease",
            "-c:v",
            "mjpeg",
            "-threads",
            "1",
            "-f",
            "image2pipe",
            "pipe:1",
        ]);
        let jpeg = output(command, Instant::now() + WAIT, 384 * 1024)
            .filter(|bytes| bytes.starts_with(&[0xff, 0xd8]))
            .ok_or("Could not read this frame. Check the source format and duration.")?;
        reply(json!({"jpeg":base64(&jpeg), "at":at, "revision":self.edit.editor.revision}))
    }
}

// Use the selected file as stdin (seekable on macOS and Linux). The
// decoder gets neither a project-supplied URL nor a filename pattern.
// As in moonframe-speech, exclude network protocols and playlist demuxers.
fn reader(tool: &str, source: &Path) -> Option<Command> {
    let binary = [
        "/usr/bin",
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/opt/homebrew/opt/ffmpeg@7/bin",
        "/usr/local/opt/ffmpeg@7/bin",
    ]
    .iter()
    .map(|dir| Path::new(dir).join(tool))
    .find(|path| path.is_file())?;
    if approved(source).ok()? != source {
        return None;
    }
    let file = std::fs::File::open(source).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || approved(source).ok()? != source {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let current = source.symlink_metadata().ok()?;
        if (meta.dev(), meta.ino()) != (current.dev(), current.ino()) {
            return None;
        }
    }
    let mut command = Command::new(binary);
    command
        .stdin(file)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env_remove("FFREPORT")
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            "mov,matroska,avi,mpegts,mpeg,mxf,wav,w64,aiff,caf,mp3,flac,ogg,aac",
        ]);
    Some(command)
}

// Bound both bytes and time, including a decoder that stops responding.
fn output(mut command: Command, deadline: Instant, limit: usize) -> Option<Vec<u8>> {
    if Instant::now() >= deadline {
        return None;
    }
    let mut child = command.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let read = std::thread::spawn(move || {
        let mut bytes = vec![];
        stdout.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() <= limit).then_some(bytes)
    });
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return read.join().ok()?,
            Ok(Some(_)) => return None,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            },
        }
    }
}

fn probe(source: &Path, deadline: Instant) -> Option<Value> {
    let mut command = reader("ffprobe", source)?;
    command.args(["-show_entries", "format=duration:stream=codec_type,width,height,avg_frame_rate:stream_disposition=attached_pic",
        "-of", "json", "-i", "/dev/stdin"]);
    serde_json::from_slice(&output(command, deadline, 64 * 1024)?).ok()
}

fn describe(media: &mut Media, info: &Value) {
    let Some(streams) = info["streams"].as_array() else {
        return;
    };
    let video = streams
        .iter()
        .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1);
    media.video = video.is_some();
    media.audio = streams.iter().any(|s| s["codec_type"] == "audio");
    media.duration = info["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|n| n.is_finite() && *n > 0.);
    let Some(video) = video else {
        return;
    };
    let dim = |key: &str| video[key].as_u64().and_then(|n| u32::try_from(n).ok());
    media.width = dim("width");
    media.height = dim("height");
    media.fps = video["avg_frame_rate"].as_str().and_then(|s| {
        let (n, d) = s.split_once('/')?;
        let fps = n.parse::<f64>().ok()? / d.parse::<f64>().ok()?;
        (fps.is_finite() && fps > 0.).then_some(fps)
    });
}

// A sealed ui.document can display an inline JPEG. Keep even the still
// out of folders that other windows are allowed to draw from.
fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut word = [0u8; 4];
        word[1..=chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes(word);
        for i in 0..4 {
            let digit = (bits >> (18 - 6 * i)) & 63;
            out.push(if i <= chunk.len() {
                DIGITS[digit as usize] as char
            } else {
                '='
            });
        }
    }
    out
}
