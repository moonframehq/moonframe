//! What is asked of Wikipedia and Wikimedia Commons, and what is taken from
//! their answers. Anyone can edit both, so nothing in them is trusted: texts
//! are cut and lose their markup, and a picture comes from Wikimedia's own
//! hosts or not at all.

use serde_json::Value;

const WIKIPEDIA: &str = "https://en.wikipedia.org/w/api.php?action=query&format=json";
const COMMONS: &str = "https://commons.wikimedia.org/w/api.php?action=query&format=json";
/// Of each picture: where it is, `WIDTH` wide, and whose it is.
const INFO: &str = "&prop=imageinfo&iiprop=url|mime|size|extmetadata&iiextmetadatafilter=Artist|LicenseShortName&iiurlwidth=960";

/// How far an article's place may be: a park is large.
const NEAR_KM: f64 = 30.0;
/// How far around a place pictures of it are, in metres.
const AROUND: u32 = 1500;
const PHOTOS: usize = 6;
/// The narrowest original worth showing.
const NARROWEST: f64 = 640.0;
/// The longest description, and name of who took a picture.
const ABOUT: usize = 320;
const NAME: usize = 60;

/// Words that name a kind of place, not one.
const COMMON: [&str; 16] = [
    "area", "beach", "city", "county", "historic", "lake", "museum", "national", "park", "point",
    "preserve", "regional", "river", "state", "trail", "town",
];
/// In a file's name, what is not a view of the place.
const NOT_VIEWS: [&str; 8] = [
    "coat of arms",
    "diagram",
    "flag of",
    "locator",
    "logo",
    "map",
    "seal of",
    "sign",
];

pub struct Spot {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, PartialEq)]
pub struct Article {
    pub title: String,
    pub about: String,
    pub link: String,
    pub picture: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Photo {
    pub url: String,
    /// Its name in the image cache.
    pub file: String,
    /// Who took it and its licence, as both must be shown.
    pub by: String,
    pub page: String,
}

pub fn article_url(spot: &Spot) -> String {
    format!(
        "{WIKIPEDIA}&generator=search&gsrlimit=5&gsrsearch={}&prop=extracts|coordinates|pageimages|info&inprop=url&piprop=name&exintro=1&explaintext=1&exsentences=2&exlimit=5",
        encoded(&spot.name)
    )
}

/// Pictures that go by an article's name.
pub fn named_url(title: &str) -> String {
    let title = title.replace('"', " ");
    format!(
        "{COMMONS}&generator=search&gsrnamespace=6&gsrlimit=20&gsrsearch={}{INFO}",
        encoded(&format!("\"{title}\" filetype:bitmap"))
    )
}

/// Pictures taken around `spot`.
pub fn near_url(spot: &Spot) -> String {
    format!(
        "{COMMONS}&generator=geosearch&ggsnamespace=6&ggslimit=20&ggsradius={AROUND}&ggscoord={}|{}{INFO}",
        spot.lat, spot.lon
    )
}

fn encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                char::from(byte).to_string()
            },
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// The pages of an answer, best match first.
fn pages(answer: &Value) -> Vec<&Value> {
    let mut pages: Vec<&Value> = answer["query"]["pages"]
        .as_object()
        .map(|pages| pages.values().collect())
        .unwrap_or_default();
    pages.sort_by_key(|page| page["index"].as_u64().unwrap_or(u64::MAX));
    pages
}

/// The article about `spot`: near it, and sharing a word of its name.
pub fn article(answer: &Value, spot: &Spot) -> Option<Article> {
    pages(answer).into_iter().find_map(|page| {
        let title = page["title"].as_str()?;
        let at = &page["coordinates"][0];
        let away = kilometres(spot, at["lat"].as_f64()?, at["lon"].as_f64()?);
        let link = page["fullurl"].as_str()?;
        let about = cut(&plain(page["extract"].as_str()?), ABOUT);
        (away <= NEAR_KM
            && alike(title, &spot.name)
            && !about.is_empty()
            && link.starts_with("https://en.wikipedia.org/"))
        .then(|| Article {
            title: title.to_owned(),
            about,
            link: link.to_owned(),
            picture: page["pageimage"].as_str().map(str::to_owned),
        })
    })
}

