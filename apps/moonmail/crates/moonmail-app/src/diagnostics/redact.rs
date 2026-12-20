//! Automatic PII and secret redaction applied to every log line, crash report,
//! hang report, and bug-report bundle.
//!
//! Strips:
//! - Home directory prefixes (`~`) for the active user and standard OS home layouts
//! - Email addresses (including `mailto:` and angle-bracketed addresses)
//! - URL userinfo, paths, queries, and fragments while keeping remote `scheme://host[:port]`
//! - Bearer / Basic / SASL / OAuth credentials and secret key-value pairs
//!   (including snake_case/kebab-case/camelCase prefixed keys and mixed quotes)
//! - Known provider token prefixes and JWTs
//! - Long opaque 32+ character IDs (mixed alphanumeric/base64 or 32+ digit identifiers)

use {
    regex::{Captures, Regex},
    std::{borrow::Cow, sync::OnceLock},
};

const REDACTED: &str = "[REDACTED]";
const REDACTED_EMAIL: &str = "[REDACTED_EMAIL]";
const REDACTED_TOKEN: &str = "[REDACTED_TOKEN]";
const REDACTED_ID: &str = "[REDACTED_ID]";

// Matches standalone or snake/kebab-prefixed secret key names (e.g. `password`,
// `mail_password`, `imap-pass`, `account_secret`, `oauth_access_token`) as well
// as camelCase prefixed keys (`mailPassword`, `imapSecret`, `authToken`, `apiKey`),
// without falsely matching ordinary words like `bypass` or `compass`.
const SECRET_KEY_PATTERN: &str = r"(?:\b(?:[A-Za-z0-9_-]*[_-])?(?:(?i:client[_-]?secret|access[_-]?token|refresh[_-]?token|id[_-]?token|auth[_-]?token|session[_-]?token|bearer[_-]?token|oauth[_-]?token|api[_-]?key|apikey|private[_-]?key|x[_-]api[_-]key|set[_-]cookie|password|passwd|pass|pwd|secret|token|credential|credentials|sasl))|\b[a-z][a-z0-9]*(?:Password|Passwd|Pass|Pwd|Secret|Token|ApiKey|PrivateKey|Credential|Credentials))\b";

struct Patterns {
    unix_home: Option<Regex>,
    win_home: Option<Regex>,
    mailto: Option<Regex>,
    file_url: Option<Regex>,
    remote_url: Option<Regex>,
    cookie_header: Option<Regex>,
    auth_header: Option<Regex>,
    auth_scheme: Option<Regex>,
    imap_login: Option<Regex>,
    kv_double_quoted: Option<Regex>,
    kv_single_quoted: Option<Regex>,
    kv_bare: Option<Regex>,
    jwt: Option<Regex>,
    known_token: Option<Regex>,
    quoted_email: Option<Regex>,
    email: Option<Regex>,
    uuid: Option<Regex>,
    opaque_token: Option<Regex>,
}

