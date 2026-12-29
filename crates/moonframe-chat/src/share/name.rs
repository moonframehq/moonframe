//! An editable sender suggestion for the local user's copy of a chat.

pub(crate) fn suggestion() -> Option<String> {
    #[cfg(unix)]
    if let Ok(Some(account)) = nix::unistd::User::from_uid(nix::unistd::Uid::current())
        && let Some(name) = account_name(account.gecos.to_str().ok(), &account.name)
    {
        return Some(name);
    }
    ["USER", "LOGNAME", "USERNAME"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .find_map(|value| usable(&value))
}

// Only the first GECOS field is a name. The rest can include office
// locations and phone numbers.
#[cfg(any(unix, test))]
fn account_name(gecos: Option<&str>, login: &str) -> Option<String> {
    gecos
        .and_then(|value| value.split(',').next())
        .and_then(usable)
        .or_else(|| usable(login))
}

fn usable(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty()
        || value == "&"
        || value.contains(['@', '/', '\\'])
        || value.chars().any(char::is_control)
    {
        return None;
    }
    Some(value.to_owned())
}

#[cfg(test)]
mod tests {
    use crate::share::name::{account_name, usable};

    #[test]
    fn only_the_display_name_or_login_is_suggested() {
        assert_eq!(
            account_name(Some("Ana Lee,Office,1234"), "ana").as_deref(),
            Some("Ana Lee")
        );
        for gecos in [
            None,
            Some(",Office,1234"),
            Some("ana@example.org"),
            Some("&"),
        ] {
            assert_eq!(account_name(gecos, "ana").as_deref(), Some("ana"));
        }
        assert!(account_name(None, " ").is_none());
    }

    #[test]
    fn names_preserve_spelling_and_skip_empty_or_private_values() {
        assert_eq!(usable("  Zoë García  ").as_deref(), Some("Zoë García"));
        assert_eq!(usable("zoe.g").as_deref(), Some("zoe.g"));
        for value in ["", "  ", "&", "name@example.org", "/Users/name", "a\nb"] {
            assert!(usable(value).is_none());
        }
    }
}
