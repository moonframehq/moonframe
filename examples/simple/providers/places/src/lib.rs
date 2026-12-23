//! Photos and a few words about a place, looked up when a card asks:
//! `{ look = { key, place, lat, lon } }`, published as
//! `found[key] = { looking, about?, link?, photos = { { src, by, page } }, error? }`.
//!
//! The place's Wikipedia article is found by name, and only one that is near
//! enough counts. Its name then finds pictures on Wikimedia Commons; without
//! an article, what was taken around the place does. Each picture is saved in
//! the image cache, the only place `ui.image` shows files from.

mod wiki;

use {
    moonframe_provider::{Provider, host_call, log},
    serde_json::{Map, Value, json},
    std::collections::VecDeque,
    wiki::{Photo, Spot},
};

/// Places kept, the oldest forgotten first.
const KEPT: usize = 60;
/// Requests at once; the host allows eight.
const AT_ONCE: usize = 6;
/// The longest name or key taken from a card.
const LONGEST: usize = 160;
/// Where the pictures are, as provider.toml's `[files] write` has it.
const FOLDER: &str = "~/.cache/moonframe/images/places";
/// Wikimedia asks programs to say what they are.
const AGENT: &str = "MoonframeSimple/0.1 (+https://github.com/moonframehq/moonframe)";

#[derive(Default)]
pub struct Places {
    /// Oldest first.
    kept: Vec<Place>,
    /// Places looked up so far, which numbers each.
    asked: u64,
    waiting: VecDeque<Value>,
    running: usize,
}

struct Place {
    /// What its requests are tagged with: a key may be longer than a tag.
    id: u64,
    key: String,
    spot: Spot,
    about: Option<String>,
    link: Option<String>,
    /// The article's own picture, shown first.
    lead: Option<String>,
    photos: Vec<Shot>,
    /// Its answers still to come.
    pending: usize,
    error: Option<String>,
}

struct Shot {
    photo: Photo,
    /// Unset while it is on its way.
    saved: Option<bool>,
}

impl Provider for Places {
    fn start(_: Value) -> Result<Self, String> {
        Ok(Self::default())
    }

    fn tick(&mut self) -> Option<Value> {
        Some(self.published())
    }

    fn receive(&mut self, message: Value) -> Option<Value> {
        if let Some(answer) = message.get("http") {
            self.running = self.running.saturating_sub(1);
            self.answered(answer);
        } else {
            self.look(message.get("look")?)?;
        }
        self.send();
        Some(self.published())
    }
}

impl Places {
    /// Starts looking `asked` up, unless it is known or being looked up.
    fn look(&mut self, asked: &Value) -> Option<()> {
        let text = |name: &str| {
            asked[name]
                .as_str()
                .map(str::trim)
                .filter(|text| !text.is_empty() && text.len() <= LONGEST)
                .map(str::to_owned)
        };
        let (key, name) = (text("key")?, text("place")?);
        let spot = Spot {
            name,
            lat: asked["lat"].as_f64().filter(|lat| lat.abs() <= 90.0)?,
            lon: asked["lon"].as_f64().filter(|lon| lon.abs() <= 180.0)?,
        };
        if let Some(at) = self.kept.iter().position(|place| place.key == key) {
            // One that failed is tried again.
            if self.kept[at].error.is_none() || self.kept[at].pending > 0 {
                return None;
            }
            self.kept.remove(at);
        }
        if self.kept.len() >= KEPT {
            self.kept.remove(0);
        }
        self.asked += 1;
        let id = self.asked;
        self.ask(id, "article", 0, &wiki::article_url(&spot));
        self.kept.push(Place {
            id,
            key,
            spot,
            about: None,
            link: None,
            lead: None,
            photos: Vec::new(),
            pending: 1,
            error: None,
        });
        Some(())
    }

    fn ask(&mut self, id: u64, step: &str, index: usize, url: &str) {
        self.waiting.push_back(json!({
            "url": url,
            "headers": { "User-Agent": AGENT },
            // Text, as the host hands it back.
            "tag": json!({ "id": id, "step": step, "index": index }).to_string(),
        }));
    }

    /// Sends what waits, as many at once as may be.
    fn send(&mut self) {
        while self.running < AT_ONCE {
            let Some(request) = self.waiting.pop_front() else {
                return;
            };
            match host_call::<_, Value>("http", "send", &request) {
                Ok(_) => self.running += 1,
                Err(error) => self.answered(&json!({ "tag": request["tag"], "error": error })),
            }
        }
    }

