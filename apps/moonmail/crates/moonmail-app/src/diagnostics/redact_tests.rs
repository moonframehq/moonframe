use super::*;

#[test]
fn all_redactor_regexes_compile() {
    let p = Patterns::global();
    assert!(p.unix_home.is_some());
    assert!(p.win_home.is_some());
    assert!(p.mailto.is_some());
    assert!(p.file_url.is_some());
    assert!(p.remote_url.is_some());
    assert!(p.cookie_header.is_some());
    assert!(p.auth_header.is_some());
    assert!(p.auth_scheme.is_some());
    assert!(p.imap_login.is_some());
    assert!(p.kv_double_quoted.is_some());
    assert!(p.kv_single_quoted.is_some());
    assert!(p.kv_bare.is_some());
    assert!(p.jwt.is_some());
    assert!(p.known_token.is_some());
    assert!(p.quoted_email.is_some());
    assert!(p.email.is_some());
    assert!(p.uuid.is_some());
    assert!(p.opaque_token.is_some());
}

#[test]
fn strips_email_addresses_and_message_ids() {
    let r = Redactor::with_home("/Users/alice");
    let cases = [
        (
            "connected alice@example.com for sync",
            "alice@example.com",
            "[REDACTED_EMAIL]",
        ),
        (
            "From: \"Jane Doe\" <jane.doe+billing@sub.company.co.uk>",
            "jane.doe+billing@sub.company.co.uk",
            "[REDACTED_EMAIL]",
        ),
        (
            "Message-ID: <msg-99@mail.fastmail.com>",
            "msg-99@mail.fastmail.com",
            "[REDACTED_EMAIL]",
        ),
        (
            "local mailbox root@localhost failed",
            "root@localhost",
            "[REDACTED_EMAIL]",
        ),
        (
            "quoted \"john doe\"@example.org bounced",
            "\"john doe\"@example.org",
            "[REDACTED_EMAIL]",
        ),
        (
            "click mailto:support@example.org?subject=help",
            "support@example.org",
            "mailto:[REDACTED]",
        ),
    ];
    for (input, secret, expected_marker) in cases {
        let out = r.redact_line(input);
        assert!(!out.contains(secret), "leaked `{secret}` in `{out}`");
        assert!(
            out.contains(expected_marker),
            "expected `{expected_marker}` in `{out}`"
        );
    }
}

#[test]
fn strips_url_userinfo_path_and_query_while_keeping_host() {
    let r = Redactor::with_home("/Users/alice");

    let out = r.redact_line(
        "GET https://alice:s3cr3tPass@api.fastmail.com:443/jmap/api/u12345?access_token=xyz&foo=bar#sec failed",
    );
    assert!(
        out.contains("https://api.fastmail.com:443/[REDACTED]"),
        "{out}"
    );
    assert!(!out.contains("alice"), "{out}");
    assert!(!out.contains("s3cr3tPass"), "{out}");
    assert!(!out.contains("u12345"), "{out}");
    assert!(!out.contains("xyz"), "{out}");

    let imap = r.redact_line("dial imaps://bob@imap.example.org:993/INBOX");
    assert!(
        imap.contains("imaps://imap.example.org:993/[REDACTED]"),
        "{imap}"
    );
    assert!(!imap.contains("bob"), "{imap}");
    assert!(!imap.contains("INBOX"), "{imap}");

    let host_only = r.redact_line("connected https://mail.example.org:8443");
    assert_eq!(host_only, "connected https://mail.example.org:8443");

    let file_u = r.redact_line("reader loaded file:///Users/alice/Library/secret-msg.html");
    assert!(!file_u.contains("alice"), "{file_u}");
    assert!(!file_u.contains("secret-msg"), "{file_u}");
    assert!(file_u.contains("file://[REDACTED]"), "{file_u}");
}

