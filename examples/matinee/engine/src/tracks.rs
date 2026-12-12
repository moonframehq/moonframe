//! A file's sound and subtitle tracks, as the menus list them, and the ones
//! chosen.

use {
    ffmpeg_next::{self as ffmpeg, format::context::Input, media::Type},
    serde_json::{Value, json},
};

/// The streams to play, by index in the file; `None` for none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub audio: Option<usize>,
    pub subtitles: Option<usize>,
    pub external: Option<std::path::PathBuf>,
}

/// Subtitle codecs the engine draws: every text format (through libass)
/// and the picture formats of discs and broadcasts.
fn drawable(id: ffmpeg::codec::Id) -> bool {
    use ffmpeg::codec::Id::*;
    let text = unsafe { ffmpeg::ffi::avcodec_descriptor_get(id.into()).as_ref() }
        .is_some_and(|descriptor| descriptor.props & ffmpeg::ffi::AV_CODEC_PROP_TEXT_SUB != 0);
    text || matches!(id, HDMV_PGS_SUBTITLE | DVD_SUBTITLE | DVB_SUBTITLE)
}

fn tag(stream: &ffmpeg::Stream, key: &str) -> Option<String> {
    stream.metadata().get(key).map(str::to_owned)
}

fn is_default(stream: &ffmpeg::Stream) -> bool {
    stream
        .disposition()
        .contains(ffmpeg::format::stream::Disposition::DEFAULT)
}

/// The tracks a menu offers, as the engine's state carries them.
pub fn list(input: &Input) -> Value {
    let mut audio = Vec::new();
    let mut subtitles = Vec::new();
    for stream in input.streams() {
        let parameters = stream.parameters();
        let codec = format!("{:?}", parameters.id()).to_lowercase();
        let language = tag(&stream, "language");
        let title = tag(&stream, "title");
        match parameters.medium() {
            Type::Audio => {
                let channels = unsafe { (*parameters.as_ptr()).ch_layout.nb_channels };
                audio.push(json!({
                    "index": stream.index(),
                    "codec": codec,
                    "channels": channels,
                    "language": language,
                    "title": title,
                    "default": is_default(&stream),
                }));
            },
            Type::Subtitle => subtitles.push(json!({
                "index": stream.index(),
                "codec": codec,
                "language": language,
                "title": title,
                "default": is_default(&stream),
                "forced": stream
                    .disposition()
                    .contains(ffmpeg::format::stream::Disposition::FORCED),
                "drawable": drawable(parameters.id()),
            })),
            _ => {},
        }
    }
    json!({ "audio": audio, "subtitles": subtitles })
}

/// What plays when nothing was chosen: the file's best sound, and its
/// forced or default subtitles if they can be drawn.
pub fn default_choice(input: &Input, prefs: &crate::preferences::Preferences) -> Choice {
    let preferred = |kind, lang: &str| {
        input
            .streams()
            .find(|s| {
                let p = s.parameters();
                p.medium() == kind
                    && (kind != Type::Subtitle || drawable(p.id()))
                    && !lang.is_empty()
                    && s.metadata()
                        .get("language")
                        .is_some_and(|code| code.eq_ignore_ascii_case(lang))
            })
            .map(|s| s.index())
    };
    let audio = input
        .streams()
        .best(Type::Audio)
        .map(|stream| stream.index());
    let subtitles = input
        .streams()
        .filter(|stream| {
            stream.parameters().medium() == Type::Subtitle && drawable(stream.parameters().id())
        })
        .find(|stream| {
            let disposition = stream.disposition();
            disposition.contains(ffmpeg::format::stream::Disposition::FORCED)
                || disposition.contains(ffmpeg::format::stream::Disposition::DEFAULT)
        })
        .map(|stream| stream.index());
    Choice {
        audio: preferred(Type::Audio, &prefs.audio).or(audio),
        subtitles: if prefs.subtitles == "off" {
            None
        } else {
            preferred(Type::Subtitle, &prefs.subtitles).or(subtitles)
        },
        external: None,
    }
}

/// Whether `index` is a stream of `medium` in the file.
pub fn valid(input: &Input, index: usize, medium: Type) -> bool {
    input
        .stream(index)
        .is_some_and(|stream| stream.parameters().medium() == medium)
}