impl Patterns {
    fn compile() -> Self {
        let re = |pattern: &str| Regex::new(pattern).ok();
        let kv_double = format!(
            r#"(?P<open>["']?)(?P<key>{SECRET_KEY_PATTERN})(?P<close>["']?)(?P<sep>\s*[:=]\s*)"(?P<val>(?:\\.|[^"\r\n])*)""#
        );
        let kv_single = format!(
            r#"(?P<open>["']?)(?P<key>{SECRET_KEY_PATTERN})(?P<close>["']?)(?P<sep>\s*[:=]\s*)'(?P<val>(?:\\.|[^'\r\n])*)'"#
        );
        // Bare (unquoted) secret values: must not start with a quote (quoted
        // values are handled above), then consume through any embedded quote
        // characters up to whitespace or field delimiters.
        let kv_bare = format!(
            r#"(?P<key>{SECRET_KEY_PATTERN})(?P<sep>\s*[:=]\s*)(?P<val>\[REDACTED(?:_[A-Z]+)?\]|[^\s,;&)\]\}}\x22'\r\n][^\s,;&)\]\}}\r\n]*)"#
        );
        Self {
            // Standard Unix home directories (/Users/<name>, /home/<name>).
            unix_home: re(r"(?P<prefix>/(?:Users|home)/)(?P<user>[A-Za-z0-9._-]+)"),
            // Standard Windows home directories (C:\Users\<name> or C:/Users/<name>).
            win_home: re(r"(?i)[A-Za-z]:[/\\]Users[/\\](?P<user>[A-Za-z0-9._-]+)"),
            // mailto: links.
            mailto: re(r"(?i)\bmailto:[^\s<>()\[\]{}\x22',;]+"),
            // file:// URLs contain local paths without a meaningful remote host.
            file_url: re(r"(?i)\bfile://[^\s<>()\[\]{}\x22',;]+"),
            // Remote URLs: scheme://[userinfo@]host[:port][/path][?query][#fragment].
            remote_url: re(
                r"(?i)\b(?P<scheme>https?|imaps?|smtps?|caldavs?|carddavs?|wss?|ftps?|jmap)://(?P<rest>[^\s<>()\[\]{}\x22',;]+)",
            ),
            // HTTP Cookie / Set-Cookie headers span semicolon-delimited pairs
            // (including RFC 6265 quoted values like `sid="abc"` and `Expires`
            // dates) without swallowing unrelated trailing log fields or
            // closing quotes of an enclosing JSON string.
            cookie_header: re(
                r#"(?i)(?P<key>\bset-cookie|\bcookie)(?P<sep>\s*:\s*)(?P<val>(?:(?:="[^"\r\n]*"|[^;\r\n}\x22])+;\s*)*(?:="[^"\r\n]*"|[^\s;\r\n}\x22])+|"[^"\r\n]*")"#,
            ),
            // Single-value HTTP auth headers (Authorization, Proxy-Authorization, X-Api-Key).
            auth_header: re(
                r"(?i)(?P<key>\b(?:proxy-)?authorization|\bx-api-key)(?P<sep>\s*:\s*)(?P<val>[^\r\n,;}\x22']+)",
            ),
            // Bearer / Basic / XOAUTH2 / PLAIN tokens.
            auth_scheme: re(
                r"(?i)(?P<scheme>\b(?:bearer|xoauth2|auth\s+plain|auth\s+xoauth2|basic))\s+(?P<tok>[A-Za-z0-9._+/=-]{4,})",
            ),
            // IMAP LOGIN <user> <password>.
            imap_login: re(r"(?i)(?P<cmd>\bLOGIN)\s+(?P<user>\S+)\s+(?P<pass>\S+)"),
            // Double-quoted secret values (allows apostrophes inside double quotes).
            kv_double_quoted: re(&kv_double),
            // Single-quoted secret values (allows double quotes inside single quotes).
            kv_single_quoted: re(&kv_single),
            // Unquoted secret values: password=foo, mail_password=bar, access_token: baz.
            kv_bare: re(&kv_bare),
            // JWTs (header.payload.signature).
            jwt: re(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]*"),
            // Well-known secret/token prefixes.
            known_token: re(
                r"\b(?:ya29\.[A-Za-z0-9._-]+|gh[pous]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{20,}|sk-[A-Za-z0-9_-]{16,}|xox[baprs]-[A-Za-z0-9-]{10,}|AIza[A-Za-z0-9_-]{20,}|AKIA[0-9A-Z]{16}|fmu1-[A-Za-z0-9_-]{8,})",
            ),
            // Quoted-local email address: "first last"@example.com.
            quoted_email: re(
                r#""[^"\r\n]{1,64}"@(?:localhost|[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?)+)"#,
            ),
            // Standard email addresses & Message-IDs (user@domain.tld or user@localhost).
            email: re(
                r"(?i)(?:^|[^A-Za-z0-9.!#$%&'*+/=?^_`{|}~-])(?P<addr>[A-Za-z0-9.!#$%&'*+/=?^_`{|}~-]{1,64}@(?:localhost|\[[0-9a-fA-F:.]+\]|[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?)*\.[A-Za-z]{2,24}))",
            ),
            // Standard 36-char UUIDs.
            uuid: re(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b"),
            // Candidate opaque IDs of 32+ token characters.
            opaque_token: re(r"[A-Za-z0-9_+/=-]{32,}"),
        }
    }

    fn global() -> &'static Self {
        static PATTERNS: OnceLock<Patterns> = OnceLock::new();
        PATTERNS.get_or_init(Self::compile)
    }
}

