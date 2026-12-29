//! The icon a plugin brings: `icon.svg` or `icon.png` in its folder, and
//! the same picture as text, in the reviewed list.

use {
    base64::{Engine as _, engine::general_purpose::STANDARD},
    std::{fs, path::Path},
};

/// The most an icon may hold, in bytes: the list carries one a plugin.
const LARGEST: usize = 16 * 1024;
/// The most pixels a PNG may be wide or high.
const WIDEST: u32 = 1024;
/// The most elements one in an SVG may be inside of. Each can be a picture
/// of its own to put together, all held at once.
const DEEPEST: usize = 16;
/// What an SVG may hold: shapes, and the gradients that fill them. What draws
/// other parts again (`use`, `mask`, `pattern`, `clipPath`, `marker`) can
/// grow without end, each copy holding copies.
const DRAWS: &[&str] = &[
    // keep-sorted start
    "circle",
    "defs",
    "desc",
    "ellipse",
    "g",
    "line",
    "linearGradient",
    "path",
    "polygon",
    "polyline",
    "radialGradient",
    "rect",
    "stop",
    "svg",
    "title",
    // keep-sorted end
];
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const PNG_TEXT: &str = "data:image/png;base64,";

/// A checked picture, small enough to draw in a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnIcon {
    Png(Vec<u8>),
    Svg(Vec<u8>),
}

impl OwnIcon {
    /// The one in a plugin's `folder`, if it brings one; an SVG goes first.
    pub(in super::super) fn read(folder: &Path) -> Result<Option<Self>, String> {
        for (name, check) in [
            ("icon.svg", Self::svg as fn(Vec<u8>) -> Result<Self, String>),
            ("icon.png", Self::png),
        ] {
            let path = folder.join(name);
            let Ok(meta) = path.symlink_metadata() else {
                continue;
            };
            if !meta.is_file() {
                return Err(format!("{name} is not a file"));
            }
            if meta.len() > LARGEST as u64 {
                return Err(format!("{name} is over {} KB", LARGEST / 1024));
            }
            let bytes = fs::read(&path).map_err(|error| format!("{name}: {error}"))?;
            return check(bytes)
                .map(Some)
                .map_err(|problem| format!("{name} {problem}"));
        }
        Ok(None)
    }

    /// The one [`Self::written`] wrote.
    pub(super) fn parse(text: &str) -> Result<Self, String> {
        match text.strip_prefix(PNG_TEXT) {
            // Base64 takes four characters for three bytes.
            Some(text) if text.len() <= LARGEST / 3 * 4 + 4 => STANDARD
                .decode(text)
                .map_err(|error| error.to_string())
                .and_then(Self::png),
            Some(_) => Err("is too large".to_owned()),
            None => Self::svg(text.as_bytes().to_vec()),
        }
    }

