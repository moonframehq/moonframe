//! Gmail REST v1 submission (`users.messages.send`), preserving `threadId`,
//! handling envelope-only Bcc recipients without mutating frozen blobs, and
//! using `SentCopy::Server` semantics.
use {
    crate::{
        Submission, SubmissionFailure, WriteAccess,
        gmail_rest::{
            COST_RAW, Client, GmailError, Lane, SendMessageResponse,
            client::json_body,
            types::{encode_raw, parse_addresses},
        },
    },
    mailparse::MailHeaderMap,
    reqwest::Method,
    serde_json::{Value, json},
    std::collections::HashSet,
};

#[derive(Debug, thiserror::Error)]
pub enum SubmissionError {
    #[error("Gmail submission was rejected before delivery")]
    Rejected(#[source] GmailError),
    #[error("Gmail submission outcome is uncertain; inspect Sent before retrying")]
    Unknown(#[source] GmailError),
}

impl Client {
    /// `users.messages.send` — send raw RFC 5322 bytes, optionally keeping the
    /// reply inside Gmail `thread_id`. Gmail automatically stores the Sent copy
    /// (`SentCopy::Server`). Requires `&WriteAccess`.
    pub fn send_raw(
        &self,
        access: &WriteAccess,
        raw: &[u8],
        thread_id: Option<&str>,
    ) -> Result<SendMessageResponse, SubmissionError> {
        let mut body = serde_json::Map::new();
        body.insert("raw".into(), json!(encode_raw(raw)));
        if let Some(tid) = thread_id.filter(|t| !t.is_empty()) {
            body.insert("threadId".into(), json!(tid));
        }
        // Never automatically retry `messages.send` on 429/503 or transport errors
        // because an interrupted response may have already delivered the message.
        let response = self
            .send_mutation(
                access,
                Method::POST,
                "/messages/send",
                &[],
                Some(&Value::Object(body)),
                Lane::Now,
                COST_RAW,
                false,
                &Self::dummy_stop,
            )
            .map_err(classify_send_error)?;
        json_body(response, 4 * 1024 * 1024).map_err(SubmissionError::Unknown)
    }
}

fn classify_send_error(error: GmailError) -> SubmissionError {
    match error {
        GmailError::Unauthorized
        | GmailError::Rejected
        | GmailError::NotFound
        | GmailError::ReadOnly
        | GmailError::Cancelled => SubmissionError::Rejected(error),
        other => SubmissionError::Unknown(other),
    }
}

/// Adapter implementing Moonmail's [`Submission`] trait for Gmail REST v1,
/// carrying an optional Gmail `threadId` so replies stay in the original thread.
pub struct GmailSubmission<'a> {
    client: &'a Client,
    thread_id: Option<String>,
    last_sent: Option<SendMessageResponse>,
}

impl<'a> GmailSubmission<'a> {
    pub fn new(client: &'a Client, thread_id: Option<String>) -> Self {
        Self {
            client,
            thread_id,
            last_sent: None,
        }
    }

    pub fn last_sent(&self) -> Option<&SendMessageResponse> {
        self.last_sent.as_ref()
    }
}

impl Submission for GmailSubmission<'_> {
    type Error = SubmissionError;

    fn failure(error: &Self::Error) -> SubmissionFailure {
        match error {
            SubmissionError::Rejected(_) => SubmissionFailure::NotSubmitted,
            SubmissionError::Unknown(_) => SubmissionFailure::Unknown,
        }
    }

    fn submit(
        &mut self,
        access: &WriteAccess,
        _sender: &str,
        recipients: &[String],
        raw: &[u8],
    ) -> Result<(), Self::Error> {
        let payload = attach_envelope_bcc(raw, recipients);
        let sent = self
            .client
            .send_raw(access, &payload, self.thread_id.as_deref())?;
        self.last_sent = Some(sent);
        Ok(())
    }
}

/// Extract `In-Reply-To` and `References` from frozen RFC 5322 bytes so
/// `delivery.rs` can resolve the Gmail `threadId` before calling `users.messages.send`.
pub(crate) fn reply_headers_from_raw(raw: &[u8]) -> (Option<String>, Vec<String>) {
    let Ok((headers, _)) = mailparse::parse_headers(raw) else {
        return (None, Vec::new());
    };
    let in_reply_to = headers
        .get_first_value("In-Reply-To")
        .and_then(|v| crate::gmail_rest::types::parse_message_id(&v));
    let references = headers
        .get_first_value("References")
        .map(|v| crate::gmail_rest::types::parse_references(&v))
        .unwrap_or_default();
    (in_reply_to, references)
}

/// Moonmail keeps Bcc solely in the durable SMTP envelope (`recipients`), never
/// in the frozen MIME blob. Gmail REST `messages.send` has no separate RCPT TO
/// envelope and strips `Bcc` on outbound delivery, so any envelope recipient
/// missing from `To`/`Cc` is attached as a `Bcc` header on the wire payload.
fn attach_envelope_bcc(raw: &[u8], recipients: &[String]) -> Vec<u8> {
    if recipients.is_empty() {
        return raw.to_vec();
    }
    let mut visible = HashSet::new();
    if let Ok((headers, _)) = mailparse::parse_headers(raw) {
        for field in ["To", "Cc", "Bcc"] {
            for value in headers.get_all_values(field) {
                for addr in parse_addresses(&value) {
                    visible.insert(addr.address.to_ascii_lowercase());
                }
            }
        }
    }
    let bcc: Vec<&str> = recipients
        .iter()
        .filter(|r| !r.contains(['\r', '\n', '\0']))
        .filter(|r| !visible.contains(&r.to_ascii_lowercase()))
        .map(String::as_str)
        .collect();
    if bcc.is_empty() {
        return raw.to_vec();
    }
    let header = format!("Bcc: {}\r\n", bcc.join(", "));
    let mut out = Vec::with_capacity(header.len() + raw.len());
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(raw);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bcc_header_is_added_only_for_envelope_only_recipients() {
        let raw = b"From: me@example.test\r\nTo: alice@example.test\r\nCc: bob@example.test\r\nSubject: Hi\r\n\r\nBody\r\n";
        let recipients = vec![
            "alice@example.test".into(),
            "bob@example.test".into(),
            "secret@example.test".into(),
        ];
        let payload = attach_envelope_bcc(raw, &recipients);
        let text = String::from_utf8_lossy(&payload);
        assert!(text.starts_with("Bcc: secret@example.test\r\n"));
        assert!(text.ends_with("Body\r\n"));

        let no_bcc = attach_envelope_bcc(raw, &["alice@example.test".into()]);
        assert_eq!(no_bcc, raw);
    }
}
