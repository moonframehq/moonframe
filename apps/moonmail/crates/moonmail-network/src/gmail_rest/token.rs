//! Single-flight OAuth 2.0 bearer token lifecycle for Gmail REST v1.
//! Every token remains wrapped in `secrecy::SecretString` and is never logged.
use {
    crate::{
        Account, Auth, Keychain, SecretString,
        gmail_rest::{GmailError, Result},
    },
    std::sync::{Arc, Condvar, Mutex},
};

/// Supplies and refreshes OAuth 2.0 access tokens.
pub trait TokenProvider: Send + Sync {
    /// Return the current access token (refreshing proactively if near expiry).
    fn current_token(&self) -> Result<SecretString>;
    /// Force a token refresh after an HTTP 401 response for `failed_token`.
    fn refresh_token(&self, failed_token: &SecretString) -> Result<SecretString>;
}

/// Static bearer token without refresh capability (used by `check_account` and tests).
pub struct StaticToken {
    token: SecretString,
}

impl StaticToken {
    pub fn new(token: SecretString) -> Self {
        Self { token }
    }
}

impl TokenProvider for StaticToken {
    fn current_token(&self) -> Result<SecretString> {
        Ok(self.token.clone())
    }

    fn refresh_token(&self, _failed_token: &SecretString) -> Result<SecretString> {
        Err(GmailError::Unauthorized)
    }
}

/// Production token provider backed by Moonmail's Keychain OAuth store.
pub struct AuthTokenProvider {
    account: Account,
}

impl AuthTokenProvider {
    pub fn new(account: Account) -> Self {
        Self { account }
    }
}

impl TokenProvider for AuthTokenProvider {
    fn current_token(&self) -> Result<SecretString> {
        let secret = Auth::new(Keychain)
            .credentials_for(&self.account)
            .map_err(|_| GmailError::Unauthorized)?;
        if !secret.bearer {
            return Err(GmailError::Unauthorized);
        }
        Ok(secret.value)
    }

    fn refresh_token(&self, _failed_token: &SecretString) -> Result<SecretString> {
        let secret = Auth::new(Keychain)
            .refresh_for(&self.account)
            .map_err(|_| GmailError::Unauthorized)?;
        if !secret.bearer {
            return Err(GmailError::Unauthorized);
        }
        Ok(secret.value)
    }
}

struct TokenState {
    cached: Option<SecretString>,
    generation: u64,
    refreshing: bool,
    last_refresh_failed: bool,
}

/// Single-flight coordinator ensuring concurrent HTTP 401s trigger at most one
/// OAuth token refresh while other callers wait and reuse the refreshed token.
pub struct SingleFlightToken {
    provider: Arc<dyn TokenProvider>,
    state: Mutex<TokenState>,
    wakeup: Condvar,
}

impl SingleFlightToken {
    pub fn new(provider: Arc<dyn TokenProvider>) -> Self {
        Self {
            provider,
            state: Mutex::new(TokenState {
                cached: None,
                generation: 0,
                refreshing: false,
                last_refresh_failed: false,
            }),
            wakeup: Condvar::new(),
        }
    }

    pub fn from_static(token: SecretString) -> Self {
        Self::new(Arc::new(StaticToken::new(token)))
    }

    /// Return `(token, generation)`. Uses cached token if present, otherwise fetches from provider.
    pub fn acquire(&self) -> Result<(SecretString, u64)> {
        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            while guard.refreshing {
                guard = self
                    .wakeup
                    .wait(guard)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            if let Some(token) = &guard.cached {
                return Ok((token.clone(), guard.generation));
            }
        }
        let fresh = self.provider.current_token()?;
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.cached = Some(fresh.clone());
        Ok((fresh, guard.generation))
    }

    /// Coordinate a single-flight refresh after an HTTP 401 using `failed_generation`.
    /// Callers whose `failed_generation` is already superseded receive the fresh token
    /// without invoking `TokenProvider::refresh_token` a second time.
    pub fn refresh_after_unauthorized(
        &self,
        failed_generation: u64,
        failed_token: &SecretString,
    ) -> Result<(SecretString, u64)> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            if guard.generation > failed_generation
                && let Some(token) = &guard.cached
            {
                return Ok((token.clone(), guard.generation));
            }
            if !guard.refreshing {
                guard.refreshing = true;
                guard.last_refresh_failed = false;
                break;
            }
            guard = self
                .wakeup
                .wait(guard)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.generation > failed_generation
                && let Some(token) = &guard.cached
            {
                return Ok((token.clone(), guard.generation));
            }
            if !guard.refreshing && guard.last_refresh_failed {
                return Err(GmailError::Unauthorized);
            }
        }
        drop(guard);

        // Guard ensures `refreshing` is always cleared even if provider unwinds.
        struct RefreshGuard<'a>(&'a SingleFlightToken, bool);
        impl Drop for RefreshGuard<'_> {
            fn drop(&mut self) {
                if self.1 {
                    let mut guard = self
                        .0
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    guard.refreshing = false;
                    guard.last_refresh_failed = true;
                    self.0.wakeup.notify_all();
                }
            }
        }
        let mut reset = RefreshGuard(self, true);
        let refreshed = self.provider.refresh_token(failed_token);
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.refreshing = false;
        reset.1 = false;
        match refreshed {
            Ok(token) => {
                guard.generation = guard.generation.saturating_add(1);
                guard.cached = Some(token.clone());
                guard.last_refresh_failed = false;
                let generation = guard.generation;
                self.wakeup.notify_all();
                Ok((token, generation))
            },
            Err(error) => {
                guard.cached = None;
                guard.last_refresh_failed = true;
                self.wakeup.notify_all();
                Err(error)
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::ExposeSecret,
        std::{
            sync::atomic::{AtomicUsize, Ordering},
            time::Duration,
        },
    };

    struct CountingProvider {
        refreshes: AtomicUsize,
    }

    impl TokenProvider for CountingProvider {
        fn current_token(&self) -> Result<SecretString> {
            Ok(SecretString::from("expired-token"))
        }

        fn refresh_token(&self, _failed: &SecretString) -> Result<SecretString> {
            std::thread::sleep(Duration::from_millis(40));
            let n = self.refreshes.fetch_add(1, Ordering::AcqRel) + 1;
            Ok(SecretString::from(format!("fresh-token-{n}")))
        }
    }

    #[test]
    fn concurrent_401_triggers_exactly_one_refresh() -> Result<()> {
        let provider = Arc::new(CountingProvider {
            refreshes: AtomicUsize::new(0),
        });
        let single_flight = Arc::new(SingleFlightToken::new(provider.clone()));
        let (initial, gen0) = single_flight.acquire()?;
        assert_eq!(initial.expose_secret(), "expired-token");

        let mut handles = Vec::new();
        for _ in 0..4 {
            let sf = Arc::clone(&single_flight);
            let tok = initial.clone();
            handles.push(std::thread::spawn(move || {
                sf.refresh_after_unauthorized(gen0, &tok)
            }));
        }
        for handle in handles {
            let (token, gen1) = handle.join().map_err(|_| GmailError::Protocol)??;
            assert_eq!(token.expose_secret(), "fresh-token-1");
            assert_eq!(gen1, gen0 + 1);
        }
        assert_eq!(provider.refreshes.load(Ordering::Acquire), 1);
        Ok(())
    }
}
