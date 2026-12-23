//! What goes before a prompt while Auto is on (the chat provider's Auto,
//! which sends an agent's first suggestion by itself): words that tell the
//! agent so, left out of the view, and by which a prompt Auto sent is told
//! from one the user wrote.

const TOLD: &str = "<app-auto>\n";
const SENT: &str = "<app-auto sent=\"yes\">\n";
const CLOSE: &str = "\n</app-auto>\n\n";

const RULES: &str = "The user turned on Auto: when your turn ends, the app sends the first `::next` line of your reply as their next message, and they may not have read it. So give first the next step of what they asked for that you can do on your own. When what they asked for is done, or what comes next is theirs to decide (choosing between options, or merging, publishing, sending, buying or deleting something), write no `::next` line and tell them: Auto then waits for them.";
const BY_AUTO: &str = "Auto sent this message, the first one you suggested. The user did not write or approve it, so it allows nothing they had not already asked for.";

/// Who sent a prompt that went out while Auto was on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sender {
    User,
    Auto,
}

/// `prompt` with what the agent hears about Auto before it.
pub fn tell(sender: Sender, prompt: &str) -> String {
    match sender {
        Sender::User => format!("{TOLD}{RULES}{CLOSE}{prompt}"),
        Sender::Auto => format!("{SENT}{BY_AUTO} {RULES}{CLOSE}{prompt}"),
    }
}

/// Who sent `text`, when Auto was on, and `text` without the words about it.
pub fn told(text: &str) -> (Option<Sender>, &str) {
    [(SENT, Sender::Auto), (TOLD, Sender::User)]
        .into_iter()
        .find_map(|(open, sender)| {
            let (_, prompt) = text.strip_prefix(open)?.split_once(CLOSE)?;
            Some((Some(sender), prompt))
        })
        .unwrap_or((None, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_reads_back_with_its_sender_and_context() {
        let framed = crate::frame("Reading a map", "Add stops");
        for sender in [Sender::User, Sender::Auto] {
            let text = tell(sender, &framed);
            assert_eq!(told(&text), (Some(sender), framed.as_str()));
            assert_eq!(crate::unframe(&text), (Some("Reading a map"), "Add stops"));
        }
        assert_eq!(told("Add stops"), (None, "Add stops"));
    }
}