/// Whether two names share a word that names this place, or are the same.
fn alike(one: &str, other: &str) -> bool {
    let words = |name: &str| -> Vec<String> {
        name.to_lowercase()
            .split(|letter: char| !letter.is_alphanumeric())
            .filter(|word| word.chars().count() > 2 && !COMMON.contains(word))
            .map(str::to_owned)
            .collect()
    };
    let others = words(other);
    one.eq_ignore_ascii_case(other) || words(one).iter().any(|word| others.contains(word))
}

fn kilometres(spot: &Spot, lat: f64, lon: f64) -> f64 {
    let (from, to) = (spot.lat.to_radians(), lat.to_radians());
    let half = |degrees: f64| (degrees.to_radians() / 2.0).sin().powi(2);
    let part = half(lat - spot.lat) + from.cos() * to.cos() * half(lon - spot.lon);
    2.0 * 6371.0 * part.sqrt().min(1.0).asin()
}

/// The pictures in an answer that show a place, `lead` first.
pub fn photos(answer: &Value, lead: Option<&str>) -> Vec<Photo> {
    let lead = lead.map(|name| name.replace('_', " "));
    let mut found: Vec<(bool, Photo)> = pages(answer)
        .into_iter()
        .filter_map(|page| {
            let name = page["title"].as_str()?.strip_prefix("File:")?;
            let first = lead.as_deref() == Some(name);
            Some((!first, photo(name, &page["imageinfo"][0])?))
        })
        .collect();
    // Stable: the rest stay in the order they came.
    found.sort_by_key(|(later, _)| *later);
    found
        .into_iter()
        .map(|(_, photo)| photo)
        .take(PHOTOS)
        .collect()
}

fn photo(name: &str, info: &Value) -> Option<Photo> {
    let lower = name.to_lowercase();
    if NOT_VIEWS.iter().any(|what| has_word(&lower, what)) {
        return None;
    }
    let kind = match info["mime"].as_str()? {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        _ => return None,
    };
    let (width, height) = (info["width"].as_f64()?, info["height"].as_f64()?);
    // Upright ones and panoramas leave little to see in a card's strip.
    if width < NARROWEST || !(1.0..=2.6).contains(&(width / height)) {
        return None;
    }
    // Without what the address says of where it was asked from.
    let url = info["thumburl"].as_str()?.split('?').next()?.to_owned();
    let page = info["descriptionurl"].as_str()?.to_owned();
    let host = url.strip_prefix("https://")?.split('/').next()?;
    if !host.ends_with(".wikimedia.org") || !page.starts_with("https://commons.wikimedia.org/") {
        return None;
    }
    let told = |field: &str| {
        info["extmetadata"][field]["value"]
            .as_str()
            .map(|text| cut(&plain(text), NAME))
            .filter(|text| !text.is_empty())
    };
    let by = match (told("Artist"), told("LicenseShortName")?) {
        (Some(artist), licence) => format!("{artist} · {licence}"),
        (None, licence) => licence,
    };
    Some(Photo {
        file: format!("{:016x}.{kind}", hash(&url)),
        url,
        by,
        page,
    })
}

/// Whether `what` is in `text` by itself, not in another word.
fn has_word(text: &str, what: &str) -> bool {
    text.match_indices(what).any(|(at, _)| {
        let letter = |found: Option<char>| found.is_some_and(char::is_alphabetic);
        !letter(text[..at].chars().next_back()) && !letter(text[at + what.len()..].chars().next())
    })
}

/// `text` without tags and the few entities names have, on one line.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut tag = false;
    for letter in text.chars() {
        match letter {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if tag => {},
            _ => out.push(letter),
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text`, cut after a word where it is longer than `most`.
fn cut(text: &str, most: usize) -> String {
    let Some((end, _)) = text.char_indices().nth(most) else {
        return text.to_owned();
    };
    let kept = &text[..end];
    let end = kept.rfind(' ').unwrap_or(end);
    format!("{}…", kept[..end].trim_end_matches([',', '.', ' ']))
}

/// FNV-1a: a name for a file, the same at every launch.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests;