#[test]
fn strips_bearer_tokens_passwords_mixed_quotes_and_prefixed_keys() {
    let r = Redactor::with_home("/Users/alice");
    let inputs = [
        (
            "Authorization: Bearer eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.sig123456",
            "eyJhbGciOiJSUzI1NiJ9",
        ),
        (
            "header Bearer my-live-oauth-token-value",
            "my-live-oauth-token-value",
        ),
        (
            "password=correct-horse-battery-staple user=1",
            "correct-horse-battery-staple",
        ),
        (
            r#"{"access_token": "ya29.a0AfH6SMB_secret_token_99999", "refresh_token": "1//0gRefreshSecretValue"}"#,
            "ya29.a0AfH6SMB",
        ),
        (
            "client_secret='super-secret-client-val'",
            "super-secret-client-val",
        ),
        ("X-Api-Key: fmu1-12345678-deadbeef9999", "fmu1-12345678"),
        ("Cookie: session=abc987654; csrf=111", "abc987654"),
        ("Cookie: theme=dark; sid=shortSession42", "shortSession42"),
        (r#"Cookie: sid="abc987"; csrf="tok99""#, "abc987"),
        (r#"Cookie: sid="abc987"; csrf="tok99""#, "tok99"),
        (
            r#"Set-Cookie: sid="a;b"; Expires=Wed, 21 Oct 2026 07:28:00 GMT; csrf="tok 99""#,
            "tok 99",
        ),
        (
            "Set-Cookie: sid=s1; Expires=Wed, 21 Oct 2026 07:28:00 GMT; csrf=tok99",
            "tok99",
        ),
        (
            "imap: AUTH PLAIN dXNlcgBwYXNzd29yZA==",
            "dXNlcgBwYXNzd29yZA==",
        ),
        ("imap: LOGIN alice@example.com hunter2!", "hunter2!"),
        (
            "token: sk-proj-abcdef1234567890abcdef",
            "sk-proj-abcdef1234567890abcdef",
        ),
        (
            "github token ghp_1234567890abcdefghijklmnop",
            "ghp_1234567890abcdefghijklmnop",
        ),
        // Mixed quotes inside quoted values.
        (r#"password="hunter'sword""#, "hunter"),
        (r#"{"password": "abc'def"}"#, "abc'def"),
        (r#"password='short"word'"#, "short"),
        (r#"secret="escaped\"quote'still-secret""#, "still-secret"),
        // Unquoted secret values containing embedded quotes.
        ("mail_password=pass'word123 user=1", "word123"),
        ("password: hunter'2 next=ok", "'2"),
        (r#"account_secret=pre"post done=1"#, "post"),
        // Prefixed snake_case, kebab-case, and camelCase secret keys.
        ("mail_password=hunter2", "hunter2"),
        (r#"imap_password="let's-keep-secret""#, "keep-secret"),
        (r#"smtp_pass="letmein""#, "letmein"),
        ("account-secret=topsecret99", "topsecret99"),
        (r#"oauth_refresh_token="ref-val-123""#, "ref-val-123"),
        (r#"mailPassword="camelSecret1""#, "camelSecret1"),
        (r#"imapSecret='camel"Secret2'"#, "Secret2"),
    ];
    for (input, secret) in inputs {
        let out = r.redact_line(input);
        assert!(!out.contains(secret), "leaked `{secret}` in `{out}`");
        assert_eq!(out, r.redact_line(&out), "not idempotent for `{input}`");
    }
    // Benign placeholders and unrelated words like `bypass` remain readable.
    assert_eq!(
        r.redact_line("Debug { password: None, token: null, bypass: \"ok\" }"),
        "Debug { password: None, token: null, bypass: \"ok\" }"
    );
}

#[test]
fn strips_opaque_32_plus_char_ids_and_uuids_without_breaking_normal_logs() {
    let r = Redactor::with_home("/Users/alice");

    let sha = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    let opaque = "M8f2k9A1z7Q4w0E6r3T5y2U8i1O9p4L6x";
    let uuid = "550e8400-e29b-41d4-a716-446655440000";
    let digits = "123456789012345678901234567890123456";

    for secret in [sha, opaque, uuid, digits] {
        let out = r.redact_line(&format!("sync item {secret} failed"));
        assert!(
            !out.contains(secret),
            "leaked opaque ID `{secret}` in `{out}`"
        );
        assert!(out.contains("[REDACTED_ID]"), "{out}");
    }

    // Normal diagnostic metadata (timestamps, Rust symbols, hex pointers, short IDs) stays intact.
    let normal = "2026-12-19T20:45:31.123456Z INFO moonmail::provider: account 3 synced 42 messages at 0x00007ff812345678 in recover_interrupted_sent_copies";
    assert_eq!(r.redact_line(normal), normal);
}

#[test]
fn strips_home_directory_prefixes_across_os_layouts() {
    let r = Redactor::with_home("/Users/alice");
    assert_eq!(
        r.redact_line("opened /Users/alice/Library/Application Support/moonmail/archive.sqlite3"),
        "opened ~/Library/Application Support/moonmail/archive.sqlite3"
    );
    // Sibling user directory is also redacted via generic Unix home pattern.
    assert_eq!(
        r.redact_line("checked /Users/alice_work/file.txt"),
        "checked ~/file.txt"
    );
    // Other Unix and Windows homes are redacted too.
    assert_eq!(
        r.redact_line("linux /home/bob/.local/state/moonmail/logs/moonmail.log"),
        "linux ~/.local/state/moonmail/logs/moonmail.log"
    );
    assert_eq!(
        r.redact_line(r"win C:\Users\carol\AppData\Local\Moonmail\logs\moonmail.log"),
        r"win ~\AppData\Local\Moonmail\logs\moonmail.log"
    );
    // Custom home dir outside /Users or /home.
    let custom = Redactor::with_home("/srv/custom-user");
    assert_eq!(
        custom.redact_line("db at /srv/custom-user/mail/archive.sqlite3"),
        "db at ~/mail/archive.sqlite3"
    );
}

#[test]
fn redact_line_flattens_newlines_and_redact_text_preserves_them() {
    let r = Redactor::with_home("/Users/alice");
    let multiline =
        "panic at /Users/alice/src/main.rs\nemail=alice@example.com\nBearer abcdef1234567890";
    let one_line = r.redact_line(multiline);
    assert!(!one_line.contains('\n'));
    assert!(!one_line.contains("alice"));
    assert!(!one_line.contains("abcdef1234567890"));

    let multi = r.redact_text(multiline);
    assert_eq!(multi.lines().count(), 3);
    assert!(!multi.contains("alice"));
    assert!(!multi.contains("abcdef1234567890"));
}

#[test]
fn redaction_is_idempotent() {
    let r = Redactor::with_home("/Users/alice");
    let sample = "2026-12-19T20:00:00Z WARN sync: /Users/alice/db https://alice:pw@imap.example.org/INBOX?token=abc alice@example.org Bearer secret12345678 id=a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6";
    let once = r.redact_line(sample);
    let twice = r.redact_line(&once);
    assert_eq!(once, twice);
}

#[test]
fn deterministic_fuzz_never_leaks_injected_secrets_or_panics() {
    // Simple deterministic LCG (no external RNG crate needed).
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            self.0
        }
        fn pick<'a>(&mut self, items: &'a [&'a str]) -> &'a str {
            items[(self.next() as usize) % items.len()]
        }
        fn alnum(&mut self, len: usize) -> String {
            const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
            let mut out = String::with_capacity(len);
            for i in 0..len {
                // Guarantee both letters and digits appear.
                if i == 0 {
                    out.push('a');
                } else if i == 1 {
                    out.push('9');
                } else {
                    out.push(CHARS[(self.next() as usize) % CHARS.len()] as char);
                }
            }
            out
        }
    }

    let mut rng = Rng(0x5EED_CAFE_1234_5678);
    let wrappers = [
        " ", "\t", "\"", "'", "(", "<", "[", "{", ",", ";", "|", "\n",
    ];
    let r = Redactor::with_home("/Users/fuzzperson");

    for i in 0..300 {
        let user = format!("fuzzuser{i}");
        let email = format!("{user}+tag{}@mail-host-{}.example.org", i % 7, i % 13);
        let pass = format!("Pw{}", rng.alnum(14));
        let mixed_pass = format!("Mk'{}", rng.alnum(10));
        let token = rng.alnum(36);
        let path_part = format!("secret-folder-{i}");
        let url = format!("https://{user}:{pass}@imap.example.org:993/{path_part}?k={token}");
        let home_file = format!("/Users/fuzzperson/Documents/private-{i}.eml");
        let w1 = rng.pick(&wrappers);
        let w2 = rng.pick(&wrappers);

        let line = format!(
            "case={i}{w1}mail={email}{w2}url={url}{w1}imap_password=\"{mixed_pass}\" password=\"{pass}\" Bearer {token} path={home_file}"
        );
        let out = r.redact_text(&line);

        assert!(!out.contains(&email), "case {i} leaked email in `{out}`");
        assert!(!out.contains(&pass), "case {i} leaked password in `{out}`");
        assert!(
            !out.contains(&mixed_pass),
            "case {i} leaked mixed-quote password in `{out}`"
        );
        assert!(!out.contains(&token), "case {i} leaked token in `{out}`");
        assert!(
            !out.contains(&path_part),
            "case {i} leaked url path in `{out}`"
        );
        assert!(
            !out.contains("fuzzperson"),
            "case {i} leaked home user in `{out}`"
        );
        assert!(
            out.contains("https://imap.example.org:993/[REDACTED]"),
            "case {i} dropped host in `{out}`"
        );
        // Idempotent under randomized inputs.
        assert_eq!(out, r.redact_text(&out));
    }
}
