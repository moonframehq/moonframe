//! Registered desktop OAuth clients (Google and Microsoft). Endpoints and scopes
//! are fixed here, never trusted from imported client JSON or a token record.
use super::*;

#[derive(Debug, Serialize, Deserialize)]
struct DesktopClient {
    client_id: String,
    #[serde(default = "empty_secret", serialize_with = "serialize_secret")]
    client_secret: SecretString,
}

const CALENDAR_SCOPE: &str = "https://www.googleapis.com/auth/calendar.calendarlist.readonly https://www.googleapis.com/auth/calendar.events";

/// Delegated Microsoft Graph scopes covering mail sync, mail submission, and calendars.
pub const MICROSOFT_GRAPH_SCOPES: &str = "https://graph.microsoft.com/Mail.ReadWrite https://graph.microsoft.com/Mail.Send https://graph.microsoft.com/Calendars.ReadWrite offline_access";

/// Delegated Microsoft Graph scopes for a dedicated Calendar grant (used when
/// an IMAP Microsoft account connects Calendar without replacing its mail token).
pub const MICROSOFT_CALENDAR_SCOPES: &str =
    "https://graph.microsoft.com/Calendars.ReadWrite offline_access";

const MICROSOFT_IMAP_SCOPES: &str = "https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access";

pub fn calendar_key(provider: Provider, email: &str) -> String {
    format!("calendar-{provider:?}:{email}")
}

struct Endpoints {
    key: &'static str,
    authorize: &'static str,
    token: &'static str,
    scope: &'static str,
}

fn endpoints<E: std::error::Error + 'static>(
    provider: Provider,
) -> Result<Endpoints, AuthError<E>> {
    match provider {
        Provider::Google => Ok(Endpoints {
            key: "google",
            authorize: "https://accounts.google.com/o/oauth2/v2/auth",
            token: "https://oauth2.googleapis.com/token",
            scope: "https://mail.google.com/",
        }),
        Provider::Microsoft => Ok(Endpoints {
            key: "microsoft",
            authorize: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            token: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            scope: MICROSOFT_IMAP_SCOPES,
        }),
        _ => Err(AuthError::Protocol(
            "This provider does not use an imported OAuth client",
        )),
    }
}

fn decode_token_response<E: std::error::Error + 'static>(
    provider: Provider,
    client_id: &str,
    service: crate::Service,
    response: reqwest::blocking::Response,
) -> Result<Tokens, AuthError<E>> {
    let status = response.status();
    if status.is_success() {
        return Ok(response.json()?);
    }
    if provider == Provider::Microsoft && matches!(status.as_u16(), 400 | 401) {
        let mut body = String::new();
        let _ = response.take(65536).read_to_string(&mut body);
        if crate::blocked::is_microsoft_admin_consent_json(&body) {
            return Err(AuthError::Blocked(crate::BlockedError::admin_consent(
                service,
                Some(client_id),
            )));
        }
        return Err(AuthError::Protocol(
            "Microsoft rejected the OAuth token request; reconnect the account",
        ));
    }
    Err(response.error_for_status().err().map_or(
        AuthError::Protocol("OAuth token request failed"),
        AuthError::Http,
    ))
}

fn parse_client<E: std::error::Error + 'static>(
    provider: Provider,
    bytes: &[u8],
) -> Result<DesktopClient, AuthError<E>> {
    if bytes.len() > 65536 {
        return Err(AuthError::Protocol("OAuth client file exceeds 64 KiB"));
    }
    let client: DesktopClient = if provider == Provider::Google {
        #[derive(Deserialize)]
        struct Download {
            installed: DesktopClient,
        }
        serde_json::from_slice::<Download>(bytes)?.installed
    } else {
        serde_json::from_slice(bytes)?
    };
    if client.client_id.is_empty()
        || client.client_id.len() > 512
        || client.client_id.chars().any(char::is_whitespace)
        || client.client_secret.expose_secret().len() > 4096
        || client
            .client_secret
            .expose_secret()
            .chars()
            .any(char::is_control)
        || (provider == Provider::Google
            && !client.client_id.ends_with(".apps.googleusercontent.com"))
        || (provider == Provider::Microsoft && uuid::Uuid::parse_str(&client.client_id).is_err())
    {
        return Err(AuthError::Protocol(
            "Import credentials for a registered desktop OAuth application",
        ));
    }
    Ok(client)
}

