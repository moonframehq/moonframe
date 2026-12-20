//! Per-agent API keys, per-account capability grants, and reversible action
//! records stored in `archive.sqlite3`.
//!
//! Raw agent keys (`mmk_*`) are generated from OS randomness, returned once in
//! [`secrecy::SecretString`], and never stored or logged; only their SHA-256
//! digests and non-reversible fingerprints are persisted.

use {
    crate::{Archive, Error, Result},
    base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD},
    rusqlite::{OptionalExtension, params},
    secrecy::{ExposeSecret, SecretString},
    serde::{Deserialize, Serialize},
    sha2::{Digest, Sha256},
    std::collections::BTreeMap,
};

mod actions;
pub use actions::StoreUndoOp;
pub(crate) use actions::insert_agent_action_in_tx;

/// Prefix for every Moonmail agent API key.
pub const AGENT_KEY_PREFIX: &str = "mmk_";
/// Total length of a valid `mmk_` key (`mmk_` + 32 URL-safe base64 chars = 192 bits).
const AGENT_KEY_LEN: usize = 36;
/// Prefix for typed agent action IDs.
pub const ACTION_ID_PREFIX: &str = "act_";

/// Individual capability bits granted per account to an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Read,
    Flags,
    Move,
    Trash,
    Draft,
    Send,
    Rules,
    Folders,
    CalendarRead,
    CalendarWrite,
}

impl Capability {
    pub const ALL: &[Self] = &[
        Self::Read,
        Self::Flags,
        Self::Move,
        Self::Trash,
        Self::Draft,
        Self::Send,
        Self::Rules,
        Self::Folders,
        Self::CalendarRead,
        Self::CalendarWrite,
    ];

    pub const fn bit(self) -> u32 {
        match self {
            Self::Read => 1 << 0,
            Self::Flags => 1 << 1,
            Self::Move => 1 << 2,
            Self::Trash => 1 << 3,
            Self::Draft => 1 << 4,
            Self::Send => 1 << 5,
            Self::Rules => 1 << 6,
            Self::Folders => 1 << 7,
            Self::CalendarRead => 1 << 8,
            Self::CalendarWrite => 1 << 9,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Flags => "flags",
            Self::Move => "move",
            Self::Trash => "trash",
            Self::Draft => "draft",
            Self::Send => "send",
            Self::Rules => "rules",
            Self::Folders => "folders",
            Self::CalendarRead => "calendar_read",
            Self::CalendarWrite => "calendar_write",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "read" => Some(Self::Read),
            "flags" => Some(Self::Flags),
            "move" => Some(Self::Move),
            "trash" => Some(Self::Trash),
            "draft" => Some(Self::Draft),
            "send" => Some(Self::Send),
            "rules" => Some(Self::Rules),
            "folders" => Some(Self::Folders),
            "calendar_read" => Some(Self::CalendarRead),
            "calendar_write" => Some(Self::CalendarWrite),
            _ => None,
        }
    }

    /// Base capability required for this capability to take effect.
    /// Mail actions require `read`; calendar writes require `calendar_read`.
    pub const fn base(self) -> Option<Self> {
        match self {
            Self::Flags
            | Self::Move
            | Self::Trash
            | Self::Draft
            | Self::Send
            | Self::Rules
            | Self::Folders => Some(Self::Read),
            Self::CalendarWrite => Some(Self::CalendarRead),
            Self::Read | Self::CalendarRead => None,
        }
    }
}

const MAIL_WRITE_MASK: u32 = Capability::Flags.bit()
    | Capability::Move.bit()
    | Capability::Trash.bit()
    | Capability::Draft.bit()
    | Capability::Send.bit()
    | Capability::Rules.bit()
    | Capability::Folders.bit();

const ALL_MASK: u32 = Capability::Read.bit()
    | MAIL_WRITE_MASK
    | Capability::CalendarRead.bit()
    | Capability::CalendarWrite.bit();

/// Bitmask of per-account capabilities.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CapabilitySet(u32);

