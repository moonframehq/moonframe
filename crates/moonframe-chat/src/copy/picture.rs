//! What a picture says beside what it shows: where and when it was taken,
//! with what, by whom, a smaller copy of it from before it was cropped. None
//! of that goes with a copy. The picture itself is not touched: only the
//! parts known to be needed to draw it are kept, so what is not known goes
//! too, and a file that does not read as its type is not sent.

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Picture {
    // keep-sorted start
    Gif,
    Jpeg,
    Png,
    Webp,
    // keep-sorted end
}

impl Picture {
    pub(super) fn of(extension: &str) -> Option<Self> {
        match extension {
            "gif" => Some(Self::Gif),
            "jpeg" | "jpg" => Some(Self::Jpeg),
            "png" => Some(Self::Png),
            "webp" => Some(Self::Webp),
            _ => None,
        }
    }

    pub(super) fn extension(self) -> &'static str {
        match self {
            Self::Gif => "gif",
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
        }
    }

    /// The picture `bytes` start as.
    pub(super) fn found(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [b'G', b'I', b'F', b'8', ..] => Some(Self::Gif),
            [0xff, 0xd8, 0xff, ..] => Some(Self::Jpeg),
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => Some(Self::Webp),
            _ if bytes.starts_with(PNG) => Some(Self::Png),
            _ => None,
        }
    }
}

/// `bytes` with only what draws them; `None` when they are not a whole
/// picture.
pub(super) fn bare(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut from = Reader(bytes);
    match Picture::found(bytes)? {
        Picture::Gif => gif(&mut from, &mut out),
        Picture::Jpeg => jpeg(&mut from, &mut out),
        Picture::Png => png(&mut from, &mut out),
        Picture::Webp => webp(&mut from, &mut out),
    }?;
    Some(out)
}

/// The bytes not read yet.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn byte(&mut self) -> Option<u8> {
        self.array::<1>().map(|[byte]| byte)
    }
}

/// The signature, then chunks: a length, a name, the data, and a checksum.
fn png(from: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    // One to a line, for the sorting check.
    #[rustfmt::skip]
    const DRAWN: &[&[u8; 4]] = &[
        // keep-sorted start
        b"acTL",
        b"bKGD",
        b"cHRM",
        b"cICP",
        b"cLLI",
        b"fcTL",
        b"fdAT",
        b"gAMA",
        b"iCCP",
        b"IDAT",
        b"IEND",
        b"IHDR",
        b"mDCV",
        b"pHYs",
        b"PLTE",
        b"sBIT",
        b"sRGB",
        b"tRNS",
        // keep-sorted end
    ];
    out.extend(from.take(PNG.len())?);
    loop {
        let size = from.array()?;
        let name = from.array()?;
        let length = usize::try_from(u32::from_be_bytes(size)).ok()?;
        let rest = from.take(length.checked_add(4)?)?;
        if DRAWN.contains(&&name) {
            out.extend(size);
            out.extend(name);
            out.extend(rest);
        }
        if &name == b"IEND" {
            return Some(());
        }
    }
}

/// Segments: a marker, a length and data; after a scan's, the scan itself.
fn jpeg(from: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    const END: u8 = 0xd9;
    const SCAN: u8 = 0xda;
    out.extend(from.take(2)?);
    let mut turned = false;
    loop {
        if from.byte()? != 0xff {
            return None;
        }
        let mut marker = from.byte()?;
        // Any number of these may stand before a marker.
        while marker == 0xff {
            marker = from.byte()?;
        }
        if marker == END {
            out.extend([0xff, END]);
            return Some(());
        }
        let size = from.array()?;
        let data = from.take(usize::from(u16::from_be_bytes(size)).checked_sub(2)?)?;
        match marker {
            // JFIF: its version and density, without its small picture.
            0xe0 if data.starts_with(b"JFIF\0") => {
                segment(out, marker, &[data.get(..12)?, &[0, 0]].concat())?;
            },
            // Exif: only which way up it is.
            0xe1 => {
                if let Some(turn) = turn(data).filter(|_| !turned) {
                    turned = true;
                    segment(out, marker, &exif(turn))?;
                }
            },
            // Its colors.
            0xe2 if data.starts_with(b"ICC_PROFILE\0") => segment(out, marker, data)?,
            0xee if data.starts_with(b"Adobe") => segment(out, marker, data.get(..12)?)?,
            // What other programs put in, and comments.
            0xe0..=0xef | 0xfe => {},
            // Tables, frames and scans.
            0xc0..=0xcf | 0xda..=0xdf => segment(out, marker, data)?,
            _ => return None,
        }
        if marker == SCAN {
            // Up to the next marker: in a scan, 0xff is data before a 0, and
            // before the marks a decoder starts afresh from.
            let end = from
                .0
                .windows(2)
                .position(|pair| pair[0] == 0xff && !matches!(pair[1], 0 | 0xd0..=0xd7 | 0xff))?;
            out.extend(from.take(end)?);
        }
    }
}

fn segment(out: &mut Vec<u8>, marker: u8, data: &[u8]) -> Option<()> {
    out.extend([0xff, marker]);
    out.extend(u16::try_from(data.len() + 2).ok()?.to_be_bytes());
    out.extend(data);
    Some(())
}

/// The Exif tag for which way up a picture is, a number from 1 to 8.
const ORIENTATION: u16 = 0x112;

