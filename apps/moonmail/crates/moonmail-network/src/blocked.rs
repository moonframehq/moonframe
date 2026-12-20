//! Typed provider/administrator service blocks.
//!
//! A blocked service is paused independently without infinite retry loops:
//! for example, a blocked submission or calendar service does not stop mail
//! sync on the same account.
use {
    serde::{Deserialize, Serialize},
    std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    },
};

/// Independently pausable account service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    Mail,
    Submit,
    Calendar,
}

impl std::fmt::Display for Service {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Mail => f.write_str("mail"),
            Self::Submit => f.write_str("submission"),
            Self::Calendar => f.write_str("calendar"),
        }
    }
}

/// Specific protocol-verified reason a provider or administrator disabled a service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockedReason {
    /// Microsoft Entra tenant requires admin consent (`AADSTS65001` or `consent_required`).
    AdminConsent,
    /// SMTP AUTH is disabled for the tenant or mailbox (`535 5.7.139`).
    SmtpAuthOff,
}

impl std::fmt::Display for BlockedReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AdminConsent => {
                f.write_str("Microsoft administrator consent is required for this service")
            },
            Self::SmtpAuthOff => f.write_str("SMTP AUTH is disabled for this mailbox or tenant"),
        }
    }
}

/// Typed error indicating that a specific service is blocked and must not be
/// retried automatically until the user resolves it or explicitly retries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{reason}")]
pub struct BlockedError {
    pub service: Service,
    pub reason: BlockedReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help_url: Option<String>,
}

impl BlockedError {
    pub fn admin_consent(service: Service, client_id: Option<&str>) -> Self {
        Self {
            service,
            reason: BlockedReason::AdminConsent,
            help_url: client_id.filter(|id| !id.is_empty()).map(admin_consent_url),
        }
    }

    pub fn smtp_auth_off() -> Self {
        Self {
            service: Service::Submit,
            reason: BlockedReason::SmtpAuthOff,
            help_url: None,
        }
    }
}

/// Microsoft Entra admin consent page for a registered desktop application.
pub fn admin_consent_url(client_id: &str) -> String {
    format!("https://login.microsoftonline.com/common/adminconsent?client_id={client_id}")
}

/// Detect Microsoft `AADSTS65001` or `consent_required` in an OAuth error payload.
pub fn is_microsoft_admin_consent_json(body: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return body.contains("AADSTS65001");
    };
    let error = value["error"].as_str().unwrap_or("");
    let suberror = value["suberror"].as_str().unwrap_or("");
    let description = value["error_description"].as_str().unwrap_or("");
    let has_code_65001 = value["error_codes"]
        .as_array()
        .is_some_and(|codes| codes.iter().any(|c| c.as_u64() == Some(65001)));
    has_code_65001
        || error.eq_ignore_ascii_case("consent_required")
        || suberror.eq_ignore_ascii_case("consent_required")
        || description.contains("AADSTS65001")
}

/// Detect Microsoft 365 SMTP AUTH disabled reply (`535` + enhanced status `5.7.139`).
pub fn is_smtp_auth_off(code: u16, detail: &str) -> bool {
    code == 535 && detail.contains("5.7.139")
}

/// In-memory per-service block state so blocking one service (e.g. `Calendar`
/// or `Submit`) pauses only that service while leaving the others running.
#[derive(Clone, Default)]
pub struct ServiceBlockTracker {
    blocked: Arc<Mutex<HashMap<(String, Service), BlockedError>>>,
}

impl ServiceBlockTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&self, account: &str, block: BlockedError) {
        if let Ok(mut map) = self.blocked.lock() {
            map.insert((account.to_owned(), block.service), block);
        }
    }

    pub fn get(&self, account: &str, service: Service) -> Option<BlockedError> {
        self.blocked
            .lock()
            .ok()
            .and_then(|map| map.get(&(account.to_owned(), service)).cloned())
    }

    pub fn is_blocked(&self, account: &str, service: Service) -> bool {
        self.get(account, service).is_some()
    }

    /// Clear the block on one service when the user explicitly retries it.
    pub fn clear(&self, account: &str, service: Service) {
        if let Ok(mut map) = self.blocked.lock() {
            map.remove(&(account.to_owned(), service));
        }
    }

    /// Clear all blocked services for an account (e.g. on disconnect or reconnect).
    pub fn clear_account(&self, account: &str) {
        if let Ok(mut map) = self.blocked.lock() {
            map.retain(|(email, _), _| email != account);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_microsoft_admin_consent_signals() {
        assert!(is_microsoft_admin_consent_json(
            r#"{"error":"invalid_grant","error_codes":[65001],"error_description":"AADSTS65001: The user or administrator has not consented"}"#
        ));
        assert!(is_microsoft_admin_consent_json(
            r#"{"error":"interaction_required","suberror":"consent_required"}"#
        ));
        assert!(is_microsoft_admin_consent_json(
            r#"{"error":"consent_required"}"#
        ));
        assert!(!is_microsoft_admin_consent_json(
            r#"{"error":"invalid_grant","error_codes":[70000]}"#
        ));
    }

    #[test]
    fn detects_smtp_auth_off_only_on_535_5_7_139() {
        assert!(is_smtp_auth_off(
            535,
            "5.7.139 Authentication unsuccessful, SmtpClientAuthentication is disabled for the Tenant."
        ));
        assert!(!is_smtp_auth_off(
            535,
            "5.7.8 Authentication credentials invalid"
        ));
        assert!(!is_smtp_auth_off(550, "5.7.139 Not an auth reply"));
    }

    #[test]
    fn tracker_isolates_blocks_per_service() {
        let tracker = ServiceBlockTracker::new();
        tracker.record(
            "me@contoso.test",
            BlockedError::admin_consent(
                Service::Calendar,
                Some("00000000-0000-0000-0000-000000000001"),
            ),
        );
        assert!(tracker.is_blocked("me@contoso.test", Service::Calendar));
        assert!(!tracker.is_blocked("me@contoso.test", Service::Mail));
        assert!(!tracker.is_blocked("me@contoso.test", Service::Submit));
        tracker.clear("me@contoso.test", Service::Calendar);
        assert!(!tracker.is_blocked("me@contoso.test", Service::Calendar));
    }
}