impl CapabilitySet {
    pub const EMPTY: Self = Self(0);
    pub const READ_ONLY: Self = Self(Capability::Read.bit() | Capability::CalendarRead.bit());
    pub const READ_AND_ORGANIZE: Self = Self(
        Capability::Read.bit()
            | Capability::Flags.bit()
            | Capability::Move.bit()
            | Capability::Trash.bit()
            | Capability::Rules.bit()
            | Capability::Folders.bit()
            | Capability::CalendarRead.bit(),
    );
    pub const FULL: Self = Self(ALL_MASK);

    pub const fn from_bits(bits: u32) -> Self {
        Self(bits & ALL_MASK)
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Mask out dependent capabilities when their base (`read` or `calendar_read`) is off.
    pub const fn effective(self) -> Self {
        let mut bits = self.0 & ALL_MASK;
        if (bits & Capability::Read.bit()) == 0 {
            bits &= !MAIL_WRITE_MASK;
        }
        if (bits & Capability::CalendarRead.bit()) == 0 {
            bits &= !Capability::CalendarWrite.bit();
        }
        Self(bits)
    }

    /// True if `cap` is effectively granted (respecting base capabilities).
    pub const fn has(self, cap: Capability) -> bool {
        (self.effective().0 & cap.bit()) != 0
    }

    /// True if the raw bit for `cap` is stored (ignoring base gating).
    pub const fn raw_has(self, cap: Capability) -> bool {
        (self.0 & cap.bit()) != 0
    }

    pub const fn with(self, cap: Capability, enabled: bool) -> Self {
        if enabled {
            Self((self.0 | cap.bit()) & ALL_MASK)
        } else {
            Self(self.0 & !cap.bit())
        }
    }

    pub fn effective_names(self) -> Vec<&'static str> {
        let eff = self.effective();
        Capability::ALL
            .iter()
            .copied()
            .filter(|cap| (eff.0 & cap.bit()) != 0)
            .map(Capability::as_str)
            .collect()
    }

    pub fn raw_names(self) -> Vec<&'static str> {
        Capability::ALL
            .iter()
            .copied()
            .filter(|cap| self.raw_has(*cap))
            .map(Capability::as_str)
            .collect()
    }
}

/// Named capability presets for quick agent setup. Default is `ReadOnly`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentPreset {
    #[default]
    ReadOnly,
    ReadAndOrganize,
    Full,
    Custom,
}

impl AgentPreset {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::ReadAndOrganize => "read_and_organize",
            Self::Full => "full",
            Self::Custom => "custom",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "read_only" | "read-only" | "readonly" => Some(Self::ReadOnly),
            "read_and_organize" | "read-and-organize" | "organize" => Some(Self::ReadAndOrganize),
            "full" | "everything" | "all" => Some(Self::Full),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    pub const fn capabilities(self) -> Option<CapabilitySet> {
        match self {
            Self::ReadOnly => Some(CapabilitySet::READ_ONLY),
            Self::ReadAndOrganize => Some(CapabilitySet::READ_AND_ORGANIZE),
            Self::Full => Some(CapabilitySet::FULL),
            Self::Custom => None,
        }
    }
}

/// Stored agent metadata and per-account permissions (never holds the raw key).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AgentRecord {
    pub id: String,
    pub name: String,
    pub key_fingerprint: String,
    pub preset: AgentPreset,
    pub created_at: i64,
    pub rotated_at: i64,
    pub last_used_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub permissions: BTreeMap<String, CapabilitySet>,
}

impl AgentRecord {
    pub fn is_active(&self) -> bool {
        self.revoked_at.is_none()
    }

    /// Stored (raw) capability mask applying to `account`, falling back to the
    /// `"*"` wildcard grant when no explicit per-account row exists.
    pub fn stored_capabilities_for(&self, account: &str) -> CapabilitySet {
        self.permissions
            .get(account)
            .or_else(|| self.permissions.get("*"))
            .copied()
            .unwrap_or(CapabilitySet::EMPTY)
    }

