//! A chat to read: a page of what was said in it, with the words looked for
//! marked. The `chat` provider answers so for the app's own chats and `past`
//! for those of other apps, so one view draws both.

use serde_json::{Value, json};

/// The messages of a page.
const PAGE: usize = 40;
/// How many of a page's come before the first with the words looked for.
const BEFORE: usize = 2;
/// The most of one message that is shown, in bytes.
const LONG: usize = 6000;
/// The most words looked for, and the most marked in one message.
const MAX_WORDS: usize = 12;
const MAX_MARKS: usize = 20;
/// How much is shown around what was found, in characters.
const LEAD: usize = 40;
const REST: usize = 120;

/// One message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub user: bool,
    pub text: String,
}

/// The words of a search: each has to be somewhere in a chat, in small or
/// capital letters, whole or not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words(Vec<Vec<char>>);

impl Words {
    pub fn new(text: &str) -> Self {
        let mut words: Vec<Vec<char>> = Vec::new();
        for word in text.split_whitespace() {
            let word: Vec<char> = word.chars().flat_map(char::to_lowercase).collect();
            if !words.contains(&word) && words.len() < MAX_WORDS {
                words.push(word);
            }
        }
        Self(words)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Each word, in small letters.
    pub fn each(&self) -> impl Iterator<Item = String> + '_ {
        self.0.iter().map(|word| word.iter().collect())
    }

    /// Which of the words are in `text`, by their place.
    pub fn within(&self, text: &str) -> Vec<bool> {
        self.0
            .iter()
            .map(|word| find(text, word).is_some())
            .collect()
    }

    /// Where the words are in `text`, `[from, to)` in bytes, in order.
    fn marks(&self, text: &str) -> Vec<(usize, usize)> {
        let mut marks: Vec<(usize, usize)> = Vec::new();
        for word in &self.0 {
            let mut from = 0;
            while marks.len() < MAX_MARKS * MAX_WORDS
                && let Some((start, end)) = find(&text[from..], word)
            {
                marks.push((from + start, from + end));
                from += end;
            }
        }
        marks.sort_unstable();
        let mut last = 0;
        marks.retain(|(start, end)| {
            let apart = *start >= last;
            last = if apart {
                *end
            } else {
                last
            };
            apart
        });
        marks.truncate(MAX_MARKS);
        marks
    }

    /// The first word found in `text`, with what is around it on one line:
    /// before, it, after.
    pub fn around(&self, text: &str) -> Option<[String; 3]> {
        let found = self.0.iter().filter_map(|word| find(text, word));
        let (start, end) = found.min()?;
        let lead = text[..start].char_indices().rev().nth(LEAD - 1);
        let from = lead.map_or(0, |(at, _)| at);
        let rest = text[end..].char_indices().nth(REST);
        let to = rest.map_or(text.len(), |(at, _)| end + at);
        let mut before = line(&text[from..start]);
        if from > 0 {
            before.insert(0, '…');
        }
        let mut after = line(&text[end..to]);
        if to < text.len() {
            after.push('…');
        }
        Some([before, text[start..end].to_owned(), after])
    }
}

/// Where `word`, in small letters, first is in `text`.
fn find(text: &str, word: &[char]) -> Option<(usize, usize)> {
    let first = *word.first()?;
    text.char_indices().find_map(|(start, c)| {
        // Most letters are not the first one: told without a look further.
        if c != first && c.to_lowercase().next() != Some(first) {
            return None;
        }
        let mut left = word;
        for (at, c) in text[start..].char_indices() {
            for small in c.to_lowercase() {
                left = left.strip_prefix(&[small])?;
                if left.is_empty() {
                    return Some((start, start + at + c.len_utf8()));
                }
            }
        }
        None
    })
}

/// `marks` of `text` as `ui.text` counts them: in characters, from 1, with
/// both ends in it.
fn letters(text: &str, marks: &[(usize, usize)]) -> Vec<[usize; 2]> {
    let (mut at, mut before) = (0, 0);
    let ends = marks.iter().map(|(start, end)| {
        before += text[at..*start].chars().count();
        let first = before + 1;
        before += text[*start..*end].chars().count();
        at = *end;
        [first, before]
    });
    ends.collect()
}

/// `text` with each run of spaces and line ends as one space.
fn line(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    for c in text.chars() {
        if !c.is_whitespace() {
            line.push(c);
        } else if !line.ends_with(' ') {
            line.push(' ');
        }
    }
    line
}

