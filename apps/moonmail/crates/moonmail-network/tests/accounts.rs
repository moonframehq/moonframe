use moonmail_network::Account;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

#[test]
fn provider_presets_and_legacy_accounts_keep_explicit_transport_semantics() -> Result {
    use moonmail_network::{Provider, SentCopy, TlsMode};
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("account.json"), br#"{"email":"old@example.org","imap_host":"imap.fastmail.com","imap_port":993,"smtp_host":"smtp.fastmail.com","smtp_port":465}"#)?;
    let legacy = Account::load(dir.path())?.ok_or("missing legacy account")?;
    assert_eq!(legacy.provider, Provider::Fastmail);
    assert_eq!(legacy.imap_tls, TlsMode::Implicit);
    assert_eq!(legacy.smtp_login(), legacy.email);
    assert_eq!(legacy.sent_copy, SentCopy::Server);
    for provider in [
        Provider::Fastmail,
        Provider::Google,
        Provider::Microsoft,
        Provider::Icloud,
        Provider::Yahoo,
        Provider::Aol,
    ] {
        let account = Account::preset(provider, "custom@example.org")?;
        account.validate()?;
        account.save(dir.path())?;
        assert_eq!(
            Account::load_for(dir.path(), &account.email)?
                .ok_or("missing")?
                .provider,
            provider
        );
    }
    let gmail = Account::preset(Provider::Google, "me@gmail.com")?;
    assert_eq!(gmail.smtp_host, "smtp.gmail.com");
    assert_eq!(gmail.sent_copy, SentCopy::Server);
    assert_eq!(
        Account::preset(Provider::Microsoft, "me@Outlook.com")?.smtp_host,
        "smtp-mail.outlook.com"
    );
    assert_eq!(
        Account::preset(Provider::Microsoft, "me@company.example")?.smtp_host,
        "smtp.office365.com"
    );
    let icloud = Account::preset(Provider::Icloud, "me@icloud.com")?;
    assert_eq!(
        (icloud.smtp_port, icloud.smtp_tls),
        (587, TlsMode::Starttls)
    );
    assert_eq!(icloud.sent_copy, SentCopy::Append);
    let mut custom = Account::preset(Provider::Other, "me@example.org")?;
    assert!(custom.validate().is_err());
    custom.imap_host = "mail.example.org".into();
    custom.smtp_host = "relay.example.org".into();
    custom.imap_username = "mailbox-login".into();
    custom.smtp_username = "submission-login".into();
    custom.validate()?;
    assert_eq!(custom.imap_login(), "mailbox-login");
    assert_eq!(custom.smtp_login(), "submission-login");
    custom.imap_host = "https://mail.example.org:993".into();
    assert!(custom.validate().is_err());
    assert!(serde_json::from_value::<Account>(serde_json::json!({"email":"me@example.org","imap_host":"mail.example.org","imap_port":143,"imap_tls":"plaintext","smtp_host":"mail.example.org","smtp_port":25})).is_err());
    Ok(())
}

#[test]
fn legacy_registry_migrates_on_write_and_keeps_registration_order() -> Result {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    assert!(Account::load(root)?.is_none());
    let mut first = Account::fastmail("first@example.org")?;
    let second = Account::fastmail("second@example.org")?;
    let legacy = serde_json::to_vec(&first)?;
    std::fs::write(root.join("account.json"), &legacy)?;
    assert_eq!(
        Account::load(root)?.ok_or("missing legacy")?.email,
        first.email
    );
    assert_eq!(std::fs::read(root.join("account.json"))?, legacy);
    second.save(root)?;
    first.smtp_host = "smtp.example.org".into();
    first.save(root)?;
    let accounts = Account::load_all(root)?;
    assert_eq!(accounts.len(), 2);
    assert_eq!(accounts[0].email, first.email);
    assert_eq!(accounts[0].smtp_host, first.smtp_host);
    assert_eq!(accounts[1].email, second.email);
    assert!(Account::load_for(root, "missing@example.org")?.is_none());
    assert!(Account::load_for(root, "")?.is_none());
    assert_eq!(
        Account::load_for(root, &second.email)?
            .ok_or("missing second")?
            .email,
        second.email
    );
    Account::remove(root, &first.email)?;
    assert_eq!(
        Account::load(root)?.ok_or("missing default")?.email,
        second.email
    );
    assert!(Account::load_for(root, &first.email)?.is_none());
    Account::remove(root, &second.email)?;
    assert!(Account::load_all(root)?.is_empty());
    Ok(())
}

