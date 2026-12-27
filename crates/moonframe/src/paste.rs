//! A paste of files or a picture: what a drop hands over, from the
//! clipboard. ⌘V (Ctrl-V elsewhere) in a field with `paste`, or anywhere
//! while no field or terminal has focus for a mod with `paste`, sends that
//! message with `files` (paths) added; a picture is saved to the image
//! cache first and also comes as `image = { path, width, height }`. Text
//! pastes as it always does. What is pasted, the mod may show (`ui.image`)
//! and share, as a dropped file.
//!
//! In a field with `paste_long` too, a long text (a log) is saved as a
//! `.txt` file and sent the same way, so it doesn't fill the field.

use {
    crate::{app::MoonframeApp, paths},
    gpui_kit::*,
    moonframe_core::{Action, Data, with_fields},
    std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
        sync::atomic::{AtomicUsize, Ordering},
    },
};

/// Where pasted pictures go, in the image cache.
const FOLDER: &str = "pasted";
/// The largest picture a paste saves.
const MAX_BYTES: usize = 64 * 1024 * 1024;
/// A pasted text is long with at least this many characters or lines
/// (Sheprd's rule).
const LONG_CHARS: usize = 800;
const LONG_LINES: usize = 11;

/// What the clipboard holds besides text.
#[derive(Debug, PartialEq)]
pub(crate) enum Pasted {
    Files(Vec<PathBuf>),
    /// A picture, as its format's extension and its bytes.
    Image(&'static str, Vec<u8>),
}

/// What `item` holds that a paste of text would not take: copied files
/// (Finder puts their names beside them as text), else a picture with no
/// text beside it (a browser's copied picture often carries its address,
/// which pastes as the text).
pub(crate) fn pasted(item: &ClipboardItem) -> Option<Pasted> {
    let entries = item.entries();
    if let Some(paths) = entries.iter().find_map(|entry| match entry {
        ClipboardEntry::ExternalPaths(paths) if !paths.paths().is_empty() => {
            Some(paths.paths().to_vec())
        },
        _ => None,
    }) {
        return Some(Pasted::Files(paths));
    }
    if entries
        .iter()
        .any(|entry| matches!(entry, ClipboardEntry::String(_)))
    {
        return None;
    }
    entries.iter().find_map(|entry| match entry {
        ClipboardEntry::Image(image) if image.bytes.len() <= MAX_BYTES => {
            Some(Pasted::Image(extension(image.format), image.bytes.clone()))
        },
        _ => None,
    })
}

/// The text of `item`, when it is long enough to be a file of its own.
fn long_text(item: &ClipboardItem) -> Option<String> {
    let text = item.text()?;
    let long =
        text.lines().nth(LONG_LINES - 1).is_some() || text.chars().nth(LONG_CHARS - 1).is_some();
    (long && text.len() <= MAX_BYTES).then_some(text)
}

/// Where a pasted `text` is saved, named by what it holds.
fn text_file(text: &str, folder: &Path) -> PathBuf {
    folder.join(format!("pasted-{:016x}.txt", fnv(text.as_bytes())))
}

/// Writes `bytes` to `path`, whole or not at all: written aside, then put in
/// place. Only this user reads it, as a pasted log may hold secrets.
fn save(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::{io::Write as _, sync::atomic::AtomicU64};
    static NEXT_PARTIAL: AtomicU64 = AtomicU64::new(0);
    if path.exists() {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let seq = NEXT_PARTIAL.fetch_add(1, Ordering::Relaxed);
    let partial = path.with_extension(format!("{}-{seq}.partial", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options
        .open(&partial)
        .and_then(|mut file| file.write_all(bytes))
        .and_then(|()| std::fs::rename(&partial, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

/// The `files` field of a paste's message.
fn files_field(files: &[PathBuf]) -> Data {
    Data::List(
        files
            .iter()
            .map(|path| Data::String(path.to_string_lossy().into_owned()))
            .collect(),
    )
}

/// What ⌘V (Ctrl-V elsewhere) types into a terminal.
#[cfg(feature = "terminal")]
#[derive(Debug, PartialEq)]
pub(crate) enum TerminalPaste {
    // keep-sorted start
    /// Ctrl-V (0x16): a picture with no text beside it. Agents in the
    /// terminal (Claude Code, Codex) read the picture from the clipboard
    /// themselves on Ctrl-V; the terminal cannot type a picture.
    ControlV,
    /// Text, bracketed if the program asked for it.
    Text(String),
    // keep-sorted end
}

/// What a paste of `item` into a terminal types: copied files as their
/// paths, quoted for a shell and spaced (Finder's text beside them is only
/// their names), a picture with no text beside it as Ctrl-V, else the text.
/// `None` for nothing.
#[cfg(feature = "terminal")]
pub(crate) fn terminal_paste(item: &ClipboardItem) -> Option<TerminalPaste> {
    let entries = item.entries();
    if let Some(paths) = entries.iter().find_map(|entry| match entry {
        ClipboardEntry::ExternalPaths(paths) if !paths.paths().is_empty() => Some(paths.paths()),
        _ => None,
    }) {
        let mut joined = String::new();
        for (index, path) in paths.iter().enumerate() {
            if index > 0 {
                joined.push(' ');
            }
            push_shell_quoted(&mut joined, &path.to_string_lossy());
        }
        return Some(TerminalPaste::Text(joined));
    }
    if entries
        .iter()
        .any(|entry| matches!(entry, ClipboardEntry::String(_)))
    {
        return item.text().map(TerminalPaste::Text);
    }
    entries
        .iter()
        .any(|entry| matches!(entry, ClipboardEntry::Image(_)))
        .then_some(TerminalPaste::ControlV)
}

/// Appends `text` as one shell word: as it is when it has nothing a shell
/// reads, else in single quotes. Closes the quotes around both `'` (`'\''`)
/// and `\` (`'\\'`), so POSIX shells and fish read the result alike (fish
/// treats `\\` and `\'` as escapes inside single quotes).
#[cfg(feature = "terminal")]
fn push_shell_quoted(out: &mut String, text: &str) {
    let plain = !text.is_empty()
        && text.chars().all(|c| {
            c.is_alphanumeric()
                || matches!(c, '/' | '.' | '_' | '-' | '+' | ',' | ':' | '@' | '%' | '=')
        });
    if plain {
        out.push_str(text);
        return;
    }
    out.reserve(text.len() + 2);
    out.push('\'');
    for c in text.chars() {
        match c {
            '\'' => out.push_str(r"'\''"),
            '\\' => out.push_str(r"'\\'"),
            c => out.push(c),
        }
    }
    out.push('\'');
}

fn extension(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Svg => "svg",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        ImageFormat::Ico => "ico",
        _ => "png",
    }
}

/// The fields a paste adds to a message, the picture saved in `folder`
/// first, and the files they name. `None` when the picture can't be saved.
pub(crate) fn payload(
    pasted: Pasted,
    folder: &Path,
) -> Option<(BTreeMap<String, Data>, Vec<PathBuf>)> {
    let mut fields = BTreeMap::new();
    let files = match pasted {
        Pasted::Files(files) => files,
        Pasted::Image(extension, bytes) => {
            let path = folder.join(format!("{:016x}.{extension}", fnv(&bytes)));
            save(&path, &bytes).ok()?;
            let mut image = BTreeMap::from([(
                "path".to_owned(),
                Data::String(path.to_string_lossy().into_owned()),
            )]);
            if let Ok(size) = imagesize::blob_size(&bytes) {
                image.insert("width".to_owned(), Data::Integer(size.width as i64));
                image.insert("height".to_owned(), Data::Integer(size.height as i64));
            }
            fields.insert("image".to_owned(), Data::Map(image));
            vec![path]
        },
    };
    fields.insert("files".to_owned(), files_field(&files));
    Some((fields, files))
}

/// A stable name for pasted bytes, so pasting them twice keeps one file.
fn fnv(bytes: &[u8]) -> u64 {
    // FNV-1a: no dependency, and stable across runs, unlike std's hasher.
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// How many pasted texts are still being saved, in every window.
static SAVING: AtomicUsize = AtomicUsize::new(0);

/// Holds [`SAVING`] up until the text is in the mod's hands, or given up.
struct Saving;

impl Saving {
    fn new() -> Self {
        SAVING.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for Saving {
    fn drop(&mut self) {
        SAVING.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Whether `keystroke` is an Enter that would send what is written without
/// the text just pasted with it.
fn too_soon(keystroke: &Keystroke, saving: usize) -> bool {
    saving > 0 && keystroke.key == "enter" && !keystroke.modifiers.shift
}

/// ⌘V on macOS, Ctrl-V elsewhere, with nothing else held.
fn is_paste(keystroke: &Keystroke) -> bool {
    let held = keystroke.modifiers;
    let secondary = if cfg!(target_os = "macos") {
        held.platform && !held.control
    } else {
        held.control && !held.platform
    };
    keystroke.key == "v" && secondary && !held.alt && !held.shift && !held.function
}

impl MoonframeApp {
    /// Hands a paste of files or a picture to the field with focus that
    /// takes `paste`, or, while no field or terminal has focus, to every
    /// mod with `paste`. Whether one took it; text goes on to paste.
    pub(crate) fn paste_keystroke(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if too_soon(keystroke, SAVING.load(Ordering::Relaxed))
            && self.inputs.any_focused(window, cx)
        {
            return true;
        }
        if !is_paste(keystroke) {
            return false;
        }
        let mut takes_text = false;
        let hearers: Vec<(String, Option<String>, Data)> = match self.inputs.focused(window, cx) {
            Some((wiring, _)) => match (&wiring.paste, wiring.disabled) {
                (Some((msg, long)), false) => {
                    takes_text = *long;
                    vec![(wiring.owner.clone(), wiring.to.clone(), msg.clone())]
                },
                _ => return false,
            },
            None => {
                #[cfg(feature = "terminal")]
                if self.terminals.any_focused(window) {
                    return false;
                }
                self.workspace
                    .mod_pastes()
                    .map(|(owner, msg)| (owner.to_owned(), None, msg.clone()))
                    .collect()
            },
        };
        if hearers.is_empty() {
            return false;
        }
        let Some(item) = cx.read_from_clipboard() else {
            return false;
        };
        let Some(pasted) = pasted(&item) else {
            let Some(text) = takes_text.then(|| long_text(&item)).flatten() else {
                return false;
            };
            self.attach_text(hearers, text, window, cx);
            return true;
        };
        // Saved before the key returns, so pastes reach the mod in the
        // order they were made and while the caret is where the user
        // pasted: a mod inserts what it heard there.
        let Some((fields, files)) = payload(pasted, &paths::images().join(FOLDER)) else {
            return true;
        };
        self.hand_over(hearers, &fields, &files, window, cx);
        true
    }

    /// Saves `text` off the main thread, then hands the file over. Enter
    /// waits meanwhile, and a text that can't be saved goes in the field as
    /// any paste does.
    fn attach_text(
        &mut self,
        hearers: Vec<(String, Option<String>, Data)>,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = text_file(&text, &paths::images().join(FOLDER));
        let saving = Saving::new();
        let put_back = self.inputs.put_back(window, cx);
        let into = path.clone();
        let save = cx
            .background_executor()
            .spawn(async move { save(&into, text.as_bytes()).map_err(|error| (error, text)) });
        cx.spawn_in(window, async move |this, cx| {
            let saved = save.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let _saving = saving;
                match saved {
                    Ok(()) => {
                        let files = [path];
                        let fields = BTreeMap::from([("files".to_owned(), files_field(&files))]);
                        this.hand_over(hearers, &fields, &files, window, cx);
                    },
                    Err((error, text)) => {
                        tracing::warn!("paste: cannot save the text: {error}");
                        if let Some(put_back) = put_back {
                            put_back(text, window, cx);
                        }
                    },
                }
            });
        })
        .detach();
    }

    /// Sends each hearer its paste, letting the mod it reaches, as well as
    /// the one that asked for it, show and share the files.
    fn hand_over(
        &mut self,
        hearers: Vec<(String, Option<String>, Data)>,
        fields: &BTreeMap<String, Data>,
        files: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (owner, to, msg) in hearers {
            crate::render::images::grant(&owner, files);
            // Only where the send may go: a preview's stays in it.
            if let Some(to) = to
                .as_ref()
                .and_then(|to| self.workspace.recipient(&owner, to))
            {
                crate::render::images::grant(&to, files);
            }
            let msg = with_fields(&msg, fields.clone());
            self.dispatch(&owner, &Action::Send { to, msg }, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "terminal")]
    use {
        super::{MAX_BYTES, TerminalPaste, terminal_paste},
        std::{
            hint::black_box,
            time::{Duration, Instant},
        },
    };
    use {
        super::{Pasted, long_text, pasted, payload, save, text_file, too_soon},
        gpui_kit::{ClipboardEntry, ClipboardItem, ExternalPaths, Image, ImageFormat},
        moonframe_core::Data,
        std::path::PathBuf,
    };

    #[test]
    fn copied_files_paste_as_files_and_text_as_text() {
        let files = ClipboardItem {
            entries: vec![
                ClipboardEntry::ExternalPaths(ExternalPaths(
                    vec![PathBuf::from("/tmp/a.pdf")].into(),
                )),
                ClipboardEntry::String("/tmp/a.pdf".to_owned().into()),
            ],
        };
        assert_eq!(
            pasted(&files),
            Some(Pasted::Files(vec![PathBuf::from("/tmp/a.pdf")]))
        );
        assert_eq!(pasted(&ClipboardItem::new_string("hello".into())), None);
    }

    #[cfg(feature = "terminal")]
    #[test]
    fn a_terminal_gets_text_paths_or_control_v() {
        assert_eq!(
            terminal_paste(&ClipboardItem::new_string("ls -la".into())),
            Some(TerminalPaste::Text("ls -la".into()))
        );
        let files = ClipboardItem {
            entries: vec![
                ClipboardEntry::ExternalPaths(ExternalPaths(
                    vec![
                        PathBuf::from("/tmp/shot.png"),
                        PathBuf::from("/tmp/My Shot's.png"),
                    ]
                    .into(),
                )),
                ClipboardEntry::String("shot.png".to_owned().into()),
            ],
        };
        assert_eq!(
            terminal_paste(&files),
            Some(TerminalPaste::Text(
                "/tmp/shot.png '/tmp/My Shot'\\''s.png'".into()
            ))
        );
        let picture = ClipboardItem {
            entries: vec![ClipboardEntry::Image(Image::from_bytes(
                ImageFormat::Png,
                vec![0x89, 0x50, 0x4e, 0x47],
            ))],
        };
        assert_eq!(terminal_paste(&picture), Some(TerminalPaste::ControlV));
        // A picture copied with text beside it (for example a browser URL)
        // still pastes the text, matching `pasted`.
        let picture_with_text = ClipboardItem {
            entries: vec![
                ClipboardEntry::String("https://example.com/pic.png".to_owned().into()),
                ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, vec![
                    0x89, 0x50, 0x4e, 0x47,
                ])),
            ],
        };
        assert_eq!(
            terminal_paste(&picture_with_text),
            Some(TerminalPaste::Text("https://example.com/pic.png".into()))
        );
        assert_eq!(terminal_paste(&ClipboardItem { entries: vec![] }), None);
    }

    #[cfg(feature = "terminal")]
    #[test]
    fn terminal_paths_quote_backslashes_for_posix_and_fish() {
        let files = ClipboardItem {
            entries: vec![ClipboardEntry::ExternalPaths(ExternalPaths(
                vec![
                    PathBuf::from(r"/tmp/a\b.png"),
                    PathBuf::from(r"/tmp/a\\b.png"),
                    PathBuf::from(r"/tmp/a\'b.png"),
                    PathBuf::from(r"/tmp/a\"),
                ]
                .into(),
            ))],
        };
        assert_eq!(
            terminal_paste(&files),
            Some(TerminalPaste::Text(
                [
                    r"'/tmp/a'\\'b.png'",
                    r"'/tmp/a'\\''\\'b.png'",
                    r"'/tmp/a'\\''\''b.png'",
                    r"'/tmp/a'\\''",
                ]
                .join(" ")
            ))
        );
    }

    #[cfg(feature = "terminal")]
    #[test]
    fn a_terminal_pastes_oversized_pictures_as_control_v() {
        let huge = ClipboardItem {
            entries: vec![ClipboardEntry::Image(Image::from_bytes(
                ImageFormat::Png,
                vec![0u8; MAX_BYTES + 1],
            ))],
        };
        assert_eq!(pasted(&huge), None);
        assert_eq!(terminal_paste(&huge), Some(TerminalPaste::ControlV));
    }

    /// Benchmarks the terminal ⌘V paste hot path (`terminal_paste` vs the
    /// prior `ClipboardItem::text()` path, plus copied paths and large
    /// picture-only clipboards):
    ///
    ///   cargo test --release --locked -p moonframe --lib paste::tests::bench_terminal_paste -- --ignored --nocapture
    #[cfg(feature = "terminal")]
    #[test]
    #[ignore = "performance benchmark; run with --release -- --ignored --nocapture"]
    fn bench_terminal_paste() {
        fn bench<R>(label: &str, warmup: usize, iterations: usize, mut f: impl FnMut() -> R) {
            for _ in 0..warmup {
                black_box(f());
            }
            let mut samples = Vec::with_capacity(iterations);
            for _ in 0..iterations {
                let t0 = Instant::now();
                black_box(f());
                samples.push(t0.elapsed());
            }
            samples.sort_unstable();
            let at = |pct: f64| -> Duration {
                let idx = (((samples.len() as f64) * pct).ceil() as usize).saturating_sub(1);
                samples[idx.min(samples.len() - 1)]
            };
            let fmt = |d: Duration| -> String {
                let nanos = d.as_secs_f64() * 1e9;
                if nanos >= 1_000_000.0 {
                    format!("{:.2} ms", nanos / 1e6)
                } else if nanos >= 1_000.0 {
                    format!("{:.2} us", nanos / 1e3)
                } else {
                    format!("{nanos:.0} ns")
                }
            };
            println!(
                "{label:<44} p50={:<9} p95={:<9} p99={:<9} max={}",
                fmt(at(0.50)),
                fmt(at(0.95)),
                fmt(at(0.99)),
                fmt(samples[samples.len() - 1]),
            );
        }

        let short_text = ClipboardItem::new_string("git status --short && cargo test".into());
        let long_text = ClipboardItem::new_string("echo hello world\n".repeat(256));
        let single_file = ClipboardItem {
            entries: vec![
                ClipboardEntry::ExternalPaths(ExternalPaths(
                    vec![PathBuf::from("/Users/penso/Desktop/screenshot-2026.png")].into(),
                )),
                ClipboardEntry::String("screenshot-2026.png".to_owned().into()),
            ],
        };
        let five_quoted_files = ClipboardItem {
            entries: vec![
                ClipboardEntry::ExternalPaths(ExternalPaths(
                    vec![
                        PathBuf::from("/Users/penso/My Shots/one's.png"),
                        PathBuf::from(r"/Users/penso/My Shots/a\\b.png"),
                        PathBuf::from("/Users/penso/My Shots/plain.png"),
                        PathBuf::from(r"/Users/penso/My Shots/c\'d.png"),
                        PathBuf::from("/Users/penso/My Shots/five (copy).png"),
                    ]
                    .into(),
                )),
                ClipboardEntry::String("one's.png".to_owned().into()),
            ],
        };
        let image_16m = ClipboardItem {
            entries: vec![ClipboardEntry::Image(Image::from_bytes(
                ImageFormat::Png,
                vec![0x89u8; 16 * 1024 * 1024],
            ))],
        };
        let image_65m = ClipboardItem {
            entries: vec![ClipboardEntry::Image(Image::from_bytes(
                ImageFormat::Png,
                vec![0x89u8; MAX_BYTES + 1],
            ))],
        };

        let n = 10_000;
        bench("baseline item.text() (32 B text)", 200, n, || {
            black_box(&short_text).text()
        });
        bench("after    terminal_paste (32 B text)", 200, n, || {
            terminal_paste(black_box(&short_text))
        });
        bench("baseline item.text() (4 KiB text)", 200, n, || {
            black_box(&long_text).text()
        });
        bench("after    terminal_paste (4 KiB text)", 200, n, || {
            terminal_paste(black_box(&long_text))
        });
        bench("after    terminal_paste (1 plain file)", 200, n, || {
            terminal_paste(black_box(&single_file))
        });
        bench("after    terminal_paste (5 quoted files)", 200, n, || {
            terminal_paste(black_box(&five_quoted_files))
        });
        bench("prior    pasted (16 MiB image, clones)", 10, 200, || {
            pasted(black_box(&image_16m))
        });
        bench("after    terminal_paste (16 MiB image)", 200, n, || {
            terminal_paste(black_box(&image_16m))
        });
        bench("after    terminal_paste (65 MiB image)", 200, n, || {
            terminal_paste(black_box(&image_65m))
        });

        bench("baseline text + bracketed paste (4 KiB)", 200, n, || {
            black_box(&long_text)
                .text()
                .map(|text| moonframe_terminal::paste(&text, true))
        });
        bench("after    terminal_paste + bracket (4 KiB)", 200, n, || {
            terminal_paste(black_box(&long_text)).map(|p| match p {
                TerminalPaste::ControlV => vec![0x16],
                TerminalPaste::Text(text) => moonframe_terminal::paste(&text, true),
            })
        });
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn enter_waits_for_a_pasted_text_still_being_saved() {
        let enter = gpui_kit::Keystroke::parse("enter").unwrap();
        let newline = gpui_kit::Keystroke::parse("shift-enter").unwrap();
        assert!(too_soon(&enter, 1));
        assert!(!too_soon(&enter, 0));
        assert!(!too_soon(&newline, 1));
    }

    #[test]
    fn only_a_long_text_becomes_a_file() {
        let item = |text: String| ClipboardItem::new_string(text);
        assert_eq!(long_text(&item("cargo test".into())), None);
        assert_eq!(long_text(&item("line\n".repeat(10))), None);
        assert!(long_text(&item("line\n".repeat(11))).is_some());
        assert_eq!(long_text(&item("é".repeat(799))), None);
        assert!(long_text(&item("é".repeat(800))).is_some());
        let Ok(folder) = tempfile::tempdir() else {
            panic!("a folder")
        };
        let path = text_file("a log", folder.path());
        assert!(save(&path, b"a log").is_ok());
        assert!(save(&path, b"a log").is_ok(), "pasted again");
        assert_eq!(std::fs::read(&path).ok(), Some(b"a log".to_vec()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).map(|meta| meta.permissions().mode() & 0o777);
            assert_eq!(mode.ok(), Some(0o600));
        }
    }

    #[test]
    fn a_picture_is_saved_once_with_its_size() {
        // A 1×1 PNG.
        let png: Vec<u8> = vec![
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52,
            0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89,
        ];
        let item = ClipboardItem {
            entries: vec![ClipboardEntry::Image(Image::from_bytes(
                ImageFormat::Png,
                png.clone(),
            ))],
        };
        let Some(picture) = pasted(&item) else {
            panic!("a picture")
        };
        let Ok(folder) = tempfile::tempdir() else {
            panic!("a folder")
        };
        let Some((fields, files)) = payload(picture, folder.path()) else {
            panic!("saved")
        };
        assert_eq!(files.len(), 1);
        assert_eq!(std::fs::read(&files[0]).ok(), Some(png));
        let Some(Data::Map(image)) = fields.get("image") else {
            panic!("{fields:?}")
        };
        assert_eq!(image.get("width"), Some(&Data::Integer(1)));
        assert!(matches!(fields.get("files"), Some(Data::List(paths)) if paths.len() == 1));
        // Pasted again: the same file.
        let again = pasted(&item).and_then(|again| payload(again, folder.path()));
        assert_eq!(again.map(|(_, again)| again), Some(files));
    }
}