    fn answered(&mut self, answer: &Value) {
        let tag: Value = answer["tag"]
            .as_str()
            .and_then(|tag| serde_json::from_str(tag).ok())
            .unwrap_or_default();
        let tag = &tag;
        // One forgotten meanwhile has nothing to add to.
        let Some(at) = self.kept.iter().position(|place| tag["id"] == place.id) else {
            return;
        };
        self.kept[at].pending = self.kept[at].pending.saturating_sub(1);
        let failed = match (answer["error"].as_str(), answer["status"].as_u64()) {
            (Some(error), _) => Some(error.to_owned()),
            (None, Some(200)) => None,
            (None, status) => Some(format!("status {}", status.unwrap_or_default())),
        };
        if let Some(error) = failed {
            if tag["step"] == "photo" {
                self.shot(at, tag, false);
            } else {
                log(&format!("a place was not found: {error}"));
                self.kept[at].error = Some(error);
            }
            return;
        }
        let page = || -> Value {
            answer["body"]
                .as_str()
                .and_then(|body| serde_json::from_str(body).ok())
                .unwrap_or_default()
        };
        match tag["step"].as_str() {
            Some("article") => {
                let article = wiki::article(&page(), &self.kept[at].spot);
                let place = &mut self.kept[at];
                let (step, url) = match article {
                    Some(article) => {
                        let url = wiki::named_url(&article.title);
                        place.about = Some(article.about);
                        place.link = Some(article.link);
                        place.lead = article.picture;
                        ("named", url)
                    },
                    None => ("near", wiki::near_url(&place.spot)),
                };
                self.follow(at, step, 0, &url);
            },
            Some(step @ ("named" | "near")) => {
                let photos = wiki::photos(&page(), self.kept[at].lead.as_deref());
                if photos.is_empty() && step == "named" {
                    let url = wiki::near_url(&self.kept[at].spot);
                    self.follow(at, "near", 0, &url);
                    return;
                }
                for (index, photo) in photos.into_iter().enumerate() {
                    let there: Result<Value, String> =
                        host_call("files", "stat", &json!({ "path": path(&photo) }));
                    let saved = there.is_ok_and(|stat| stat["file"] == true);
                    if !saved {
                        self.follow(at, "photo", index, &photo.url);
                    }
                    self.kept[at].photos.push(Shot {
                        photo,
                        saved: saved.then_some(true),
                    });
                }
            },
            Some("photo") => {
                let saved = self.keep(at, index(tag), answer);
                self.shot(at, tag, saved);
            },
            _ => {},
        }
    }

    /// Asks one more thing about the place at `at`.
    fn follow(&mut self, at: usize, step: &str, index: usize, url: &str) {
        self.kept[at].pending += 1;
        let id = self.kept[at].id;
        self.ask(id, step, index, url);
    }

    fn shot(&mut self, at: usize, tag: &Value, saved: bool) {
        if let Some(shot) = index(tag).and_then(|index| self.kept[at].photos.get_mut(index)) {
            shot.saved = Some(saved);
        }
    }

    /// Writes the picture in `answer` to the image cache.
    fn keep(&self, at: usize, index: Option<usize>, answer: &Value) -> bool {
        let kind = answer["headers"]["content-type"]
            .as_str()
            .unwrap_or_default();
        let shot = index.and_then(|index| self.kept[at].photos.get(index));
        let (Some(shot), Some(bytes), true) = (
            shot,
            answer["body_base64"].as_str(),
            kind.starts_with("image/"),
        ) else {
            return false;
        };
        let written: Result<Value, String> = host_call(
            "files",
            "write",
            &json!({ "path": path(&shot.photo), "base64": bytes, "create_dirs": true }),
        );
        if let Err(error) = &written {
            log(&format!("a photo was not saved: {error}"));
        }
        written.is_ok()
    }

    fn published(&self) -> Value {
        let found: Map<String, Value> = self
            .kept
            .iter()
            .map(|place| (place.key.clone(), place.published()))
            .collect();
        json!({ "available": true, "found": found })
    }
}

impl Place {
    fn published(&self) -> Value {
        // In order, up to the first still on its way: one that shows does
        // not move as others arrive.
        let photos: Vec<Value> = self
            .photos
            .iter()
            .take_while(|shot| shot.saved.is_some())
            .filter(|shot| shot.saved == Some(true))
            .map(|shot| {
                json!({
                    "src": path(&shot.photo),
                    "by": shot.photo.by,
                    "page": shot.photo.page,
                })
            })
            .collect();
        json!({
            "looking": self.pending > 0,
            "about": self.about,
            "link": self.link,
            "photos": photos,
            "error": self.error,
        })
    }
}

/// Where `photo` is kept.
fn path(photo: &Photo) -> String {
    format!("{FOLDER}/{}", photo.file)
}

fn index(tag: &Value) -> Option<usize> {
    usize::try_from(tag["index"].as_u64()?).ok()
}

moonframe_provider::export!(Places);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_still_fits_the_tag_of_its_request() {
        let mut places = Places::default();
        let key = "a".repeat(LONGEST);
        let asked = json!({ "key": key, "place": "b".repeat(LONGEST), "lat": 1, "lon": 2 });
        places.look(&asked).unwrap();
        // The host takes tags of 128 bytes at most.
        assert!(places.waiting[0]["tag"].as_str().unwrap().len() <= 128);
    }
}
