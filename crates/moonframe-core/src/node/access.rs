//! What a clickable element is called for a screen reader (VoiceOver) or an
//! automated check: its `accessibility_label`, else what it shows or says
//! under the pointer.

use super::{Button, Item, Node, Stack};

/// Longest name kept from the words inside a stack, in characters.
const MAX_WORDS: usize = 200;

impl Button {
    /// Its `accessibility_label`, else its label, else its tooltip, else
    /// its icon's name: an icon-only button is still named.
    pub fn accessible_name(&self) -> String {
        self.extras
            .accessibility_label
            .clone()
            .or_else(|| (!self.label.is_empty()).then(|| self.label.clone()))
            .or_else(|| self.extras.tooltip.clone())
            .or_else(|| self.icon.as_ref().map(|icon| icon.name().to_owned()))
            .unwrap_or_default()
    }
}

impl Item {
    /// Its `accessibility_label`, else its label.
    pub fn accessible_name(&self) -> String {
        self.extras
            .accessibility_label
            .clone()
            .unwrap_or_else(|| self.label.clone())
    }
}

impl Stack {
    /// Whether a click on it does something of its own: sends a message,
    /// runs a command or copies text.
    pub fn clickable(&self) -> bool {
        self.action.is_some() || self.extras.copy.is_some()
    }

    /// Its `accessibility_label`, else its tooltip, else the words shown
    /// inside it.
    pub fn accessible_name(&self) -> String {
        self.extras
            .accessibility_label
            .clone()
            .or_else(|| self.extras.tooltip.clone())
            .unwrap_or_else(|| words(&self.children))
    }
}

/// The text, badges and labels inside `nodes`, joined, through nested
/// stacks; components and mounted mods drawn inside are not read.
fn words(nodes: &[Node]) -> String {
    fn gather(nodes: &[Node], words: &mut String) {
        for node in nodes {
            if words.len() >= MAX_WORDS * 4 {
                return;
            }
            let word = match node {
                Node::Text(text) => text.text.as_str(),
                Node::Badge(badge) => badge.text.as_str(),
                Node::Button(button) => button.label.as_str(),
                Node::Item(item) => item.label.as_str(),
                Node::Stack(stack) => {
                    gather(&stack.children, words);
                    continue;
                },
                _ => continue,
            };
            let word = word.trim();
            if !word.is_empty() {
                if !words.is_empty() {
                    words.push(' ');
                }
                words.push_str(word);
            }
        }
    }
    let mut joined = String::new();
    gather(nodes, &mut joined);
    match joined.char_indices().nth(MAX_WORDS) {
        Some((end, _)) => format!("{}…", &joined[..end]),
        None => joined,
    }
}
