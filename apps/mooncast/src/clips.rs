//! The text copied while Mooncast runs, newest first. Kept in memory alone:
//! it is gone when the app quits, and nothing is written to disk.

use {
    serde_json::{Value, json},
    std::time::SystemTime,
};

const MOST: usize = 200;
/// Longer text is left out.
const LONGEST: usize = 256 * 1024;
/// Rows shared with the views, and the characters of each.
const SHOWN: usize = 40;
const PREVIEW: usize = 4000;

struct Clip {
    id: u64,
    text: String,
    from: Option<String>,
    at: SystemTime,
}

#[derive(Default)]
pub(crate) struct Clips {
    all: Vec<Clip>,
    last: u64,
}

impl Clips {
    /// Keeps `text`, first; copied before, it moves up.
    pub(crate) fn add(&mut self, text: String, from: Option<String>) {
        if text.trim().is_empty() || text.len() > LONGEST {
            return;
        }
        self.all.retain(|clip| clip.text != text);
        self.last += 1;
        self.all.insert(0, Clip {
            id: self.last,
            text,
            from,
            at: SystemTime::now(),
        });
        self.all.truncate(MOST);
    }

    pub(crate) fn text(&self, id: u64) -> Option<&str> {
        let clip = self.all.iter().find(|clip| clip.id == id)?;
        Some(&clip.text)
    }

    /// Those holding `typed`, as rows.
    pub(crate) fn rows(&self, typed: &str) -> Vec<Value> {
        let typed = typed.trim().to_lowercase();
        self.all
            .iter()
            .filter(|clip| typed.is_empty() || clip.text.to_lowercase().contains(&typed))
            .take(SHOWN)
            .map(row)
            .collect()
    }
}

fn row(clip: &Clip) -> Value {
    let line = clip.text.lines().find(|line| !line.trim().is_empty());
    json!({
        "id": clip.id,
        "title": line.unwrap_or("").trim().chars().take(120).collect::<String>(),
        "text": clip.text.chars().take(PREVIEW).collect::<String>(),
        "characters": clip.text.chars().count(),
        "link": clip.text.starts_with("https://") || clip.text.starts_with("http://"),
        "from": clip.from,
        "at": clip.at.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |at| at.as_secs()),
        "ago": ago(clip.at.elapsed().map_or(0, |since| since.as_secs())),
    })
}

fn ago(seconds: u64) -> String {
    match seconds {
        0..60 => "now".to_owned(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86_400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_copied_again_moves_up() {
        let mut clips = Clips::default();
        for text in ["one", "two", "one", "  "] {
            clips.add(text.to_owned(), None);
        }
        let titles: Vec<Value> = clips
            .rows("")
            .iter()
            .map(|row| row["title"].clone())
            .collect();
        assert_eq!(titles, ["one", "two"]);
        assert_eq!(clips.rows("TW").len(), 1);
        assert_eq!(clips.text(3), Some("one"));
    }

    #[test]
    fn times_read_short() {
        assert_eq!([ago(3), ago(240), ago(7300), ago(200_000)], [
            "now", "4m", "2h", "2d"
        ]);
    }
}