/// Configurable PII & secret redactor.
#[derive(Clone, Debug)]
pub(crate) struct Redactor {
    home: Option<String>,
}

impl Default for Redactor {
    fn default() -> Self {
        Self::new()
    }
}

impl Redactor {
    /// Construct a redactor using the current process's `HOME` or `USERPROFILE`.
    pub(crate) fn new() -> Self {
        let home = std::env::var("HOME")
            .ok()
            .filter(|v| !v.is_empty())
            .or_else(|| std::env::var("USERPROFILE").ok().filter(|v| !v.is_empty()));
        Self { home }
    }

    /// Construct a redactor with an explicit home directory (for tests).
    #[cfg(test)]
    pub(super) fn with_home(home: impl Into<String>) -> Self {
        let home = home.into();
        let trimmed = home.trim_end_matches(['/', '\\']).to_owned();
        Self {
            home: (!trimmed.is_empty()).then_some(trimmed),
        }
    }

    /// Redact a single log line, flattening embedded newlines so log injection
    /// cannot forge additional lines.
    pub(super) fn redact_line(&self, input: &str) -> String {
        let flattened: Cow<'_, str> = if input.contains(['\n', '\r']) {
            Cow::Owned(input.replace(['\r', '\n'], " "))
        } else {
            Cow::Borrowed(input)
        };
        self.redact_segment(&flattened)
    }

    /// Redact multi-line text (crash reports, hang reports, bundles) while
    /// preserving line breaks.
    pub(super) fn redact_text(&self, input: &str) -> String {
        let mut out = String::with_capacity(input.len());
        let mut lines = input.split('\n').peekable();
        while let Some(line) = lines.next() {
            let trimmed = line.strip_suffix('\r').unwrap_or(line);
            out.push_str(&self.redact_segment(trimmed));
            if lines.peek().is_some() {
                out.push('\n');
            }
        }
        out
    }

    fn redact_segment(&self, input: &str) -> String {
        let patterns = Patterns::global();
        let mut s = self.redact_home(input, patterns);
        // Redact quoted key="secret" / key='secret' pairs before URL scanning
        // so a URL immediately preceding a secret field cannot swallow the key.
        s = redact_kv_quoted(&s, patterns);
        s = redact_urls(&s, patterns);
        s = redact_secrets(&s, patterns);
        s = redact_tokens(&s, patterns);
        s = redact_emails(&s, patterns);
        redact_opaque_ids(&s, patterns)
    }

    fn redact_home(&self, input: &str, patterns: &Patterns) -> String {
        let mut out = input.to_owned();
        if let Some(home) = &self.home {
            out = replace_home_prefix(&out, home);
            if home.contains('\\') {
                let forward = home.replace('\\', "/");
                out = replace_home_prefix(&out, &forward);
            }
        }
        if let Some(re) = &patterns.unix_home {
            out = re
                .replace_all(&out, |caps: &Captures<'_>| {
                    let user = caps.name("user").map_or("", |m| m.as_str());
                    if user.eq_ignore_ascii_case("Shared") {
                        caps.get(0).map_or("", |m| m.as_str()).to_owned()
                    } else {
                        "~".to_owned()
                    }
                })
                .into_owned();
        }
        if let Some(re) = &patterns.win_home {
            out = re
                .replace_all(&out, |caps: &Captures<'_>| {
                    let user = caps.name("user").map_or("", |m| m.as_str());
                    if user.eq_ignore_ascii_case("Public") || user.eq_ignore_ascii_case("Default") {
                        caps.get(0).map_or("", |m| m.as_str()).to_owned()
                    } else {
                        "~".to_owned()
                    }
                })
                .into_owned();
        }
        out
    }
}