    /// Effective capabilities for `account`; defaults to empty (deny) for
    /// unconfigured accounts unless a `"*"` wildcard was explicitly granted.
    pub fn capabilities_for(&self, account: &str) -> CapabilitySet {
        self.stored_capabilities_for(account).effective()
    }

    pub fn allows(&self, account: &str, cap: Capability) -> bool {
        self.is_active() && self.capabilities_for(account).has(cap)
    }

    pub fn allows_any_account(&self, cap: Capability) -> bool {
        self.is_active()
            && self
                .permissions
                .values()
                .any(|caps| caps.effective().has(cap))
    }

    pub fn allowed_accounts(&self, cap: Capability) -> Vec<&str> {
        if !self.is_active() {
            return Vec::new();
        }
        self.permissions
            .iter()
            .filter(|(_, caps)| caps.effective().has(cap))
            .map(|(account, _)| account.as_str())
            .collect()
    }
}

/// One recorded agent mutation, optionally carrying structured undo data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AgentActionRecord {
    pub action_id: String,
    pub activity_id: i64,
    pub agent_id: Option<String>,
    pub tool: String,
    pub account: String,
    pub reversible: bool,
    pub undo_payload: Option<String>,
    pub undone_at: Option<i64>,
    pub undone_by: Option<String>,
}