/// The page of `said` from the message `at`, or without one that with the
/// first of `words`, or the last: `{ messages = { { user, text, cut?, marks? } },
/// first, count }`. `first` counts from 0, and `marks` are as `ui.text` has them.
pub fn page(said: &[Said], words: &Words, at: Option<usize>) -> Value {
    let last = said.len().saturating_sub(PAGE);
    let first = at.unwrap_or_else(|| {
        let mut best: Option<(usize, usize)> = None;
        for (at, one) in said.iter().enumerate() {
            let found = words.within(&one.text).into_iter().filter(|is| *is).count();
            if found > best.map_or(0, |(most, _)| most) {
                best = Some((found, at));
                if found == words.len() {
                    break;
                }
            }
        }
        best.map_or(last, |(_, at)| at.saturating_sub(BEFORE))
    });
    let first = first.min(last);
    let messages: Vec<Value> = said[first..]
        .iter()
        .take(PAGE)
        .map(|one| {
            let text = &one.text[..one.text.floor_char_boundary(LONG)];
            let mut message = json!({ "user": one.user, "text": text });
            if text.len() < one.text.len() {
                message["cut"] = json!(true);
            }
            let mut marks = words.marks(text);
            if !marks.is_empty() {
                // Marked, it shows as plain text: the stars of bold words would
                // be there to read.
                if !one.user && text.contains("**") {
                    let plain = text.replace("**", "");
                    marks = words.marks(&plain);
                    message["text"] = json!(plain);
                }
                let text = message["text"].as_str().unwrap_or_default();
                message["marks"] = json!(letters(text, &marks));
            }
            message
        })
        .collect();
    json!({ "messages": messages, "first": first, "count": said.len() })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn chat(count: usize) -> Vec<Said> {
        (0..count)
            .map(|at| Said {
                user: at % 2 == 0,
                text: format!("message {at}."),
            })
            .collect()
    }

    #[test]
    fn a_page_is_the_last_the_one_asked_or_the_one_with_the_words() {
        let said = chat(100);
        let first = |words: &str, at| page(&said, &Words::new(words), at)["first"].clone();
        assert_eq!(first("", None), 60);
        assert_eq!(first("", Some(20)), 20);
        assert_eq!(first("", Some(99)), 60);
        assert_eq!(first("Message 31.", None), 29);
        assert_eq!(first("nowhere", None), 60);
        let whole = page(&chat(3), &Words::default(), None);
        assert_eq!(whole["messages"].as_array().unwrap().len(), 3);
        assert_eq!(whole["count"], 3);
        assert_eq!(page(&[], &Words::new("x"), Some(4))["count"], 0);
    }

    #[test]
    fn words_are_marked_as_they_are_written() {
        let said = [Said {
            user: true,
            text: "Où? ÉTÉ, été and Été.".to_owned(),
        }];
        let page = page(&said, &Words::new("été  AND été"), None);
        let text: Vec<char> = said[0].text.chars().collect();
        let marks: Vec<[usize; 2]> =
            serde_json::from_value(page["messages"][0]["marks"].clone()).unwrap();
        let marked = |mark: &[usize; 2]| -> String { text[mark[0] - 1..mark[1]].iter().collect() };
        let marked: Vec<String> = marks.iter().map(marked).collect();
        assert_eq!(marked, ["ÉTÉ", "été", "and", "Été"]);
    }

    #[test]
    fn a_marked_answer_has_no_stars_around_its_bold_words() {
        let one = |user| Said {
            user,
            text: "The **guard** and the handler".to_owned(),
        };
        let page = page(&[one(false), one(true)], &Words::new("handler"), None);
        let (answer, prompt) = (&page["messages"][0], &page["messages"][1]);
        assert_eq!(answer["text"], "The guard and the handler");
        assert_eq!(answer["marks"], json!([[19, 25]]));
        assert_eq!(prompt["marks"], json!([[23, 29]]));
    }

    #[test]
    fn a_long_message_is_cut_and_what_is_around_a_word_is_one_line() {
        let text = format!(
            "{}\nthe  Redirect\nloops {}",
            "é".repeat(4000),
            "x".repeat(300)
        );
        let words = Words::new("redirect");
        let [before, found, after] = words.around(&text).unwrap();
        assert!(before.starts_with('…') && before.ends_with("é the "));
        assert_eq!(found, "Redirect");
        assert!(after.starts_with(" loops x") && after.ends_with('…'));
        let said = [Said { user: false, text }];
        let page = page(&said, &words, None);
        assert_eq!(page["messages"][0]["cut"], true);
        assert_eq!(words.within("no such"), [false]);
        assert_eq!(words.around("no such"), None);
    }
}