/// Packagers may supply the registered public desktop client before signing the app.
/// An explicit Keychain import takes precedence, including for development builds.
fn packaged_google_client<E: std::error::Error + 'static>(
    executable: &std::path::Path,
) -> Result<Option<DesktopClient>, AuthError<E>> {
    use std::{
        fs::File,
        io::{ErrorKind, Read},
    };
    let Some(macos) = executable
        .parent()
        .filter(|p| p.ends_with("Contents/MacOS"))
    else {
        return Ok(None);
    };
    let Some(contents) = macos.parent() else {
        return Ok(None);
    };
    if contents.parent().and_then(std::path::Path::extension) != Some(std::ffi::OsStr::new("app")) {
        return Ok(None);
    }
    let file = match File::open(contents.join("Resources/google-desktop-client.json")) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let mut data = String::new();
    file.take(65537).read_to_string(&mut data)?;
    let secret = SecretString::from(data);
    parse_client(Provider::Google, secret.expose_secret().as_bytes()).map(Some)
}

/// True when the running macOS app bundle includes a valid Google desktop OAuth client.
pub fn has_packaged_google_client() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| {
            packaged_google_client::<std::io::Error>(&exe)
                .ok()
                .flatten()
        })
        .is_some()
}

fn resolve_desktop_client<E: std::error::Error + 'static>(
    provider: Provider,
    imported: Option<SecretString>,
    executable: impl FnOnce() -> std::io::Result<std::path::PathBuf>,
) -> Result<DesktopClient, AuthError<E>> {
    if let Some(json) = imported {
        return Ok(serde_json::from_str(json.expose_secret())?);
    }
    if provider == Provider::Google
        && let Some(client) = packaged_google_client(&executable()?)?
    {
        return Ok(client);
    }
    Err(AuthError::Protocol(
        "Import this provider's desktop OAuth client in Internet Accounts first, or use an app password",
    ))
}

fn apply_tokens<E: std::error::Error + 'static>(
    record: &mut Record,
    tokens: &Tokens,
    initial: bool,
) -> Result<(), AuthError<E>> {
    if !tokens.token_type.eq_ignore_ascii_case("bearer")
        || tokens.access_token.expose_secret().is_empty()
        || tokens.expires_in == 0
    {
        return Err(AuthError::Protocol(
            "OAuth returned an incomplete token response; reconnect the account",
        ));
    }
    if record.provider == "google-calendar"
        && (initial || tokens.scope.is_some())
        && !CALENDAR_SCOPE.split_whitespace().all(|required| {
            tokens
                .scope
                .as_deref()
                .unwrap_or("")
                .split_whitespace()
                .any(|scope| scope == required)
        })
    {
        return Err(AuthError::Protocol("Google did not grant calendar access"));
    }
    if record.provider == "google"
        && (initial || tokens.scope.is_some())
        && !tokens.scope.as_deref().is_some_and(|scope| {
            scope
                .split_whitespace()
                .any(|s| s == "https://mail.google.com/")
        })
    {
        return Err(AuthError::Protocol(
            "Google did not grant IMAP/SMTP mail access",
        ));
    }
    if initial && tokens.refresh_token.expose_secret().is_empty() {
        return Err(AuthError::Protocol(
            "Offline access was not granted; reconnect and consent again",
        ));
    }
    record.access_token.clone_from(&tokens.access_token);
    // Google normally omits refresh_token on refresh; Microsoft can rotate it.
    if !tokens.refresh_token.expose_secret().is_empty() {
        record.refresh_token.clone_from(&tokens.refresh_token);
    }
    record.expires_at = time::OffsetDateTime::now_utc()
        .unix_timestamp()
        .saturating_add(tokens.expires_in.min(i64::MAX as u64) as i64);
    record.refreshing = false;
    Ok(())
}