#[test]
fn rejected_registry_updates_preserve_the_previous_file() -> Result {
    let dir = tempfile::tempdir()?;
    for index in 0..2 {
        Account::fastmail(&format!("account{index}@example.org"))?.save(dir.path())?;
    }
    let path = dir.path().join("account.json");
    let before = std::fs::read(&path)?;
    let mut invalid = Account::fastmail("account0@example.org")?;
    invalid.email = "invalid\r\naddress".into();
    assert!(invalid.save(dir.path()).is_err());
    assert_eq!(std::fs::read(&path)?, before);
    Ok(())
}

#[test]
fn the_registry_has_no_account_limit() -> Result {
    let dir = tempfile::tempdir()?;
    let emails: Vec<_> = (0..100)
        .map(|index| format!("account{index}@example.org"))
        .collect();
    for email in &emails {
        Account::fastmail(email)?.save(dir.path())?;
    }
    // Saving a connected account again updates it in place.
    Account::fastmail(&emails[0])?.save(dir.path())?;
    let saved: Vec<_> = Account::load_all(dir.path())?
        .into_iter()
        .map(|account| account.email)
        .collect();
    assert_eq!(saved, emails);
    Ok(())
}

#[test]
fn malformed_or_duplicate_registry_is_never_silently_overwritten() -> Result {
    let dir = tempfile::tempdir()?;
    let account = Account::fastmail("you@example.org")?;
    for bytes in [
        b"{broken".to_vec(),
        serde_json::to_vec(&serde_json::json!({"accounts":[account, account]}))?,
    ] {
        let path = dir.path().join("account.json");
        std::fs::write(&path, &bytes)?;
        assert!(Account::load_all(dir.path()).is_err());
        assert!(account.save(dir.path()).is_err());
        assert!(Account::remove(dir.path(), &account.email).is_err());
        assert_eq!(std::fs::read(&path)?, bytes);
    }
    Ok(())
}