fn replace_home_prefix(text: &str, home: &str) -> String {
    let needle = home.trim_end_matches(['/', '\\']);
    if needle.is_empty() || !text.contains(needle) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find(needle) {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + needle.len()..];
        let boundary = after.chars().next().is_none_or(|ch| {
            matches!(
                ch,
                '/' | '\\' | ' ' | '\t' | '"' | '\'' | ')' | ']' | '}' | ',' | ';' | ':' | '>'
            )
        });
        if boundary {
            out.push('~');
        } else {
            out.push_str(needle);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

fn redact_urls(input: &str, patterns: &Patterns) -> String {
    let mut out = input.to_owned();
    if let Some(re) = &patterns.mailto {
        out = re.replace_all(&out, "mailto:[REDACTED]").into_owned();
    }
    if let Some(re) = &patterns.file_url {
        out = re.replace_all(&out, "file://[REDACTED]").into_owned();
    }
    if let Some(re) = &patterns.remote_url {
        out = re
            .replace_all(&out, |caps: &Captures<'_>| {
                let scheme = caps.name("scheme").map_or("", |m| m.as_str());
                let raw_rest = caps.name("rest").map_or("", |m| m.as_str());
                // Preserve trailing sentence punctuation that is outside the URL.
                let trimmed_rest = raw_rest.trim_end_matches(['.', ',', ';', ':', '!', '?']);
                let trailing = &raw_rest[trimmed_rest.len()..];
                format!("{}{}", sanitize_remote_url(scheme, trimmed_rest), trailing)
            })
            .into_owned();
    }
    out
}

fn sanitize_remote_url(scheme: &str, rest: &str) -> String {
    // Split authority from path/query/fragment.
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let tail = &rest[auth_end..];
    // Strip userinfo@ from authority, keeping only host[:port].
    let host_port = match authority.rsplit_once('@') {
        Some((_, host)) => host,
        None => authority,
    };
    let has_sensitive_tail = !tail.is_empty() && tail != "/";
    if host_port.is_empty() {
        return format!("{scheme}://{REDACTED}");
    }
    if has_sensitive_tail {
        format!("{scheme}://{host_port}/{REDACTED}")
    } else if tail == "/" {
        format!("{scheme}://{host_port}/")
    } else {
        format!("{scheme}://{host_port}")
    }
}

fn is_benign_placeholder(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.is_empty()
        || trimmed == REDACTED
        || trimmed == REDACTED_TOKEN
        || trimmed == REDACTED_EMAIL
        || trimmed == REDACTED_ID
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("null")
        || trimmed.eq_ignore_ascii_case("true")
        || trimmed.eq_ignore_ascii_case("false")
        || trimmed == "{}"
        || trimmed == "[]"
}

fn replace_quoted_kv(input: &str, re: &Regex, quote: char) -> String {
    re.replace_all(input, |caps: &Captures<'_>| {
        let open = caps.name("open").map_or("", |m| m.as_str());
        let key = caps.name("key").map_or("", |m| m.as_str());
        let close = caps.name("close").map_or("", |m| m.as_str());
        let sep = caps.name("sep").map_or("=", |m| m.as_str());
        let val = caps.name("val").map_or("", |m| m.as_str());
        if val.is_empty() || is_benign_placeholder(val) {
            format!("{open}{key}{close}{sep}{quote}{val}{quote}")
        } else {
            format!("{open}{key}{close}{sep}{quote}{REDACTED}{quote}")
        }
    })
    .into_owned()
}

fn redact_kv_quoted(input: &str, patterns: &Patterns) -> String {
    let mut out = input.to_owned();
    if let Some(re) = &patterns.kv_double_quoted {
        out = replace_quoted_kv(&out, re, '"');
    }
    if let Some(re) = &patterns.kv_single_quoted {
        out = replace_quoted_kv(&out, re, '\'');
    }
    out
}