impl<C: CredentialStore> Auth<C> {
    pub fn import_oauth_client(
        &self,
        provider: Provider,
        bytes: &[u8],
    ) -> Result<(), AuthError<C::Error>> {
        let config = endpoints(provider)?;
        let client = parse_client(provider, bytes)?;
        let key = format!("oauth-client:{}", config.key);
        let _lock = self.store.lock(&key).map_err(AuthError::Credentials)?;
        let json = SecretString::from(serde_json::to_string(&client)?);
        self.store.save(&key, &json).map_err(AuthError::Credentials)
    }

    pub fn authorize_provider(
        &self,
        provider: Provider,
        email: &str,
    ) -> Result<(), AuthError<C::Error>> {
        if provider == Provider::Fastmail {
            return self.authorize(email);
        }
        if provider == Provider::Microsoft {
            return self.authorize_microsoft(email, crate::Transport::Graph);
        }
        self.authorize_desktop(provider, email, email, false, None)
    }

    pub fn authorize_microsoft(
        &self,
        email: &str,
        transport: crate::Transport,
    ) -> Result<(), AuthError<C::Error>> {
        let scope = match transport {
            crate::Transport::Graph => Some(MICROSOFT_GRAPH_SCOPES),
            crate::Transport::Imap => Some(MICROSOFT_IMAP_SCOPES),
            crate::Transport::Jmap => {
                return Err(AuthError::Protocol(
                    "Microsoft accounts do not support JMAP",
                ));
            },
            crate::Transport::GmailRest => {
                return Err(AuthError::Protocol(
                    "Microsoft accounts do not support Gmail REST",
                ));
            },
        };
        self.authorize_desktop(Provider::Microsoft, email, email, false, scope)
    }

    pub fn authorize_google_calendar(&self, email: &str) -> Result<(), AuthError<C::Error>> {
        self.authorize_desktop(
            Provider::Google,
            email,
            &calendar_key(Provider::Google, email),
            true,
            None,
        )
    }

    /// Authorize Microsoft Calendar under a dedicated calendar credential key
    /// so connecting Calendar on an IMAP Microsoft account never replaces its
    /// mail token.
    pub fn authorize_microsoft_calendar(&self, email: &str) -> Result<(), AuthError<C::Error>> {
        self.authorize_desktop(
            Provider::Microsoft,
            email,
            &calendar_key(Provider::Microsoft, email),
            true,
            Some(MICROSOFT_CALENDAR_SCOPES),
        )
    }

    /// Acquire a Microsoft Graph Bearer token for `service` (`Mail`, `Submit`, or
    /// `Calendar`). For `Service::Calendar`, a dedicated calendar credential is
    /// preferred when present so IMAP accounts keep their mail grant isolated.
    pub fn microsoft_graph_token(
        &self,
        email: &str,
        service: crate::Service,
    ) -> Result<SecretString, AuthError<C::Error>> {
        if service == crate::Service::Calendar {
            let key = calendar_key(Provider::Microsoft, email);
            let _lock = self.store.lock(&key).map_err(AuthError::Credentials)?;
            if let Some(json) = self.store.load(&key).map_err(AuthError::Credentials)? {
                let mut record: Record = serde_json::from_str(json.expose_secret())?;
                if record.provider != "microsoft-calendar" {
                    return Err(AuthError::Protocol(
                        "Reconnect Microsoft Calendar in Settings → Internet Accounts",
                    ));
                }
                if record.refreshing {
                    return Err(AuthError::Protocol(
                        "A previous token refresh was interrupted. Reconnect to avoid reusing a rotated refresh token",
                    ));
                }
                let now = time::OffsetDateTime::now_utc().unix_timestamp();
                if record.resource == "graph" && record.expires_at > now + 90 {
                    return Ok(record.access_token.clone());
                }
                if !record.graph_access_token.expose_secret().is_empty()
                    && record.graph_expires_at > now + 90
                {
                    return Ok(record.graph_access_token.clone());
                }
                return Ok(self
                    .refresh_microsoft_graph(&key, &mut record, service)?
                    .value);
            }
        }
        let _lock = self.store.lock(email).map_err(AuthError::Credentials)?;
        let json = self
            .store
            .load(email)
            .map_err(AuthError::Credentials)?
            .ok_or(AuthError::Protocol("Connect your Microsoft account first"))?;
        let mut record: Record = serde_json::from_str(json.expose_secret())?;
        if record.provider == "microsoft-graph" && !record.password.expose_secret().is_empty() {
            return Ok(record.password.clone());
        }
        if record.provider != "microsoft" {
            return Err(AuthError::Protocol(
                "Reconnect this Microsoft account with browser sign-in",
            ));
        }
        if record.refreshing {
            return Err(AuthError::Protocol(
                "A previous token refresh was interrupted. Reconnect to avoid reusing a rotated refresh token",
            ));
        }
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        if record.resource == "graph" && record.expires_at > now + 90 {
            return Ok(record.access_token.clone());
        }
        if !record.graph_access_token.expose_secret().is_empty()
            && record.graph_expires_at > now + 90
        {
            return Ok(record.graph_access_token.clone());
        }
        Ok(self
            .refresh_microsoft_graph(email, &mut record, service)?
            .value)
    }