#[test]
fn generic_jmap_accounts_need_a_session_url_and_round_trip_through_the_registry() -> Result {
    use moonmail_network::{JmapAuth, Provider, Transport};
    let dir = tempfile::tempdir()?;
    let mut account = Account::preset(Provider::Other, "me@example.org")?;
    account.transport = Transport::Jmap;
    // No IMAP or SMTP hosts are needed, but the session URL is.
    assert!(account.validate().is_err());
    account.jmap_url = "mail.example.org".into();
    assert!(account.validate().is_err(), "unnormalized input is stored");
    account.jmap_url = moonmail_network::jmap_session_url("mail.example.org")?;
    account.validate()?;
    assert_eq!(account.jmap_login(), "me@example.org");
    account.jmap_auth = JmapAuth::Basic;
    account.jmap_username = "mailbox-login".into();
    assert_eq!(account.jmap_login(), "mailbox-login");
    account.save(dir.path())?;
    let saved = Account::load_for(dir.path(), &account.email)?.ok_or("missing")?;
    assert_eq!(saved, account);
    assert_eq!(
        saved.jmap_session(),
        "https://mail.example.org/.well-known/jmap"
    );
    // The JSON a person writes for `moonmail connect` reads the same way.
    let written: Account = serde_json::from_str(
        r#"{"email":"me@example.org","provider":"other","transport":"jmap",
            "jmap_url":"https://mail.example.org/.well-known/jmap","jmap_auth":"basic",
            "jmap_username":"mailbox-login"}"#,
    )?;
    written.validate()?;
    for url in [
        "http://mail.example.org/jmap",
        "https://user:secret@mail.example.org/jmap",
    ] {
        account.jmap_url = url.into();
        assert!(account.validate().is_err(), "{url}");
    }
    // Fastmail keeps its fixed session; other presets have no JMAP.
    let mut fastmail = Account::fastmail("me@fastmail.com")?;
    fastmail.transport = Transport::Jmap;
    fastmail.validate()?;
    fastmail.jmap_url = "https://evil.example/.well-known/jmap".into();
    assert!(fastmail.validate().is_err());
    let mut google = Account::preset(Provider::Google, "me@gmail.com")?;
    google.transport = Transport::Jmap;
    assert!(google.validate().is_err());
    // IMAP accounts serialize without JMAP fields and reject stray ones.
    let mut imap = Account::preset(Provider::Other, "me@example.org")?;
    imap.imap_host = "imap.example.org".into();
    imap.smtp_host = "smtp.example.org".into();
    assert!(!serde_json::to_string(&imap)?.contains("jmap"));
    imap.jmap_url = "https://mail.example.org/.well-known/jmap".into();
    assert!(imap.validate().is_err());
    Ok(())
}
#[test]
fn gmail_rest_accounts_validate_and_preserve_backward_compatible_serde() -> Result {
    use moonmail_network::{Provider, SentCopy, Transport};
    let dir = tempfile::tempdir()?;
    let mut account = Account::preset(Provider::Google, "me@gmail.com")?;
    account.transport = Transport::GmailRest;
    account.sync_window_days = Some(30);
    account.validate()?;
    account.save(dir.path())?;
    let loaded = Account::load_for(dir.path(), "me@gmail.com")?.ok_or("missing")?;
    assert_eq!(loaded, account);
    assert_eq!(loaded.transport, Transport::GmailRest);
    assert_eq!(loaded.sync_window_days, Some(30));

    // Minimal JSON deserialization without IMAP/SMTP hosts succeeds for Gmail REST.
    let minimal: Account = serde_json::from_str(
        r#"{"email":"me@gmail.com","provider":"google","transport":"gmail_rest"}"#,
    )?;
    minimal.validate()?;
    assert_eq!(minimal.transport, Transport::GmailRest);
    assert_eq!(minimal.sent_copy, SentCopy::Server);

    // Non-Google providers, Append sent_copy, and stray JMAP fields are rejected.
    let mut fastmail = Account::fastmail("me@fastmail.com")?;
    fastmail.transport = Transport::GmailRest;
    assert!(fastmail.validate().is_err());

    let mut bad_sent = account.clone();
    bad_sent.sent_copy = SentCopy::Append;
    assert!(bad_sent.validate().is_err());

    let mut stray_jmap = account.clone();
    stray_jmap.jmap_url = "https://mail.example.org/.well-known/jmap".into();
    assert!(stray_jmap.validate().is_err());
    Ok(())
}

#[test]
fn graph_transport_validates_and_preserves_backward_compatible_serde() -> Result {
    use moonmail_network::{Provider, SentCopy, Transport};
    let dir = tempfile::tempdir()?;
    // Legacy account JSON without a `transport` field continues to deserialize as IMAP.
    let legacy: Account = serde_json::from_str(
        r#"{"email":"legacy@outlook.com","provider":"microsoft","imap_host":"outlook.office365.com","imap_port":993,"smtp_host":"smtp-mail.outlook.com","smtp_port":587}"#,
    )?;
    assert_eq!(legacy.transport, Transport::Imap);
    legacy.validate()?;

    // Native Microsoft Graph account round-trips cleanly without needing IMAP/SMTP hosts.
    let graph: Account = serde_json::from_str(
        r#"{"email":"me@contoso.test","provider":"microsoft","transport":"graph"}"#,
    )?;
    assert_eq!(graph.transport, Transport::Graph);
    graph.validate()?;
    graph.save(dir.path())?;
    let loaded = Account::load_for(dir.path(), "me@contoso.test")?.ok_or("missing graph")?;
    assert_eq!(loaded.transport, Transport::Graph);

    // Preset for Microsoft defaults to Graph + SentCopy::Server.
    let preset = Account::preset(Provider::Microsoft, "me@outlook.com")?;
    assert_eq!(preset.transport, Transport::Graph);
    assert_eq!(preset.sent_copy, SentCopy::Server);

    // Non-Microsoft providers reject Transport::Graph.
    let mut fastmail = Account::fastmail("me@fastmail.com")?;
    fastmail.transport = Transport::Graph;
    assert!(fastmail.validate().is_err());
    Ok(())
}