fn redact_secrets(input: &str, patterns: &Patterns) -> String {
    let mut out = input.to_owned();
    if let Some(re) = &patterns.cookie_header {
        out = re
            .replace_all(&out, |caps: &Captures<'_>| {
                let key = caps.name("key").map_or("", |m| m.as_str());
                let sep = caps.name("sep").map_or(": ", |m| m.as_str());
                let val = caps.name("val").map_or("", |m| m.as_str());
                if is_benign_placeholder(val) {
                    format!("{key}{sep}{val}")
                } else {
                    format!("{key}{sep}{REDACTED}")
                }
            })
            .into_owned();
    }
    if let Some(re) = &patterns.auth_header {
        out = re
            .replace_all(&out, |caps: &Captures<'_>| {
                let key = caps.name("key").map_or("", |m| m.as_str());
                let sep = caps.name("sep").map_or(": ", |m| m.as_str());
                let val = caps.name("val").map_or("", |m| m.as_str());
                if is_benign_placeholder(val) {
                    format!("{key}{sep}{val}")
                } else {
                    format!("{key}{sep}{REDACTED}")
                }
            })
            .into_owned();
    }
    if let Some(re) = &patterns.auth_scheme {
        out = re
            .replace_all(&out, |caps: &Captures<'_>| {
                let scheme = caps.name("scheme").map_or("", |m| m.as_str());
                format!("{scheme} {REDACTED}")
            })
            .into_owned();
    }
    if let Some(re) = &patterns.imap_login {
        out = re
            .replace_all(&out, |caps: &Captures<'_>| {
                let cmd = caps.name("cmd").map_or("LOGIN", |m| m.as_str());
                format!("{cmd} {REDACTED} {REDACTED}")
            })
            .into_owned();
    }
    out = redact_kv_quoted(&out, patterns);
    if let Some(re) = &patterns.kv_bare {
        out = re
            .replace_all(&out, |caps: &Captures<'_>| {
                let key = caps.name("key").map_or("", |m| m.as_str());
                let sep = caps.name("sep").map_or("=", |m| m.as_str());
                let val = caps.name("val").map_or("", |m| m.as_str());
                if is_benign_placeholder(val) {
                    format!("{key}{sep}{val}")
                } else {
                    format!("{key}{sep}{REDACTED}")
                }
            })
            .into_owned();
    }
    out
}

fn redact_tokens(input: &str, patterns: &Patterns) -> String {
    let mut out = input.to_owned();
    if let Some(re) = &patterns.jwt {
        out = re.replace_all(&out, REDACTED_TOKEN).into_owned();
    }
    if let Some(re) = &patterns.known_token {
        out = re.replace_all(&out, REDACTED_TOKEN).into_owned();
    }
    out
}

fn redact_emails(input: &str, patterns: &Patterns) -> String {
    let mut out = input.to_owned();
    if let Some(re) = &patterns.quoted_email {
        out = re.replace_all(&out, REDACTED_EMAIL).into_owned();
    }
    if let Some(re) = &patterns.email {
        out = re
            .replace_all(&out, |caps: &Captures<'_>| {
                let full = caps.get(0).map_or("", |m| m.as_str());
                let addr = caps.name("addr").map_or("", |m| m.as_str());
                let prefix_len = full.len().saturating_sub(addr.len());
                format!("{}{REDACTED_EMAIL}", &full[..prefix_len])
            })
            .into_owned();
    }
    out
}

fn redact_opaque_ids(input: &str, patterns: &Patterns) -> String {
    let mut out = input.to_owned();
    if let Some(re) = &patterns.uuid {
        out = re.replace_all(&out, REDACTED_ID).into_owned();
    }
    if let Some(re) = &patterns.opaque_token {
        out = re
            .replace_all(&out, |caps: &Captures<'_>| {
                let token = caps.get(0).map_or("", |m| m.as_str());
                if is_opaque_id(token) {
                    REDACTED_ID.to_owned()
                } else {
                    token.to_owned()
                }
            })
            .into_owned();
    }
    out
}

fn is_opaque_id(token: &str) -> bool {
    let trimmed = token.trim_matches(['-', '=', '_', '/']);
    if trimmed.len() < 32 {
        return false;
    }
    let has_alpha = trimmed.bytes().any(|b| b.is_ascii_alphabetic());
    let has_digit = trimmed.bytes().any(|b| b.is_ascii_digit());
    let all_digits = trimmed.bytes().all(|b| b.is_ascii_digit());
    (has_alpha && has_digit) || all_digits
}

#[cfg(test)]
#[path = "redact_tests.rs"]
mod tests;
