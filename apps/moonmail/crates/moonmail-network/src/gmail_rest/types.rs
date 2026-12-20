//! Serde wire types and header/base64url helpers for the Gmail REST v1 API.
use {
    crate::gmail_rest::{GmailError, GmailLabel, Result},
    base64::Engine,
    moonmail_core::MailboxAddress,
    serde::Deserialize,
    std::collections::HashMap,
};

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub email_address: String,
    pub history_id: String,
    #[serde(default)]
    pub messages_total: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelListResponse {
    #[serde(default)]
    pub labels: Vec<GmailLabel>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageRef {
    pub id: String,
    #[serde(default)]
    pub thread_id: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageListResponse {
    #[serde(default)]
    pub messages: Vec<MessageRef>,
    #[serde(default)]
    pub next_page_token: Option<String>,
    #[serde(default)]
    pub result_size_estimate: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Header {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagePayload {
    #[serde(default)]
    pub headers: Vec<Header>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageResource {
    pub id: String,
    #[serde(default)]
    pub thread_id: String,
    #[serde(default)]
    pub label_ids: Vec<String>,
    #[serde(default)]
    pub snippet: String,
    #[serde(default)]
    pub history_id: Option<String>,
    #[serde(default)]
    pub internal_date: Option<String>,
    #[serde(default)]
    pub size_estimate: Option<u64>,
    #[serde(default)]
    pub payload: Option<MessagePayload>,
    #[serde(default)]
    pub raw: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryMessageEvent {
    pub message: MessageRef,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryLabelEvent {
    pub message: MessageRef,
    #[serde(default)]
    pub label_ids: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryRecord {
    pub id: String,
    #[serde(default)]
    pub messages_added: Vec<HistoryMessageEvent>,
    #[serde(default)]
    pub messages_deleted: Vec<HistoryMessageEvent>,
    #[serde(default)]
    pub labels_added: Vec<HistoryLabelEvent>,
    #[serde(default)]
    pub labels_removed: Vec<HistoryLabelEvent>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryListResponse {
    #[serde(default)]
    pub history: Vec<HistoryRecord>,
    #[serde(default)]
    pub next_page_token: Option<String>,
    #[serde(default)]
    pub history_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftMessage {
    pub id: String,
    #[serde(default)]
    pub thread_id: String,
    #[serde(default)]
    pub raw: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftResource {
    pub id: String,
    #[serde(default)]
    pub message: Option<DraftMessage>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftListResponse {
    #[serde(default)]
    pub drafts: Vec<DraftResource>,
    #[serde(default)]
    pub next_page_token: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendMessageResponse {
    pub id: String,
    #[serde(default)]
    pub thread_id: String,
    #[serde(default)]
    pub label_ids: Vec<String>,
}

/// Encode raw RFC 5322 bytes into URL-safe base64 without padding, as required
/// by Gmail REST v1 `messages.send` and `drafts.*`.
pub(crate) fn encode_raw(raw: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw)
}

/// Decode Gmail's URL-safe base64 `raw` field (accepting optional `=` padding)
/// back to exact original RFC 5322 bytes.
pub(crate) fn decode_raw(encoded: &str) -> Result<Vec<u8>> {
    let trimmed = encoded.trim().trim_end_matches('=');
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(trimmed)
        .map_err(|_| GmailError::Protocol)
}

/// Parse an address header (e.g. `From`, `To`, `Cc`, `Reply-To`) into Moonmail addresses.
pub(crate) fn parse_addresses(raw: &str) -> Vec<MailboxAddress> {
    let Ok(parsed) = mailparse::addrparse(raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in parsed.iter() {
        match item {
            mailparse::MailAddr::Single(single) => {
                if !single.addr.is_empty() {
                    out.push(MailboxAddress {
                        name: single.display_name.clone().filter(|n| !n.is_empty()),
                        address: single.addr.clone(),
                    });
                }
            },
            mailparse::MailAddr::Group(group) => {
                for single in &group.addrs {
                    if !single.addr.is_empty() {
                        out.push(MailboxAddress {
                            name: single.display_name.clone().filter(|n| !n.is_empty()),
                            address: single.addr.clone(),
                        });
                    }
                }
            },
        }
    }
    out
}

/// Parse a `Message-ID` / `In-Reply-To` header value into a bare ID without angle brackets.
pub(crate) fn parse_message_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let (Some(start), Some(end)) = (trimmed.find('<'), trimmed.find('>'))
        && end > start + 1
    {
        return Some(trimmed[start + 1..end].trim().to_owned());
    }
    let bare = trimmed.trim_matches(['<', '>']).trim();
    (!bare.is_empty()).then(|| bare.to_owned())
}

/// Parse a `References` header into an ordered list of bare message IDs.
pub(crate) fn parse_references(raw: &str) -> Vec<String> {
    let mut refs = Vec::new();
    let mut rest = raw;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('>') else {
            break;
        };
        let id = rest[..end].trim();
        if !id.is_empty() && !refs.iter().any(|existing| existing == id) {
            refs.push(id.to_owned());
        }
        rest = &rest[end + 1..];
    }
    refs
}

/// Parse an RFC 2822 `Date` header into Unix seconds.
pub(crate) fn parse_date(raw: &str) -> Option<i64> {
    mailparse::dateparse(raw).ok()
}

/// Build a case-insensitive header lookup map from a Gmail metadata payload.
pub(crate) fn header_map(message: &MessageResource) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Some(payload) = &message.payload {
        for header in &payload.headers {
            map.entry(header.name.to_ascii_lowercase())
                .or_insert_with(|| header.value.clone());
        }
    }
    map
}

/// Convert a Gmail `MessageResource` (from `format=metadata`) into Moonmail's
/// metadata-only store record.
pub(crate) fn to_store_metadata(
    message: &MessageResource,
    uid: u32,
    folder_map: &HashMap<String, i64>,
) -> moonmail_store::GmailRestMetadata {
    let headers = header_map(message);
    let from = headers
        .get("from")
        .map(|v| parse_addresses(v))
        .unwrap_or_default();
    let to = headers
        .get("to")
        .map(|v| parse_addresses(v))
        .unwrap_or_default();
    let cc = headers
        .get("cc")
        .map(|v| parse_addresses(v))
        .unwrap_or_default();
    let reply_to = headers
        .get("reply-to")
        .map(|v| parse_addresses(v))
        .unwrap_or_default();
    let sender = from
        .first()
        .map(|a| a.name.as_deref().unwrap_or(&a.address).to_owned())
        .unwrap_or_else(|| "Unknown sender".to_owned());
    let address = from.first().map(|a| a.address.clone()).unwrap_or_default();
    let recipients = to
        .iter()
        .map(|a| a.address.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let subject = headers
        .get("subject")
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "(No subject)".to_owned());
    let received_at = message
        .internal_date
        .as_deref()
        .and_then(|ms| ms.parse::<i64>().ok())
        .map(|ms| ms / 1000)
        .unwrap_or(0);
    let header_date = headers.get("date").and_then(|d| parse_date(d));
    let date = header_date.unwrap_or(received_at);
    let rfc_id = headers.get("message-id").and_then(|v| parse_message_id(v));
    let in_reply_to = headers.get("in-reply-to").and_then(|v| parse_message_id(v));
    let references = headers
        .get("references")
        .map(|v| parse_references(v))
        .unwrap_or_default();
    let (folders, seen, flagged) =
        crate::gmail_rest::labels::resolve_message_labels(&message.label_ids, folder_map);
    moonmail_store::GmailRestMetadata {
        remote_id: message.id.clone(),
        thread_id: message.thread_id.clone(),
        uid,
        subject,
        sender,
        address,
        recipients,
        from,
        to,
        cc,
        reply_to,
        date,
        header_date,
        received_at,
        snippet: message.snippet.clone(),
        rfc_id,
        in_reply_to,
        references,
        labels: message.label_ids.clone(),
        folders,
        seen,
        flagged,
    }
}
