//! Codex's picker visibility and priority are specific to the signed-in account.
//! Moonkit's generic model list drops those two fields.
use {super::*, reqwest::header::HeaderValue, std::collections::HashSet};

pub(crate) struct Account {
    pub endpoint: Endpoint,
    pub catalog: Catalog,
}

pub(crate) struct Catalog(reqwest::RequestBuilder);

impl Account {
    pub(super) fn new(client: Client, base: &str, account: &str, token: &str) -> Result<Self> {
        let endpoint = Endpoint::new("openai-codex", base, Some(token))
            .and_then(|ep| ep.with_preset("openai-codex").with_codex_account(account))
            .map_err(|_| INVALID)?;
        let mut id = HeaderValue::from_str(account).map_err(|_| INVALID)?;
        id.set_sensitive(true);
        let catalog = client
            .get(format!("{base}/models?client_version=1.0.0"))
            .bearer_auth(token)
            .header("chatgpt-account-id", id)
            .header("originator", "pi")
            .header("OpenAI-Beta", "responses=experimental")
            .timeout(Duration::from_secs(15));
        Ok(Self {
            endpoint,
            catalog: Catalog(catalog),
        })
    }
}

const UNAVAILABLE: &str = "Could not load Codex models";
const EMPTY: &str = "No visible Codex models";

#[derive(Deserialize)]
struct Listing {
    models: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    slug: String,
    visibility: Option<String>,
    priority: Option<i64>,
}

impl Listing {
    fn visible(mut self) -> Result<Vec<String>> {
        self.models
            .sort_by_key(|model| model.priority.unwrap_or(i64::MAX));
        let mut seen = HashSet::new();
        let ids: Vec<_> = self
            .models
            .iter()
            .filter(|m| m.visibility.as_deref().is_none_or(|v| v == "list"))
            .map(|m| m.slug.as_str())
            .filter(|id| {
                (1..=160).contains(&id.len())
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.:/".contains(&b))
            })
            .filter(|id| seen.insert(*id))
            .map(str::to_owned)
            .collect();
        if ids.is_empty() {
            return Err(EMPTY);
        }
        Ok(ids)
    }
}

impl Catalog {
    pub(crate) async fn load(&self) -> Result<Vec<String>> {
        let response = self
            .0
            .try_clone()
            .ok_or(UNAVAILABLE)?
            .send()
            .await
            .map_err(|_| UNAVAILABLE)?;
        match response.status() {
            StatusCode::UNAUTHORIZED => return Err("Sign in via lm --codex --temporary"),
            StatusCode::FORBIDDEN => return Err("Account denied Codex model access"),
            status if status.is_success() => {},
            _ => return Err(UNAVAILABLE),
        }
        // The catalog can include long instructions for every model.
        decode_bounded::<Listing>(response, 8 << 20)
            .await
            .map_err(|_| UNAVAILABLE)?
            .visible()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority_and_visibility_are_authoritative_for_chatgpt() {
        let listing: Listing = serde_json::from_value(json!({"models":[
            {"slug":"hidden","visibility":"hide","priority":0},
            {"slug":"internal","visibility":"none","priority":0},
            {"slug":"bad\ntext","priority":0},
            {"slug":"other","visibility":"list","priority":2},
            {"slug":"preferred","visibility":"list","priority":1,"supported_in_api":false},
            {"slug":"preferred","priority":3}
        ]}))
        .unwrap();
        assert_eq!(listing.visible().unwrap(), ["preferred", "other"]);
        assert_eq!(Listing { models: Vec::new() }.visible(), Err(EMPTY));
    }
}