/// Which way up the Exif in `data` says the picture is.
fn turn(data: &[u8]) -> Option<u8> {
    let tiff = data.strip_prefix(b"Exif\0\0")?;
    let little = match tiff.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let short = |at: usize| {
        let bytes = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    };
    let start = tiff.get(4..8)?.try_into().ok()?;
    let start = usize::try_from(if little {
        u32::from_le_bytes(start)
    } else {
        u32::from_be_bytes(start)
    })
    .ok()?;
    let entries = start.checked_add(2)?;
    (0..usize::from(short(start)?))
        .map(|entry| entries.saturating_add(entry * 12))
        .find(|at| short(*at) == Some(ORIENTATION))
        .and_then(|at| short(at.checked_add(8)?))
        .and_then(|turn| u8::try_from(turn).ok())
        .filter(|turn| (1..=8).contains(turn))
}

/// An Exif that says `turn` and nothing else.
fn exif(turn: u8) -> Vec<u8> {
    let mut out = b"Exif\0\0MM\0*\0\0\0\x08\0\x01".to_vec();
    out.extend(ORIENTATION.to_be_bytes());
    // One short number, and no more entries.
    out.extend([0, 3, 0, 0, 0, 1, 0, turn, 0, 0, 0, 0, 0, 0]);
    out
}

/// A length of what follows, then chunks, each padded to an even size.
fn webp(from: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    /// Set in `VP8X` where there is Exif, and XMP.
    const SAYS: u8 = 0x08 | 0x04;
    /// What comes before the chunks of a frame.
    const FRAME: usize = 16;
    from.take(4)?;
    let size = usize::try_from(u32::from_le_bytes(from.array()?)).ok()?;
    let mut from = Reader(from.take(size)?);
    from.take(4)?;
    let mut kept = b"WEBP".to_vec();
    while let Some((name, data)) = chunk(&mut from)? {
        match name {
            b"VP8 " | b"VP8L" | b"ALPH" | b"ANIM" | b"ICCP" => add(&mut kept, name, data)?,
            b"VP8X" => {
                let mut data = data.to_vec();
                *data.first_mut()? &= !SAYS;
                add(&mut kept, name, &data)?;
            },
            b"ANMF" => {
                let mut inside = Reader(data);
                let mut frame = inside.take(FRAME)?.to_vec();
                while let Some((name, data)) = chunk(&mut inside)? {
                    if matches!(name, b"VP8 " | b"VP8L" | b"ALPH") {
                        add(&mut frame, name, data)?;
                    }
                }
                add(&mut kept, name, &frame)?;
            },
            _ => {},
        }
    }
    out.extend(b"RIFF");
    out.extend(u32::try_from(kept.len()).ok()?.to_le_bytes());
    out.extend(kept);
    Some(())
}

type Chunk<'a> = (&'a [u8; 4], &'a [u8]);

/// The next chunk; `Some(None)` after the last, `None` for a broken one.
fn chunk<'a>(from: &mut Reader<'a>) -> Option<Option<Chunk<'a>>> {
    if from.0.is_empty() {
        return Some(None);
    }
    let name = from.take(4)?.try_into().ok()?;
    let size = usize::try_from(u32::from_le_bytes(from.array()?)).ok()?;
    let data = from.take(size)?;
    // Some leave the last one's out.
    if size % 2 == 1 && !from.0.is_empty() {
        from.take(1)?;
    }
    Some(Some((name, data)))
}

fn add(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) -> Option<()> {
    out.extend(name);
    out.extend(u32::try_from(data.len()).ok()?.to_le_bytes());
    out.extend(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    Some(())
}

/// The screen, then blocks, their data in pieces that end with an empty one.
fn gif(from: &mut Reader<'_>, out: &mut Vec<u8>) -> Option<()> {
    /// The colors that follow, where `flags` says so.
    fn colors(flags: u8) -> usize {
        if flags & 0x80 == 0 {
            0
        } else {
            3 << ((flags & 7) + 1)
        }
    }
    let screen = from.take(13)?;
    out.extend(screen);
    out.extend(from.take(colors(screen[10]))?);
    loop {
        match from.byte()? {
            // A picture.
            0x2c => {
                let place = from.take(9)?;
                out.push(0x2c);
                out.extend(place);
                out.extend(from.take(colors(place[8]))?);
                out.push(from.byte()?);
                out.extend(pieces(from)?);
            },
            0x21 => {
                let kind = from.byte()?;
                let data = pieces(from)?;
                match kind {
                    // How long it shows, and what is clear.
                    0xf9 => {
                        out.extend([0x21, kind]);
                        out.extend(data);
                    },
                    // How often it plays again: its name, then that alone.
                    0xff if data.starts_with(b"\x0bNETSCAPE2.0\x03\x01")
                        || data.starts_with(b"\x0bANIMEXTS1.0\x03\x01") =>
                    {
                        out.extend([0x21, kind]);
                        out.extend(data.get(..16)?);
                        out.push(0);
                    },
                    _ => {},
                }
            },
            0x3b => {
                out.push(0x3b);
                return Some(());
            },
            _ => return None,
        }
    }
}

/// The pieces up to the empty one, with their lengths and it.
fn pieces<'a>(from: &mut Reader<'a>) -> Option<&'a [u8]> {
    let all = from.0;
    loop {
        let size = usize::from(from.byte()?);
        if size == 0 {
            return all.get(..all.len() - from.0.len());
        }
        from.take(size)?;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
