//! The language the app's words are shown in, and choosing another.

use super::*;

impl Workspace {
    /// The language the app's words are shown in, as a BCP 47 tag.
    pub fn locale(&self) -> String {
        self.words.locale()
    }

    /// Shows the app in the first of `tags` (BCP 47, most preferred first)
    /// it has words in, reloading when that changes the list. Tags that do
    /// not parse are skipped; none left means the system's languages.
    pub fn set_languages(&mut self, tags: &[&str]) {
        let mut languages: Vec<unic_langid::LanguageIdentifier> =
            tags.iter().filter_map(|tag| tag.parse().ok()).collect();
        if languages.is_empty() {
            languages = crate::words::requested();
        }
        if languages != self.languages {
            self.languages = languages;
            self.reload();
        }
    }
}
