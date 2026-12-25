//! A chat to read: a page of what was said in it, with the words looked for
//! marked. The `chat` provider answers so for the app's own chats and `past`
//! for those of other apps, so one view draws both.

use {
    serde_json::{Value, json},
    std::borrow::Cow,
};

/// The messages of a page.
const PAGE: usize = 40;
/// How many of a page's come before the first with the words looked for.
const BEFORE: usize = 2;
/// The most of one message that is shown, in bytes.
const LONG: usize = 6000;
/// The most words looked for, and the most marked in one message.
const MAX_WORDS: usize = 12;
const MAX_MARKS: usize = 20;
/// The most letters of a search that are read.
const MAX_SEARCH: usize = 200;
/// How much of a long message is shown on each side of a word past its cut,
/// in bytes. With [`LONG`], and this for each of [`MAX_WORDS`] apart from the
/// others, a message stays under the 16 KB one `ui.text` holds.
const ASIDE: usize = 300;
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
        // Whoever asks may send any text, and each letter costs a look.
        let end = text.char_indices().nth(MAX_SEARCH);
        let text = end.map_or(text, |(end, _)| &text[..end]);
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

    /// Where the words are in `text`, `[from, to)` in bytes, in order. Each
    /// word there is marked at least once, however often another is.
    fn marks(&self, text: &str) -> Vec<(usize, usize)> {
        let mut found: Vec<(usize, (usize, usize))> = Vec::new();
        for word in &self.0 {
            let mut from = 0;
            for nth in 0..MAX_MARKS {
                let Some((start, end)) = find(&text[from..], word) else {
                    break;
                };
                found.push((nth, (from + start, from + end)));
                from += end;
            }
        }
        found.sort_unstable();
        found.truncate(MAX_MARKS);
        let mut marks: Vec<(usize, usize)> = found.into_iter().map(|(_, mark)| mark).collect();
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
        marks
    }

    /// What is shown of `text`: all of it, or when it is long its start, and
    /// what is around each word first said after that. And whether its end is
    /// left out.
    fn excerpt<'a>(&self, text: &'a str) -> (Cow<'a, str>, bool) {
        let start = text.floor_char_boundary(LONG);
        if start == text.len() {
            return (Cow::Borrowed(text), false);
        }
        let mut parts = vec![(0, start)];
        let past = self.0.iter().filter_map(|word| find(text, word));
        parts.extend(past.filter(|(_, to)| *to > start).map(|(from, to)| {
            (
                text.floor_char_boundary(from.saturating_sub(ASIDE)),
                text.ceil_char_boundary(to + ASIDE),
            )
        }));
        parts.sort_unstable();
        let mut shown = String::new();
        let mut last = 0;
        for (from, to) in parts {
            if from > last {
                shown.push_str("\n\n…\n\n");
            }
            if to > last {
                shown.push_str(&text[from.max(last)..to]);
                last = to;
            }
        }
        (Cow::Owned(shown), last < text.len())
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
            let (text, cut) = words.excerpt(&one.text);
            let mut message = json!({ "user": one.user, "text": text });
            if cut {
                message["cut"] = json!(true);
            }
            let mut marks = words.marks(&text);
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
        let cut = |words: &Words| page(&said, words, None)["messages"][0]["cut"].clone();
        assert_eq!(cut(&Words::new("no such")), true);
        // Up to its end, which is near the word.
        assert_eq!(cut(&words), Value::Null);
        assert_eq!(words.within("no such"), [false]);
        assert_eq!(words.around("no such"), None);
    }

    /// What `page` marks in its first message.
    fn marked(page: &Value) -> Vec<String> {
        let message = &page["messages"][0];
        let text: Vec<char> = message["text"].as_str().unwrap().chars().collect();
        let marks: Vec<[usize; 2]> = serde_json::from_value(message["marks"].clone()).unwrap();
        let of = |[from, to]: &[usize; 2]| text[from - 1..*to].iter().collect();
        marks.iter().map(of).collect()
    }

    #[test]
    fn words_past_the_cut_of_a_long_message_are_shown_and_marked() {
        let filler = "é log line\n".repeat(2000);
        let text = format!("start\n{filler}the Redirect loops\n{filler}a Guard\n{filler}");
        for user in [true, false] {
            let said = [Said {
                user,
                text: text.clone(),
            }];
            let page = page(&said, &Words::new("redirect guard"), None);
            let shown = page["messages"][0]["text"].as_str().unwrap();
            assert!(shown.starts_with("start\n") && shown.len() < LONG + 5 * ASIDE);
            assert_eq!(shown.matches("\n\n…\n\n").count(), 2);
            assert_eq!(page["messages"][0]["cut"], true);
            assert_eq!(marked(&page), ["Redirect", "Guard"]);
        }
        // One across the cut, or just after it, goes on from there.
        for before in LONG - 4..LONG + 4 {
            let text = format!("{}redirect", "x".repeat(before));
            let said = [Said { user: true, text }];
            let page = page(&said, &Words::new("redirect"), None);
            assert_eq!(page["messages"][0]["text"], said[0].text);
            assert_eq!(page["messages"][0]["cut"], Value::Null);
        }
    }

    #[test]
    fn the_most_that_is_shown_of_a_message_fits_one_text() {
        // As many words as are read, as long as they may be, all far apart.
        let words: Vec<String> = ('a'..='l')
            .map(|c| format!("{c}{}", "\u{20000}".repeat(14)))
            .collect();
        let gap = "\u{20001}".repeat(2000);
        let text = format!("{gap}{}{gap}", words.join(&gap));
        let search = Words::new(&words.join(" "));
        assert_eq!(search.len(), MAX_WORDS);
        let said = [Said { user: true, text }];
        let page = page(&said, &search, None);
        assert_eq!(marked(&page), words);
        // The reader ends a cut one with " …".
        let shown = format!("{} …", page["messages"][0]["text"].as_str().unwrap());
        assert!(shown.len() < 16 * 1024, "{}", shown.len());
        assert!(shown.len() > LONG + MAX_WORDS * 2 * ASIDE);
    }

    #[test]
    fn a_word_said_often_leaves_a_mark_for_each_other() {
        let text = format!("{}guard", "the ".repeat(100));
        let said = [Said { user: true, text }];
        let marked = marked(&page(&said, &Words::new("the guard"), None));
        assert_eq!(marked.len(), MAX_MARKS);
        assert_eq!(marked.last().unwrap(), "guard");
    }

    #[test]
    fn only_the_start_of_a_huge_search_is_read() {
        let words = Words::new(&"é".repeat(1_000_000));
        assert_eq!(words.each().next().unwrap().chars().count(), MAX_SEARCH);
        let words = Words::new(&"a b c d e f g h i j k l m n ".repeat(100_000));
        assert_eq!(words.len(), MAX_WORDS);
    }
}