    /// The picture as text, for the list.
    pub fn written(&self) -> String {
        match self {
            Self::Png(bytes) => format!("{PNG_TEXT}{}", STANDARD.encode(bytes)),
            Self::Svg(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        }
    }

    fn png(bytes: Vec<u8>) -> Result<Self, String> {
        let side = |at: usize| {
            let bytes = bytes.get(at..at + 4)?.try_into().ok()?;
            Some(u32::from_be_bytes(bytes)).filter(|side| (1..=WIDEST).contains(side))
        };
        if bytes.len() > LARGEST {
            Err("is too large".to_owned())
        } else if !bytes.starts_with(PNG) || bytes.get(12..16) != Some(b"IHDR") {
            Err("is not a PNG".to_owned())
        } else if side(16).is_none() || side(20).is_none() {
            // A few bytes can unpack into a picture that fills the memory.
            Err(format!("must be 1 to {WIDEST} pixels wide and high"))
        } else {
            Ok(Self::Png(bytes))
        }
    }

    /// An SVG that draws only what it holds: only [`DRAWS`], and
    /// no other file.
    fn svg(bytes: Vec<u8>) -> Result<Self, String> {
        if bytes.len() > LARGEST {
            return Err("is too large".to_owned());
        }
        let text = std::str::from_utf8(&bytes).map_err(|_| "is not text".to_owned())?;
        // Refuses a DTD, and with it entities.
        let document = roxmltree::Document::parse(text).map_err(|error| error.to_string())?;
        if document.root_element().tag_name().name() != "svg" {
            return Err("is not an SVG".to_owned());
        }
        if !fits(document.root_element()) {
            return Err(format!(
                "needs a viewBox, or a width and height, of 1 to {WIDEST} pixels"
            ));
        }
        for node in document.descendants().filter(roxmltree::Node::is_element) {
            let name = node.tag_name().name();
            if !DRAWS.contains(&name) {
                return Err(format!("may not hold <{}>", super::printable(name)));
            }
            if node
                .ancestors()
                .skip(DEEPEST + 1)
                .any(|above| above.is_element())
            {
                return Err(format!("may not nest more than {DEEPEST} deep"));
            }
            // As `blur(9px)` one needs no element.
            let filtered = node.attributes().any(|attribute| {
                attribute.name() == "filter"
                    || attribute.name() == "style" && attribute.value().contains("filter")
            });
            if filtered {
                return Err("may not use a filter".to_owned());
            }
            let outside = node
                .attributes()
                .any(|attribute| attribute.name() == "href" && !attribute.value().starts_with('#'));
            if outside {
                return Err("may not link to anything outside it".to_owned());
            }
        }
        Ok(Self::Svg(bytes))
    }
}

/// Whether `svg` says how large it is, in pixels, and is not too large: it
/// is drawn at that size before it is scaled.
fn fits(svg: roxmltree::Node) -> bool {
    let fits = |side: &str| {
        let side = side.trim().trim_end_matches("px").parse::<f32>();
        side.is_ok_and(|side| (1.0..=WIDEST as f32).contains(&side))
    };
    let sides = [svg.attribute("width"), svg.attribute("height")];
    let view = svg.attribute("viewBox").map(|view| {
        let numbers: Vec<&str> = view
            .split([' ', ','])
            .filter(|number| !number.is_empty())
            .collect();
        matches!(numbers.as_slice(), [_, _, width, height] if fits(width) && fits(height))
    });
    svg.attribute("style").is_none()
        && sides.iter().flatten().all(|side| fits(side))
        && view.unwrap_or(sides.iter().all(Option::is_some))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const SVG: &str =
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><circle r="4"/></svg>"#;

    fn png(side: u32) -> Vec<u8> {
        let mut bytes = PNG.to_vec();
        bytes.extend_from_slice(b"\0\0\0\x0dIHDR");
        bytes.extend_from_slice(&side.to_be_bytes());
        bytes.extend_from_slice(&side.to_be_bytes());
        bytes
    }

    #[test]
    fn a_folder_s_icon_is_read_and_written_as_text() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(OwnIcon::read(dir.path()), Ok(None));
        fs::write(dir.path().join("icon.png"), png(64)).unwrap();
        let read = OwnIcon::read(dir.path()).unwrap().unwrap();
        assert_eq!(read, OwnIcon::Png(png(64)));
        assert_eq!(OwnIcon::parse(&read.written()), Ok(read));
        fs::write(dir.path().join("icon.svg"), SVG).unwrap();
        let read = OwnIcon::read(dir.path()).unwrap().unwrap();
        assert_eq!(read.written(), SVG);
        assert_eq!(OwnIcon::parse(SVG), Ok(read));
        fs::write(dir.path().join("icon.svg"), " ".repeat(LARGEST + 1)).unwrap();
        assert!(OwnIcon::read(dir.path()).is_err());
    }

    #[test]
    fn a_picture_that_reaches_out_or_blows_up_is_refused() {
        for inside in [
            r#"<image href="file:///etc/passwd"/>"#,
            r##"<use href='#a'/>"##,
            r#"<script>x</script>"#,
            r#"<style>@import "x"</style>"#,
            r#"<a href="https://example.com"/>"#,
            r#"<linearGradient href="b.svg"/>"#,
            r##"<mask id="a"><g mask="url(#b)"/></mask>"##,
            r##"<pattern id="a"><rect fill="url(#b)"/></pattern>"##,
            r##"<clipPath id="a"><path clip-path="url(#b)"/></clipPath>"##,
            r##"<marker id="a"><path marker-end="url(#b)"/></marker>"##,
            r#"<symbol/>"#,
            r#"<g filter="blur(9px)"/>"#,
            r#"<g style="filter: blur(9px)"/>"#,
            r#"<g xmlns:x="http://www.w3.org/1999/xlink"><a x:href="b.svg"/></g>"#,
        ] {
            let svg = SVG.replace("<circle", &format!("{inside}<circle"));
            assert!(OwnIcon::parse(&svg).is_err(), "{inside}");
        }
        let nested = |deep: usize| {
            let groups = "<g opacity='.5'>".repeat(deep) + &"</g>".repeat(deep);
            OwnIcon::parse(&SVG.replace("<circle", &format!("{groups}<circle")))
        };
        assert!(nested(DEEPEST - 1).is_ok() && nested(DEEPEST + 1).is_err());
        let gradient = r##"<defs><linearGradient id="a"><stop offset="0"/></linearGradient></defs>
            <g style="fill: red"><rect fill="url(#a)" width="8" height="8"/></g>"##;
        assert!(OwnIcon::parse(&SVG.replace("<circle", &format!("{gradient}<circle"))).is_ok());
        assert!(OwnIcon::parse("<!DOCTYPE svg [<!ENTITY a 'b'>]><svg/>").is_err());
        assert!(OwnIcon::parse("<html/>").is_err());
        for size in [
            "",
            "viewBox='0 0 8'",
            "viewBox='0 0 9999 8'",
            "width='8'",
            "width='9in' height='8'",
        ] {
            assert!(OwnIcon::parse(&format!("<svg {size}/>")).is_err(), "{size}");
        }
        assert!(OwnIcon::parse("<svg width='8' height='8px'/>").is_ok());
        assert!(OwnIcon::png(png(WIDEST + 1)).is_err());
        assert!(OwnIcon::png(png(0)).is_err());
        assert!(OwnIcon::png(b"GIF89a".to_vec()).is_err());
    }
}
