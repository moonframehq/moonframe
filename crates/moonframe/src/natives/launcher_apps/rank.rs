//! Precompute the lowercase name and initials once per discovery. Scores in
//! separate bands let recency break ties without displacing an exact hit.

#[derive(Debug)]
pub(super) struct Name {
    text: String,
    initials: String,
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
}

impl Name {
    pub(super) fn new(title: &str) -> Self {
        let text = title.to_lowercase();
        let initials = words(&text).filter_map(|s| s.chars().next()).collect();
        Self { text, initials }
    }

    pub(super) fn score(&self, query: &str) -> Option<usize> {
        let name = &self.text;
        let length = name.len().min(99);
        if query.is_empty() {
            return Some(0);
        }
        if name == query {
            return Some(1000);
        }
        if name.starts_with(query) {
            return Some(900 - length);
        }
        if words(name).any(|word| word.starts_with(query)) {
            return Some(800 - length);
        }
        if self.initials.starts_with(query) {
            return Some(700 - length);
        }
        if query.contains(' ')
            && query
                .split_whitespace()
                .all(|q| words(name).any(|w| w.starts_with(q)))
        {
            return Some(600 - length);
        }
        if name.contains(query) {
            return Some(500 - length);
        }
        let mut left = name.chars();
        let mut gaps = 0;
        for wanted in query.chars().filter(|c| !c.is_whitespace()) {
            gaps += left.position(|c| c == wanted)?;
        }
        Some(300 - gaps.min(299))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranks_names_before_fuzzy_matches() {
        let code = Name::new("Visual Studio Code");
        for query in ["vsc", "code vis", "sdc", "vis", "udio"] {
            assert!(code.score(query).is_some(), "{query}");
        }
        assert!(Name::new("Code").score("code") > code.score("code"));
        assert!(code.score("code") > Name::new("Xcode").score("code"));
        assert!(code.score("vsc") > Name::new("Voicescape").score("vsc"));
        assert!(code.score("zoo").is_none());
        assert!(Name::new("Éditeur").score("édit").is_some());
    }
}
