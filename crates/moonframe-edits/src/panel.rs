//! Panel tokens. A file to open or save is named only with a token this
//! provider made, from the system's randomness, for the mod that asked, and
//! sent to that mod alone. The mod puts it in its `app:pick` panel's reply,
//! so a path comes with it only from that panel: another mod, which never
//! sees the token, cannot forge a panel's answer, and one it plants in the
//! mod is not one this provider made.

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

use {crate::Edits, moonframe_core::Data, moonframe_providers::native::Handle, serde_json::Value};

/// The panel a mod asked for, and the token its file must come with.
#[derive(Debug, Default)]
pub(crate) struct Panel {
    kind: String,
    token: String,
}

/// 128 bits from the system, as hex.
fn token() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| format!("no randomness for a panel: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl Edits {
    /// `{ panel = "open" | "save" }` from a mod in `files`: a token for the
    /// file its panel will name, sent back to it as `{ panel, token }`. A
    /// new ask replaces the last.
    pub(crate) fn ask_panel(
        &mut self,
        host: &Handle,
        from: &str,
        kind: &str,
    ) -> Result<(), String> {
        if kind != "open" && kind != "save" {
            return Err(format!("a panel opens or saves, not `{kind}`"));
        }
        let mod_name = moonframe_providers::owner(from);
        if !self.files.allows(from) {
            return Err(format!("`{mod_name}` isn't in the edit provider's files"));
        }
        let reply = self.issue_panel(kind)?;
        host.send_to_origin(host.origin(), mod_name, reply);
        Ok(())
    }

    pub(super) fn issue_panel(&mut self, kind: &str) -> Result<Data, String> {
        let token = token()?;
        let reply = Data::map([
            ("panel", Data::String(kind.to_owned())),
            ("token", Data::String(token.clone())),
        ]);
        self.panel = Some(Panel {
            kind: kind.to_owned(),
            token,
        });
        Ok(reply)
    }

    /// Whether `message`, naming a file to `kind` ("open" or "save"),
    /// brings the token made for that panel. The token goes either way: one
    /// guess a panel.
    pub(crate) fn redeem(&mut self, kind: &str, message: &Value) -> Result<(), String> {
        let given = message.get("token").and_then(Value::as_str);
        match self.panel.take() {
            Some(panel) if panel.kind == kind && Some(panel.token.as_str()) == given => Ok(()),
            _ => Err(format!(
                "a file to {kind} comes only from a panel's answer, with the token the edit provider made for it"
            )),
        }
    }
}