/// Validate `mmk_*` key format before touching the database.
pub fn valid_key_shape(raw: &str) -> bool {
    raw.len() == AGENT_KEY_LEN
        && raw.starts_with(AGENT_KEY_PREFIX)
        && raw[AGENT_KEY_PREFIX.len()..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Validate `act_*` action ID format.
pub fn valid_action_id(raw: &str) -> bool {
    raw.len() == ACTION_ID_PREFIX.len() + 16
        && raw.starts_with(ACTION_ID_PREFIX)
        && raw[ACTION_ID_PREFIX.len()..]
            .bytes()
            .all(|b| b.is_ascii_hexdigit())
}

/// Generate a fresh 192-bit random `mmk_*` secret key using OS CSPRNG.
pub fn generate_agent_key() -> SecretString {
    let mut hasher = Sha256::new();
    for _ in 0..3 {
        hasher.update(uuid::Uuid::new_v4().as_bytes());
    }
    let digest = hasher.finalize();
    let encoded = URL_SAFE_NO_PAD.encode(&digest[..24]);
    SecretString::from(format!("{AGENT_KEY_PREFIX}{encoded}"))
}

/// SHA-256 hex digest of an agent key (the only representation stored in SQLite).
pub fn hash_agent_key(secret: &SecretString) -> String {
    let digest = Sha256::digest(secret.expose_secret().as_bytes());
    hex_lower(&digest)
}

fn fingerprint_from_hash(key_hash: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"moonmail-agent-fp:");
    hasher.update(key_hash.as_bytes());
    let digest = hasher.finalize();
    hex_lower(&digest[..4])
}

fn generate_prefixed_id(prefix: &str) -> String {
    let bytes = uuid::Uuid::new_v4();
    let hex = hex_lower(&bytes.as_bytes()[..8]);
    format!("{prefix}{hex}")
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn validate_agent_name(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || trimmed.chars().any(char::is_control)
        || trimmed.starts_with("agt_")
    {
        return Err(Error::Invalid(
            "Agent name must be 1..=64 printable characters and not start with `agt_`",
        ));
    }
    Ok(trimmed.to_owned())
}

impl Archive {
    /// Whether agent connections are globally enabled.
    pub fn agent_access_enabled(&self) -> Result<bool> {
        let enabled: i64 = self
            .connection
            .query_row(
                "SELECT enabled FROM agent_settings WHERE singleton=1",
                [],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(1);
        Ok(enabled != 0)
    }

    /// Globally enable or disable agent API key authentication.
    pub fn set_agent_access_enabled(&self, enabled: bool) -> Result<()> {
        self.connection.execute(
            "INSERT INTO agent_settings(singleton, enabled) VALUES (1, ?1)
             ON CONFLICT(singleton) DO UPDATE SET enabled=excluded.enabled",
            [i64::from(enabled)],
        )?;
        Ok(())
    }

    /// True if the user explicitly removed the built-in `"Moonmail Assistant"`
    /// agent so startup must never auto-provision it again.
    pub fn assistant_dismissed(&self) -> Result<bool> {
        let dismissed: i64 = self
            .connection
            .query_row(
                "SELECT assistant_dismissed FROM agent_settings WHERE singleton=1",
                [],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(0);
        Ok(dismissed != 0)
    }

    /// Record whether auto-provisioning of the built-in Assistant is dismissed.
    pub fn set_assistant_dismissed(&self, dismissed: bool) -> Result<()> {
        self.connection.execute(
            "INSERT INTO agent_settings(singleton, enabled, assistant_dismissed) VALUES (1, 1, ?1)
             ON CONFLICT(singleton) DO UPDATE SET assistant_dismissed=excluded.assistant_dismissed",
            [i64::from(dismissed)],
        )?;
        Ok(())
    }

    /// Create a new agent with a random `mmk_*` key (returned once in `SecretString`)
    /// and seed `accounts` with `preset` (defaulting to read-only).
    pub fn create_agent(
        &mut self,
        name: &str,
        preset: AgentPreset,
        accounts: &[String],
    ) -> Result<(AgentRecord, SecretString)> {
        let name = validate_agent_name(name)?;
        let preset = match preset {
            AgentPreset::Custom => AgentPreset::ReadOnly,
            other => other,
        };
        let caps = preset.capabilities().unwrap_or(CapabilitySet::READ_ONLY);
        let id = generate_prefixed_id("agt_");
        let secret = generate_agent_key();
        let key_hash = hash_agent_key(&secret);
        let fingerprint = fingerprint_from_hash(&key_hash);

        let tx = self.connection.transaction()?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM agent_keys WHERE LOWER(name)=LOWER(?1))",
            [&name],
            |row| row.get(0),
        )?;
        if exists {
            return Err(Error::Invalid("An agent with that name already exists"));
        }
        tx.execute(
            "INSERT INTO agent_keys(id,name,key_hash,key_fingerprint,preset,created_at,rotated_at)
             VALUES (?1,?2,?3,?4,?5,unixepoch(),unixepoch())",
            params![id, name, key_hash, fingerprint, preset.as_str()],
        )?;
        for account in accounts {
            let account = account.trim();
            if account.is_empty() || account == "*" {
                continue;
            }
            tx.execute(
                "INSERT OR REPLACE INTO agent_permissions(agent_id,account,capabilities) VALUES (?1,?2,?3)",
                params![id, account, i64::from(caps.bits())],
            )?;
        }
        if name == "Moonmail Assistant" {
            tx.execute(
                "INSERT INTO agent_settings(singleton, enabled, assistant_dismissed) VALUES (1, 1, 0)
                 ON CONFLICT(singleton) DO UPDATE SET assistant_dismissed=0",
                [],
            )?;
        }
        tx.commit()?;
        let record = self
            .agent_by_id_or_name(&id)?
            .ok_or(Error::Invalid("Created agent could not be read back"))?;
        Ok((record, secret))
    }

    /// Rotate an active agent's API key; the previous key stops working immediately.
    pub fn rotate_agent_key(&mut self, id_or_name: &str) -> Result<(AgentRecord, SecretString)> {
        let existing = self
            .agent_by_id_or_name(id_or_name)?
            .ok_or(Error::Invalid("No agent with that ID or name"))?;
        if !existing.is_active() {
            return Err(Error::Invalid(
                "Revoked agents cannot be rotated; create a new agent instead",
            ));
        }
        let secret = generate_agent_key();
        let key_hash = hash_agent_key(&secret);
        let fingerprint = fingerprint_from_hash(&key_hash);
        self.connection.execute(
            "UPDATE agent_keys SET key_hash=?1, key_fingerprint=?2, rotated_at=unixepoch() WHERE id=?3",
            params![key_hash, fingerprint, existing.id],
        )?;
        let record = self
            .agent_by_id_or_name(&existing.id)?
            .ok_or(Error::Invalid("Rotated agent could not be read back"))?;
        Ok((record, secret))
    }

    /// Revoke an agent immediately so its key is rejected on the next call.
    pub fn revoke_agent(&self, id_or_name: &str) -> Result<AgentRecord> {
        let existing = self
            .agent_by_id_or_name(id_or_name)?
            .ok_or(Error::Invalid("No agent with that ID or name"))?;
        self.connection.execute(
            "UPDATE agent_keys SET revoked_at=COALESCE(revoked_at, unixepoch()) WHERE id=?1",
            [&existing.id],
        )?;
        self.agent_by_id_or_name(&existing.id)?
            .ok_or(Error::Invalid("Revoked agent could not be read back"))
    }

    /// Permanently delete an agent key and its per-account permissions.
    /// Deleting `"Moonmail Assistant"` persists a dismissal flag so startup
    /// never silently re-provisions it.
    pub fn delete_agent(&self, id_or_name: &str) -> Result<()> {
        let existing = self
            .agent_by_id_or_name(id_or_name)?
            .ok_or(Error::Invalid("No agent with that ID or name"))?;
        self.connection
            .execute("DELETE FROM agent_keys WHERE id=?1", [&existing.id])?;
        if existing.name == "Moonmail Assistant" {
            self.set_assistant_dismissed(true)?;
        }
        Ok(())
    }

    /// Authenticate a raw `SecretString` key; malformed keys never touch SQLite.
    /// Returns `Ok(None)` when the key is malformed, unknown, or revoked.
    pub fn authenticate_agent(&self, key: &SecretString) -> Result<Option<AgentRecord>> {
        if !valid_key_shape(key.expose_secret()) {
            return Ok(None);
        }
        let key_hash = hash_agent_key(key);
        let id: Option<String> = self
            .connection
            .query_row(
                "SELECT id FROM agent_keys WHERE key_hash=?1 AND revoked_at IS NULL",
                [&key_hash],
                |row| row.get(0),
            )
            .optional()?;
        let Some(id) = id else {
            return Ok(None);
        };
        let _ = self.connection.execute(
            "UPDATE agent_keys SET last_used_at=unixepoch() WHERE id=?1",
            [&id],
        );
        self.agent_by_id_or_name(&id)
    }

    /// List all agents (newest created last) with their per-account grants.
    pub fn list_agents(&self) -> Result<Vec<AgentRecord>> {
        let mut stmt = self.connection.prepare(
            "SELECT id,name,key_fingerprint,preset,created_at,rotated_at,last_used_at,revoked_at
             FROM agent_keys ORDER BY created_at, name",
        )?;
        let rows = stmt
            .query_map([], |row| {
                let preset_raw: String = row.get(3)?;
                Ok(AgentRecord {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    key_fingerprint: row.get(2)?,
                    preset: AgentPreset::parse(&preset_raw).unwrap_or(AgentPreset::Custom),
                    created_at: row.get(4)?,
                    rotated_at: row.get(5)?,
                    last_used_at: row.get(6)?,
                    revoked_at: row.get(7)?,
                    permissions: BTreeMap::new(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for mut record in rows {
            record.permissions = self.load_agent_permissions(&record.id)?;
            out.push(record);
        }
        Ok(out)
    }

    pub fn agent_by_id_or_name(&self, id_or_name: &str) -> Result<Option<AgentRecord>> {
        let trimmed = id_or_name.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let record = self
            .connection
            .query_row(
                "SELECT id,name,key_fingerprint,preset,created_at,rotated_at,last_used_at,revoked_at
                 FROM agent_keys WHERE id=?1 OR LOWER(name)=LOWER(?1)",
                [trimmed],
                |row| {
                    let preset_raw: String = row.get(3)?;
                    Ok(AgentRecord {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        key_fingerprint: row.get(2)?,
                        preset: AgentPreset::parse(&preset_raw).unwrap_or(AgentPreset::Custom),
                        created_at: row.get(4)?,
                        rotated_at: row.get(5)?,
                        last_used_at: row.get(6)?,
                        revoked_at: row.get(7)?,
                        permissions: BTreeMap::new(),
                    })
                },
            )
            .optional()?;
        let Some(mut record) = record else {
            return Ok(None);
        };
        record.permissions = self.load_agent_permissions(&record.id)?;
        Ok(Some(record))
    }

    fn load_agent_permissions(&self, agent_id: &str) -> Result<BTreeMap<String, CapabilitySet>> {
        let mut stmt = self.connection.prepare(
            "SELECT account, capabilities FROM agent_permissions WHERE agent_id=?1 ORDER BY account",
        )?;
        let pairs = stmt
            .query_map([agent_id], |row| {
                let account: String = row.get(0)?;
                let bits: i64 = row.get(1)?;
                Ok((account, CapabilitySet::from_bits(bits.max(0) as u32)))
            })?
            .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
        Ok(pairs)
    }

    /// Toggle a single capability for one `(agent, account)` cell.
    pub fn set_agent_account_capability(
        &mut self,
        id_or_name: &str,
        account: &str,
        cap: Capability,
        enabled: bool,
    ) -> Result<AgentRecord> {
        let existing = self
            .agent_by_id_or_name(id_or_name)?
            .ok_or(Error::Invalid("No agent with that ID or name"))?;
        let account = account.trim();
        if account.is_empty() {
            return Err(Error::Invalid("Account name is empty"));
        }
        // Materialize from any inherited `"*"` grant when editing a specific account
        // that does not yet have an explicit row, so revoking one capability keeps
        // the rest instead of wiping them to empty.
        let current = existing.stored_capabilities_for(account);
        let updated = current.with(cap, enabled);
        self.set_agent_account_capabilities(&existing.id, account, updated)
    }

    /// Remove an explicit permission row for `(agent, account)` (e.g. clearing `"*"`).
    pub fn clear_agent_account(&self, id_or_name: &str, account: &str) -> Result<()> {
        let existing = self
            .agent_by_id_or_name(id_or_name)?
            .ok_or(Error::Invalid("No agent with that ID or name"))?;
        self.connection.execute(
            "DELETE FROM agent_permissions WHERE agent_id=?1 AND account=?2",
            params![existing.id, account.trim()],
        )?;
        Ok(())
    }

    /// Replace the full capability bitmask for one `(agent, account)` cell.
    pub fn set_agent_account_capabilities(
        &mut self,
        id_or_name: &str,
        account: &str,
        caps: CapabilitySet,
    ) -> Result<AgentRecord> {
        let existing = self
            .agent_by_id_or_name(id_or_name)?
            .ok_or(Error::Invalid("No agent with that ID or name"))?;
        let account = account.trim();
        if account.is_empty() {
            return Err(Error::Invalid("Account name is empty"));
        }
        let tx = self.connection.transaction()?;
        tx.execute(
            "INSERT INTO agent_permissions(agent_id,account,capabilities) VALUES (?1,?2,?3)
             ON CONFLICT(agent_id,account) DO UPDATE SET capabilities=excluded.capabilities",
            params![existing.id, account, i64::from(caps.bits())],
        )?;
        tx.execute(
            "UPDATE agent_keys SET preset='custom' WHERE id=?1",
            [&existing.id],
        )?;
        tx.commit()?;
        self.agent_by_id_or_name(&existing.id)?
            .ok_or(Error::Invalid("Updated agent could not be read back"))
    }

    /// Apply a named preset to every account in `accounts` (never sets `"*"`).
    pub fn apply_agent_preset(
        &mut self,
        id_or_name: &str,
        preset: AgentPreset,
        accounts: &[String],
    ) -> Result<AgentRecord> {
        let existing = self
            .agent_by_id_or_name(id_or_name)?
            .ok_or(Error::Invalid("No agent with that ID or name"))?;
        let caps = preset.capabilities().ok_or(Error::Invalid(
            "Choose read_only, read_and_organize, or full",
        ))?;
        let tx = self.connection.transaction()?;
        for account in accounts {
            let account = account.trim();
            if account.is_empty() || account == "*" {
                continue;
            }
            tx.execute(
                "INSERT INTO agent_permissions(agent_id,account,capabilities) VALUES (?1,?2,?3)
                 ON CONFLICT(agent_id,account) DO UPDATE SET capabilities=excluded.capabilities",
                params![existing.id, account, i64::from(caps.bits())],
            )?;
        }
        tx.execute(
            "UPDATE agent_keys SET preset=?1 WHERE id=?2",
            params![preset.as_str(), existing.id],
        )?;
        tx.commit()?;
        self.agent_by_id_or_name(&existing.id)?
            .ok_or(Error::Invalid("Updated agent could not be read back"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_hash_only_rotate_and_revoke_cleanly() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        let accounts = vec![
            "alice@example.com".to_owned(),
            "work@example.com".to_owned(),
        ];

        let (agent, key1) = archive.create_agent("Claude", AgentPreset::ReadOnly, &accounts)?;
        assert!(valid_key_shape(key1.expose_secret()));
        assert_eq!(agent.preset, AgentPreset::ReadOnly);
        assert!(agent.allows("alice@example.com", Capability::Read));
        assert!(agent.allows("alice@example.com", Capability::CalendarRead));
        assert!(!agent.allows("alice@example.com", Capability::Flags));
        assert!(!agent.allows("unknown@example.com", Capability::Read));

        // Stored hash never equals raw key.
        let stored_hash: String = archive.connection.query_row(
            "SELECT key_hash FROM agent_keys WHERE id=?1",
            [&agent.id],
            |r| r.get(0),
        )?;
        assert_ne!(stored_hash, key1.expose_secret());
        assert_eq!(stored_hash.len(), 64);

        // Authentication succeeds with valid key, fails fast on bad shape.
        assert_eq!(
            archive.authenticate_agent(&key1)?.map(|a| a.id),
            Some(agent.id.clone())
        );
        assert!(
            archive
                .authenticate_agent(&SecretString::from("not-a-key"))?
                .is_none()
        );

        // Rotate invalidates old key immediately.
        let (rotated, key2) = archive.rotate_agent_key("Claude")?;
        assert_ne!(rotated.key_fingerprint, agent.key_fingerprint);
        assert!(archive.authenticate_agent(&key1)?.is_none());
        assert_eq!(
            archive.authenticate_agent(&key2)?.map(|a| a.id),
            Some(agent.id.clone())
        );

        // Revoke disables key immediately.
        let revoked = archive.revoke_agent(&agent.id)?;
        assert!(!revoked.is_active());
        assert!(archive.authenticate_agent(&key2)?.is_none());
        assert!(archive.rotate_agent_key(&agent.id).is_err());
        Ok(())
    }

    #[test]
    fn base_capability_gates_dependent_writes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        let accounts = vec!["alice@example.com".to_owned()];
        let (agent, _) = archive.create_agent("Triage", AgentPreset::ReadAndOrganize, &accounts)?;
        assert!(agent.allows("alice@example.com", Capability::Move));
        assert!(agent.allows("alice@example.com", Capability::Flags));
        assert!(!agent.allows("alice@example.com", Capability::Send));

        // Turning off Read masks all mail writes without losing stored sub-bits.
        let updated = archive.set_agent_account_capability(
            &agent.id,
            "alice@example.com",
            Capability::Read,
            false,
        )?;
        assert!(!updated.allows("alice@example.com", Capability::Read));
        assert!(!updated.allows("alice@example.com", Capability::Move));
        assert!(!updated.allows("alice@example.com", Capability::Flags));
        assert!(updated.allows("alice@example.com", Capability::CalendarRead));

        // Re-enabling Read restores previously granted mail writes.
        let restored = archive.set_agent_account_capability(
            &agent.id,
            "alice@example.com",
            Capability::Read,
            true,
        )?;
        assert!(restored.allows("alice@example.com", Capability::Move));
        Ok(())
    }
}
