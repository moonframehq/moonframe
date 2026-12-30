//! Text Simple can forward to the read-only browser viewer.
use herdr_chat_protocol::sharing::admission::VIEWER_PATH;

/// Both short and long invitations put the credential after /share/[card]#.
/// Remove even a partial fragment on each streaming snapshot.
pub(super) fn public(input: String) -> String {
    if !input.contains(VIEWER_PATH) {
        return input;
    }
    let mut text = input.as_str();
    let mut out = String::with_capacity(text.len());
    while let Some((before, rest)) = text.split_once(VIEWER_PATH) {
        out.push_str(before);
        out.push_str(VIEWER_PATH);
        text = rest;
        let card = rest.trim_start_matches(base64url);
        if let Some(fragment) = card.strip_prefix('#') {
            out.push_str("[redacted]");
            text = fragment.trim_start_matches(|c| base64url(c) || c == '.');
        }
    }
    out.push_str(text);
    out
}

fn base64url(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}

/// The browser mounts this language automatically, including mixed-case
/// tags on tilde fences. Keep the code readable under an inert language.
pub(super) fn agent(text: String) -> String {
    let body = public(text);
    if !body.contains("```") && !body.contains("~~~") {
        return body;
    }
    const TAG: &str = "sheprd-luau";
    let mut out = String::with_capacity(body.len());
    let mut rest = body.as_str();
    while let Some(at) = rest.find(['`', '~']) {
        let (prefix, after) = rest.split_at(at + 1);
        out.push_str(prefix);
        if !out.ends_with("```") && !out.ends_with("~~~") {
            rest = after;
            continue;
        }
        let space = |c: char| c.is_whitespace() || c == '\u{feff}';
        let tag = after.trim_start_matches(|c| c != '\n' && space(c));
        if let Some((language, suffix)) = tag.split_at_checked(TAG.len())
            && language.eq_ignore_ascii_case(TAG)
            && (suffix.is_empty() || suffix.starts_with(space))
        {
            out.push_str(&after[..after.len() - tag.len()]);
            out.push_str("luau");
            rest = suffix;
        } else {
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use crate::text::{agent, public};

    #[test]
    fn credentials_never_appear_in_streamed_invitation_fragments() {
        for link in [
            "https://relay.test/share/#",
            "https://relay.test/share/a_B-9#",
        ] {
            let secret = "example-credential_123.more";
            for end in 1..=secret.len() {
                let prefix = format!("{link}{}", &secret[..end]);
                assert_eq!(
                    public(prefix.clone()),
                    "https://relay.test/share/[redacted]"
                );
                assert_eq!(agent(prefix.clone()), public(prefix));
            }
        }
        assert_eq!(
            public("/share/file and /share/#abc, /share/id#xyz!".into()),
            "/share/file and /share/[redacted], /share/[redacted]!"
        );
    }

    #[test]
    fn viewer_components_are_code_even_with_attributes_or_tildes() {
        for fence in ["```", "~~~~"] {
            let body = format!("{fence} \u{feff}ShEpRd-LuAu title\nreturn 1\n{fence}");
            assert_eq!(agent(body.clone()), body.replace("ShEpRd-LuAu", "luau"));
        }
        for plain in [
            "`sheprd-luau`\n```rust\nlet x = 1;\n```",
            "```sheprd-luau-helper\nsheprd-luau\n```",
            "~~~\nsheprd-luau\n~~~",
        ] {
            assert_eq!(agent(plain.into()), plain);
        }
    }
}