    fn authorize_desktop(
        &self,
        provider: Provider,
        email: &str,
        record_key: &str,
        calendar: bool,
        scope_override: Option<&'static str>,
    ) -> Result<(), AuthError<C::Error>> {
        let _lock = self
            .store
            .lock(record_key)
            .map_err(AuthError::Credentials)?;
        let config = endpoints(provider)?;
        let requested_scope = match (provider, calendar, scope_override) {
            (_, _, Some(scope)) => scope,
            (Provider::Google, true, None) => CALENDAR_SCOPE,
            (Provider::Microsoft, true, None) => MICROSOFT_CALENDAR_SCOPES,
            _ => config.scope,
        };
        let is_graph = provider == Provider::Microsoft
            && matches!(
                requested_scope,
                MICROSOFT_GRAPH_SCOPES | MICROSOFT_CALENDAR_SCOPES
            );
        tracing::debug!(provider = config.key, is_graph, "starting OAuth sign-in");
        let key = format!("oauth-client:{}", config.key);
        let desktop: DesktopClient = {
            let _lock = self.store.lock(&key).map_err(AuthError::Credentials)?;
            let imported = self.store.load(&key).map_err(AuthError::Credentials)?;
            resolve_desktop_client(provider, imported, std::env::current_exe)?
        };
        let client = self.client()?;
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        // Microsoft ignores dynamic ports for registered localhost desktop
        // redirects; Google recommends the literal loopback address.
        let host = if provider == Provider::Microsoft {
            "localhost"
        } else {
            "127.0.0.1"
        };
        let redirect = format!("http://{host}:{}/", listener.local_addr()?.port());
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let state = CsrfToken::new_random();
        let mut url = url::Url::parse(config.authorize)?;
        url.query_pairs_mut().extend_pairs([
            ("client_id", desktop.client_id.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("response_type", "code"),
            ("scope", requested_scope),
            ("state", state.secret()),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("login_hint", email),
            ("prompt", "consent"),
        ]);
        if provider == Provider::Google {
            url.query_pairs_mut().append_pair("access_type", "offline");
        }
        tracing::debug!(provider = config.key, %redirect, "opening the browser for OAuth");
        open::that(url.as_str())?;
        let code = receive_code(&listener, state.secret(), &redirect, provider)?;
        tracing::debug!(provider = config.key, "OAuth code received; exchanging it");
        let mut form = vec![
            ("client_id", desktop.client_id.as_str()),
            ("grant_type", "authorization_code"),
            ("redirect_uri", redirect.as_str()),
            ("code", code.expose_secret()),
            ("code_verifier", verifier.secret()),
        ];
        if !desktop.client_secret.expose_secret().is_empty() {
            form.push(("client_secret", desktop.client_secret.expose_secret()));
        }
        let response = client.post(config.token).form(&form).send()?;
        let tokens = decode_token_response(
            provider,
            &desktop.client_id,
            if calendar {
                crate::Service::Calendar
            } else {
                crate::Service::Mail
            },
            response,
        )?;
        let mut record = Record {
            provider: match (provider, calendar) {
                (Provider::Google, true) => "google-calendar",
                (Provider::Microsoft, true) => "microsoft-calendar",
                _ => config.key,
            }
            .into(),
            resource: if is_graph {
                "graph".into()
            } else {
                String::new()
            },
            client_id: desktop.client_id.clone(),
            client_secret: desktop.client_secret.clone(),
            password: empty_secret(),
            access_token: empty_secret(),
            refresh_token: empty_secret(),
            expires_at: 0,
            refreshing: false,
            graph_access_token: empty_secret(),
            graph_expires_at: 0,
        };
        apply_tokens(&mut record, &tokens, true)?;
        if is_graph {
            record.graph_access_token = record.access_token.clone();
            record.graph_expires_at = record.expires_at;
        }
        tracing::debug!(provider = config.key, "OAuth tokens received; saving them");
        self.save(record_key, &record)
    }

    pub(super) fn refresh_external(
        &self,
        email: &str,
        record: &mut Record,
    ) -> Result<LoginSecret, AuthError<C::Error>> {
        let provider = if matches!(record.provider.as_str(), "google" | "google-calendar") {
            Provider::Google
        } else {
            Provider::Microsoft
        };
        let config = endpoints(provider)?;
        let client = self.client()?;
        record.refreshing = true;
        self.save(email, record)?;
        let mut form = vec![
            ("client_id", record.client_id.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", record.refresh_token.expose_secret()),
        ];
        if !record.client_secret.expose_secret().is_empty() {
            form.push(("client_secret", record.client_secret.expose_secret()));
        }
        let response = match client.post(config.token).form(&form).send() {
            Ok(response) => response,
            Err(error) => {
                // Clear `refreshing` if no request reached the server (or for
                // Google, whose refresh tokens do not rotate on refresh).
                if error.is_connect() || provider == Provider::Google {
                    record.refreshing = false;
                    self.save(email, record)?;
                }
                return Err(error.into());
            },
        };
        let status = response.status();
        let service = if record.provider == "google-calendar" {
            crate::Service::Calendar
        } else {
            crate::Service::Mail
        };
        let tokens: Tokens =
            match decode_token_response(provider, &record.client_id, service, response) {
                Ok(tokens) => tokens,
                Err(error) => {
                    if matches!(error, AuthError::Blocked(_))
                        || (provider == Provider::Google
                            && (status.is_success() || status.is_server_error()))
                    {
                        record.refreshing = false;
                        self.save(email, record)?;
                    }
                    return Err(error);
                },
            };
        apply_tokens(record, &tokens, false)?;
        self.save(email, record)?;
        Ok(LoginSecret {
            bearer: true,
            value: tokens.access_token.clone(),
        })
    }

    pub(super) fn refresh_microsoft_graph(
        &self,
        email: &str,
        record: &mut Record,
        service: crate::Service,
    ) -> Result<LoginSecret, AuthError<C::Error>> {
        let config = endpoints(Provider::Microsoft)?;
        self.refresh_microsoft_graph_at(email, record, service, config.token)
    }

    fn refresh_microsoft_graph_at(
        &self,
        email: &str,
        record: &mut Record,
        service: crate::Service,
        token_url: &str,
    ) -> Result<LoginSecret, AuthError<C::Error>> {
        let client = self.client()?;
        record.refreshing = true;
        self.save(email, record)?;
        let scope = if record.provider == "microsoft-calendar" {
            MICROSOFT_CALENDAR_SCOPES
        } else {
            MICROSOFT_GRAPH_SCOPES
        };
        let mut form = vec![
            ("client_id", record.client_id.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", record.refresh_token.expose_secret()),
            ("scope", scope),
        ];
        if !record.client_secret.expose_secret().is_empty() {
            form.push(("client_secret", record.client_secret.expose_secret()));
        }
        let response = match client.post(token_url).form(&form).send() {
            Ok(response) => response,
            Err(error) => {
                if error.is_connect() {
                    record.refreshing = false;
                    self.save(email, record)?;
                }
                return Err(error.into());
            },
        };
        let tokens = match decode_token_response(
            Provider::Microsoft,
            &record.client_id,
            service,
            response,
        ) {
            Ok(tokens) => tokens,
            Err(error) => {
                // AdminConsent on one resource leaves the refresh token intact for other services.
                if matches!(error, AuthError::Blocked(_)) {
                    record.refreshing = false;
                    self.save(email, record)?;
                }
                return Err(error);
            },
        };
        if !tokens.token_type.eq_ignore_ascii_case("bearer")
            || tokens.access_token.expose_secret().is_empty()
            || tokens.expires_in == 0
        {
            return Err(AuthError::Protocol(
                "Microsoft returned an incomplete Graph token response; reconnect the account",
            ));
        }
        let expires_at = time::OffsetDateTime::now_utc()
            .unix_timestamp()
            .saturating_add(tokens.expires_in.min(i64::MAX as u64) as i64);
        if !tokens.refresh_token.expose_secret().is_empty() {
            record.refresh_token.clone_from(&tokens.refresh_token);
        }
        if record.resource == "graph" {
            record.access_token.clone_from(&tokens.access_token);
            record.expires_at = expires_at;
        }
        record.graph_access_token.clone_from(&tokens.access_token);
        record.graph_expires_at = expires_at;
        record.refreshing = false;
        self.save(email, record)?;
        Ok(LoginSecret {
            bearer: true,
            value: tokens.access_token.clone(),
        })
    }

    /// Exchange a stored Microsoft refresh token against a caller-supplied
    /// loopback token endpoint (for offline conformance tests).
    pub fn refresh_microsoft_graph_with_endpoint(
        &self,
        email: &str,
        service: crate::Service,
        token_url: &str,
    ) -> Result<LoginSecret, AuthError<C::Error>> {
        let parsed = url::Url::parse(token_url)?;
        if parsed.scheme() != "http" || parsed.host_str() != Some("127.0.0.1") {
            return Err(AuthError::Protocol(
                "Custom token endpoints are restricted to 127.0.0.1 fixtures",
            ));
        }
        let _lock = self.store.lock(email).map_err(AuthError::Credentials)?;
        let json = self
            .store
            .load(email)
            .map_err(AuthError::Credentials)?
            .ok_or(AuthError::Protocol("Connect your Microsoft account first"))?;
        let mut record: Record = serde_json::from_str(json.expose_secret())?;
        self.refresh_microsoft_graph_at(email, &mut record, service, token_url)
    }

    pub(super) fn revoke_google(&self, record: &Record) -> Result<(), AuthError<C::Error>> {
        if !record.refresh_token.expose_secret().is_empty() {
            self.client()?
                .post("https://oauth2.googleapis.com/revoke")
                .form(&[("token", record.refresh_token.expose_secret())])
                .send()?
                .error_for_status()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn packaged_desktop_client_is_scoped_to_an_app_bundle() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let contents = dir.path().join("Moonmail.app/Contents");
        let exe = contents.join("MacOS/moonmail");
        assert!(packaged_google_client::<std::io::Error>(&exe)?.is_none());
        std::fs::create_dir_all(contents.join("Resources"))?;
        let path = contents.join("Resources/google-desktop-client.json");
        std::fs::write(
            &path,
            br#"{"installed":{"client_id":"test.apps.googleusercontent.com"}}"#,
        )?;
        assert!(packaged_google_client::<std::io::Error>(&exe)?.is_some());
        assert!(packaged_google_client::<std::io::Error>(&dir.path().join("moonmail"))?.is_none());
        std::fs::write(path, vec![b'a'; 65537])?;
        assert!(packaged_google_client::<std::io::Error>(&exe).is_err());
        Ok(())
    }

    #[test]
    fn imported_client_precedes_the_google_bundle_and_missing_clients_require_import() -> TestResult
    {
        let dir = tempfile::tempdir()?;
        let contents = dir.path().join("Moonmail.app/Contents");
        let resources = contents.join("Resources");
        std::fs::create_dir_all(&resources)?;
        let client_file = resources.join("google-desktop-client.json");
        let resolve = |provider, imported| {
            resolve_desktop_client::<std::io::Error>(provider, imported, || {
                Ok(contents.join("MacOS/moonmail"))
            })
        };
        assert!(matches!(
            resolve(Provider::Google, None),
            Err(AuthError::Protocol(_))
        ));
        std::fs::write(
            &client_file,
            br#"{"installed":{"client_id":"bundle.apps.googleusercontent.com"}}"#,
        )?;
        assert_eq!(
            resolve(Provider::Google, None)?.client_id,
            "bundle.apps.googleusercontent.com"
        );
        assert!(matches!(
            resolve(Provider::Microsoft, None),
            Err(AuthError::Protocol(_))
        ));
        assert!(matches!(
            resolve(Provider::Google, Some("invalid".into())),
            Err(AuthError::Json(_))
        ));
        std::fs::write(client_file, b"invalid")?;
        let imported = SecretString::from(r#"{"client_id":"imported.apps.googleusercontent.com"}"#);
        assert_eq!(
            resolve(Provider::Google, Some(imported))?.client_id,
            "imported.apps.googleusercontent.com"
        );
        Ok(())
    }

    #[test]
    fn refresh_keeps_google_refresh_token_and_accepts_rotation() -> TestResult {
        let mut record = Record {
            provider: "google".into(),
            resource: String::new(),
            refresh_token: "original".into(),
            refreshing: true,
            client_id: String::new(),
            client_secret: empty_secret(),
            password: empty_secret(),
            access_token: empty_secret(),
            expires_at: 0,
            graph_access_token: empty_secret(),
            graph_expires_at: 0,
        };
        let mut tokens: Tokens = serde_json::from_str(
            r#"{"access_token":"new","expires_in":3600,"token_type":"Bearer"}"#,
        )?;
        apply_tokens::<std::io::Error>(&mut record, &tokens, false)?;
        assert_eq!(record.refresh_token.expose_secret(), "original");
        assert!(!record.refreshing);
        tokens.refresh_token = "rotated".into();
        apply_tokens::<std::io::Error>(&mut record, &tokens, false)?;
        assert_eq!(record.refresh_token.expose_secret(), "rotated");
        assert!(apply_tokens::<std::io::Error>(&mut record, &tokens, true).is_err());
        tokens.scope = Some("https://mail.google.com/".into());
        apply_tokens::<std::io::Error>(&mut record, &tokens, true)?;
        record.provider = "google-calendar".into();
        assert!(apply_tokens::<std::io::Error>(&mut record, &tokens, true).is_err());
        tokens.scope = Some(CALENDAR_SCOPE.into());
        apply_tokens::<std::io::Error>(&mut record, &tokens, true)?;
        Ok(())
    }

    #[test]
    fn desktop_import_and_provider_bound_callbacks_reject_wrong_clients() -> TestResult {
        let client = parse_client::<std::io::Error>(Provider::Google, br#"{"installed":{"client_id":"synthetic.apps.googleusercontent.com","client_secret":"synthetic"}}"#)?;
        assert_eq!(client.client_secret.expose_secret(), "synthetic");
        assert!(
            parse_client::<std::io::Error>(Provider::Google, br#"{"web":{"client_id":"wrong"}}"#)
                .is_err()
        );
        assert!(
            parse_client::<std::io::Error>(Provider::Microsoft, br#"{"client_id":"not-a-uuid"}"#)
                .is_err()
        );
        let redirect = "http://127.0.0.1:54321/";
        assert!(matches!(
            parse_callback_for(
                "/?state=state&code=code",
                "state",
                redirect,
                Provider::Google
            ),
            Some(Callback::Code(_))
        ));
        for target in [
            "/?state=wrong&code=code",
            "/?state=state&code=code&error=denied",
            "/?state=state&code=code&iss=https://evil.example",
            "/wrong?state=state&code=code",
        ] {
            assert!(parse_callback_for(target, "state", redirect, Provider::Google).is_none());
        }
        Ok(())
    }
}
