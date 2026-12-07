//! Tailor memory files (`memory/<name>.md` + `MEMORY.md` index).
//!
//! Uses the same Markdown + YAML frontmatter shape as coding agents' own
//! memories so any agent (including Make it yours) can read them directly.
//! Confidence decays when a habit stops appearing, memories below [`FLOOR`]
//! are dropped, and `rejected` memories are preserved permanently so a
//! dismissed or undone change is never proposed again.

use {
    crate::miners::{Finding, FindingKind, FindingSize, slug},
    serde::{Deserialize, Serialize},
    std::{
        collections::{BTreeMap, BTreeSet, HashMap},
        fmt::Write as _,
        fs, io,
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex, OnceLock,
            atomic::{AtomicU64, Ordering},
        },
    },
};

/// Confidence multiplier applied to unseen non-rejected memories on each pass.
pub const DECAY_FACTOR: f64 = 0.85;
/// Memories whose confidence falls below this floor are dropped.
pub const FLOOR: f64 = 0.25;
/// Maximum bytes formatted into Make it yours's agent brief (`brief.rs`).
pub const MAX_BRIEF_BYTES: usize = 3_000;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);
static DIR_LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();

/// Category of a Tailor memory (section 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryType {
    // keep-sorted start
    Done,
    Friction,
    Habit,
    Idea,
    Preference,
    Rejected,
    // keep-sorted end
}

impl MemoryType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Friction => "friction",
            Self::Habit => "habit",
            Self::Idea => "idea",
            Self::Preference => "preference",
            Self::Rejected => "rejected",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "done" => Some(Self::Done),
            "friction" => Some(Self::Friction),
            "habit" => Some(Self::Habit),
            "idea" => Some(Self::Idea),
            "preference" => Some(Self::Preference),
            "rejected" => Some(Self::Rejected),
            _ => None,
        }
    }

    pub fn from_finding(kind: FindingKind) -> Self {
        match kind {
            FindingKind::Friction => Self::Friction,
            FindingKind::Habit => Self::Habit,
            FindingKind::Idea => Self::Idea,
            FindingKind::Preference => Self::Preference,
        }
    }
}

/// Quantitative evidence supporting a memory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub seen: u64,
    pub of: u64,
    pub since: String,
}

/// One memory file stored in `<state_dir>/memory/<name>.md`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    pub name: String,
    pub description: String,
    pub kind: MemoryType,
    pub app: String,
    pub evidence: Evidence,
    pub confidence: f64,
    /// Optional machine-readable signal key for outcome tracking.
    #[serde(default)]
    pub signal_key: Option<String>,
    /// Starting signal rate at discovery time (distinct from `confidence`).
    #[serde(default)]
    pub baseline_rate: Option<f64>,
    /// Optional change size (`setting`, `small`, `larger`).
    #[serde(default)]
    pub size: Option<String>,
    pub body: String,
    pub suggest: Option<String>,
}

impl Memory {
    /// Formats the memory in section 2.2's YAML-frontmatter Markdown format.
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str("---\n");
        let _ = writeln!(out, "name: {}", self.name);
        let _ = writeln!(
            out,
            "description: {}",
            sanitize_yaml_line(&self.description)
        );
        let _ = writeln!(out, "type: {}", self.kind.as_str());
        let _ = writeln!(out, "app: {}", sanitize_yaml_line(&self.app));
        let _ = writeln!(
            out,
            "evidence: {{ seen: {}, of: {}, since: {} }}",
            self.evidence.seen,
            self.evidence.of,
            sanitize_yaml_line(&self.evidence.since)
        );
        let _ = writeln!(out, "confidence: {:.2}", self.confidence.clamp(0.0, 1.0));
        if let Some(signal) = &self.signal_key
            && !signal.is_empty()
        {
            let _ = writeln!(out, "signal: {}", sanitize_yaml_line(signal));
        }
        if let Some(baseline) = self.baseline_rate
            && baseline.is_finite()
        {
            let _ = writeln!(out, "baseline_rate: {baseline:.2}");
        }
        if let Some(size) = &self.size
            && !size.is_empty()
        {
            let _ = writeln!(out, "size: {}", sanitize_yaml_line(size));
        }
        out.push_str("---\n");
        let body = self.body.trim();
        if !body.is_empty() {
            out.push_str(body);
            out.push('\n');
        }
        if let Some(suggest) = self
            .suggest
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !body.is_empty() {
                out.push('\n');
            }
            let _ = writeln!(out, "**Suggest:** {suggest}");
        }
        out
    }

    /// Parses a memory file written by [`Self::to_markdown`] or an agent.
    pub fn parse_markdown(text: &str) -> Option<Self> {
        let rest = text
            .strip_prefix("---\n")
            .or_else(|| text.strip_prefix("---\r\n"))?;
        let end = rest.find("\n---")?;
        let front = &rest[..end];
        let after = &rest[end + 4..];
        let body_full = after
            .strip_prefix('\n')
            .or_else(|| after.strip_prefix("\r\n"))
            .unwrap_or(after);

        let mut name = None;
        let mut description = String::new();
        let mut kind = MemoryType::Habit;
        let mut app = String::new();
        let mut evidence = Evidence {
            seen: 0,
            of: 0,
            since: String::new(),
        };
        let mut confidence = 0.5;
        let mut signal_key = None;
        let mut baseline_rate = None;
        let mut size = None;

        for line in front.lines() {
            let Some((k, v)) = line.split_once(':') else {
                continue;
            };
            let key = k.trim();
            let val = unquote(v.trim());
            match key {
                "name" if !val.is_empty() => name = Some(slug(&val)),
                "description" => description = val,
                "type" => {
                    if let Some(parsed) = MemoryType::parse(&val) {
                        kind = parsed;
                    }
                },
                "app" => app = val,
                "evidence" => {
                    if let Some(parsed) = parse_evidence(&val) {
                        evidence = parsed;
                    }
                },
                "confidence" => {
                    if let Ok(parsed) = val.parse::<f64>()
                        && parsed.is_finite()
                    {
                        confidence = parsed.clamp(0.0, 1.0);
                    }
                },
                "signal" if !val.is_empty() => signal_key = Some(val),
                "baseline_rate" => {
                    if let Ok(parsed) = val.parse::<f64>()
                        && parsed.is_finite()
                    {
                        baseline_rate = Some(parsed.max(0.0));
                    }
                },
                "size" if !val.is_empty() => size = Some(val),
                _ => {},
            }
        }

        let name = name?;
        let (body, suggest) = split_suggest(body_full);
        Some(Self {
            name,
            description,
            kind,
            app,
            evidence,
            confidence,
            signal_key,
            baseline_rate,
            size,
            body,
            suggest,
        })
    }
}

/// Directory-backed store of Tailor memory files and `MEMORY.md`.
#[derive(Clone, Debug)]
pub struct MemoryStore {
    dir: PathBuf,
}

impl MemoryStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn dir_lock(&self) -> Arc<Mutex<()>> {
        let map = DIR_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
        let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(
            guard
                .entry(self.dir.clone())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }

    /// Reads all valid memory files in the directory, sorted by confidence
    /// descending (rejected memories listed at the end).
    pub fn list(&self) -> Vec<Memory> {
        self.list_unlocked()
    }

    fn list_unlocked(&self) -> Vec<Memory> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut memories = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            if path.file_name().and_then(|n| n.to_str()) == Some("MEMORY.md") {
                continue;
            }
            if let Ok(text) = fs::read_to_string(&path)
                && let Some(memory) = Memory::parse_markdown(&text)
            {
                memories.push(memory);
            }
        }
        memories.sort_by(|a, b| {
            let a_rej = a.kind == MemoryType::Rejected;
            let b_rej = b.kind == MemoryType::Rejected;
            a_rej
                .cmp(&b_rej)
                .then_with(|| b.confidence.total_cmp(&a.confidence))
                .then_with(|| a.name.cmp(&b.name))
        });
        memories
    }

    pub fn get(&self, name: &str) -> Option<Memory> {
        self.get_unlocked(name)
    }

    fn get_unlocked(&self, name: &str) -> Option<Memory> {
        let path = self.file_path(name)?;
        let text = fs::read_to_string(path).ok()?;
        Memory::parse_markdown(&text)
    }

    /// Returns the set of all `signal_key`s belonging to `rejected` memories.
    pub fn rejected_signals(&self) -> BTreeSet<String> {
        self.list_unlocked()
            .into_iter()
            .filter(|m| m.kind == MemoryType::Rejected)
            .filter_map(|m| m.signal_key)
            .collect()
    }

    /// Writes `memory` atomically and rebuilds `MEMORY.md`.
    pub fn save(&self, memory: &Memory) -> io::Result<()> {
        let lock = self.dir_lock();
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        self.save_unlocked(memory)?;
        self.rebuild_index_unlocked()
    }

    /// Atomically saves a writer-drafted memory unless its name is already
    /// `rejected`/`done` OR its `signal_key` matches any `rejected` memory.
    /// Returns `Ok(true)` if written, `Ok(false)` if blocked.
    pub fn save_if_not_rejected(&self, memory: &Memory) -> io::Result<bool> {
        let lock = self.dir_lock();
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let existing = self.list_unlocked();
        let safe_name = slug(&memory.name);
        if existing.iter().any(|m| {
            m.name == safe_name && matches!(m.kind, MemoryType::Rejected | MemoryType::Done)
        }) {
            return Ok(false);
        }
        if let Some(sig) = memory.signal_key.as_deref()
            && existing
                .iter()
                .any(|m| m.kind == MemoryType::Rejected && m.signal_key.as_deref() == Some(sig))
        {
            return Ok(false);
        }
        let mut to_save = memory.clone();
        if to_save.baseline_rate.is_none()
            && let Some(prev) = existing.iter().find(|m| m.name == safe_name)
        {
            to_save.baseline_rate = prev.baseline_rate;
        }
        self.save_unlocked(&to_save)?;
        self.rebuild_index_unlocked()?;
        Ok(true)
    }

    fn save_unlocked(&self, memory: &Memory) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let safe_name = slug(&memory.name);
        let mut normalized = memory.clone();
        normalized.name = safe_name;
        normalized.description = sanitize_memory_text(&normalized.description, 160);
        normalized.body = sanitize_memory_text(&normalized.body, 320);
        normalized.suggest = normalized
            .suggest
            .as_deref()
            .map(|s| sanitize_memory_text(s, 180))
            .filter(|s| !s.is_empty());
        let path = self.dir.join(format!("{}.md", normalized.name));
        write_atomic(&path, normalized.to_markdown().as_bytes())
    }

    /// Removes one memory by name and rebuilds `MEMORY.md`.
    pub fn remove(&self, name: &str) -> io::Result<bool> {
        let lock = self.dir_lock();
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let Some(path) = self.file_path(name) else {
            return Ok(false);
        };
        let existed = match fs::remove_file(&path) {
            Ok(()) => true,
            Err(err) if err.kind() == io::ErrorKind::NotFound => false,
            Err(err) => return Err(err),
        };
        if existed {
            let _ = self.rebuild_index_unlocked();
        }
        Ok(existed)
    }

    /// Atomically removes a memory only if it is not `rejected`.
    pub fn remove_if_not_rejected(&self, name: &str) -> io::Result<bool> {
        let lock = self.dir_lock();
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = self.get_unlocked(name)
            && existing.kind == MemoryType::Rejected
        {
            return Ok(false);
        }
        let Some(path) = self.file_path(name) else {
            return Ok(false);
        };
        let existed = match fs::remove_file(&path) {
            Ok(()) => true,
            Err(err) if err.kind() == io::ErrorKind::NotFound => false,
            Err(err) => return Err(err),
        };
        if existed {
            let _ = self.rebuild_index_unlocked();
        }
        Ok(existed)
    }

    /// Records a permanent `rejected` memory so the change is never proposed again.
    pub fn mark_rejected(
        &self,
        name: &str,
        app: &str,
        reason: &str,
        today: &str,
    ) -> io::Result<Memory> {
        self.mark_rejected_signal(name, app, None, reason, today)
    }

    /// Records a permanent `rejected` memory, preserving or attaching
    /// `signal_key` so renamed drafts with the same signal are also blocked.
    pub fn mark_rejected_signal(
        &self,
        name: &str,
        app: &str,
        signal_key: Option<&str>,
        reason: &str,
        today: &str,
    ) -> io::Result<Memory> {
        let lock = self.dir_lock();
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let existing = self.get_unlocked(name);
        let kept_signal = existing
            .as_ref()
            .and_then(|m| m.signal_key.clone())
            .or_else(|| signal_key.filter(|s| !s.is_empty()).map(str::to_owned));
        let memory = Memory {
            name: slug(name),
            description: existing
                .as_ref()
                .map_or_else(|| format!("rejected: {reason}"), |m| m.description.clone()),
            kind: MemoryType::Rejected,
            app: app.to_owned(),
            evidence: existing.as_ref().map_or_else(
                || Evidence {
                    seen: 1,
                    of: 1,
                    since: today.to_owned(),
                },
                |m| m.evidence.clone(),
            ),
            confidence: 1.0,
            signal_key: kept_signal,
            baseline_rate: existing.as_ref().and_then(|m| m.baseline_rate),
            size: existing.as_ref().and_then(|m| m.size.clone()),
            body: format!("Rejected by user ({today}): {reason}"),
            suggest: None,
        };
        self.save_unlocked(&memory)?;
        self.rebuild_index_unlocked()?;
        Ok(memory)
    }

    /// Marks a memory as `done` after an improvement proved effective.
    pub fn mark_done(&self, name: &str, outcome: &str) -> io::Result<Option<Memory>> {
        let lock = self.dir_lock();
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut memory) = self.get_unlocked(name) else {
            return Ok(None);
        };
        if memory.kind == MemoryType::Rejected {
            return Ok(Some(memory));
        }
        memory.kind = MemoryType::Done;
        if !outcome.trim().is_empty() {
            if !memory.body.is_empty() {
                memory.body.push_str("\n\n");
            }
            memory.body.push_str("Verified outcome: ");
            memory.body.push_str(outcome.trim());
        }
        self.save_unlocked(&memory)?;
        self.rebuild_index_unlocked()?;
        Ok(Some(memory))
    }

    /// Reconciles deterministic miner findings into memory files:
    /// - creates/updates memories for seen findings (never overwriting `rejected`
    ///   or `done`, and skipping any signal already marked `rejected`),
    /// - decays confidence of unseen active memories,
    /// - drops decayed memories that fall below [`FLOOR`].
    ///
    /// Serialized per memory directory so concurrent `mark_rejected` calls can
    /// never be overwritten. Returns the count of created or updated memories.
    pub fn sync_findings(&self, findings: &[Finding], app: &str) -> io::Result<usize> {
        let lock = self.dir_lock();
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let existing_list = self.list_unlocked();
        let rejected_signals: BTreeSet<String> = existing_list
            .iter()
            .filter(|m| m.kind == MemoryType::Rejected)
            .filter_map(|m| m.signal_key.clone())
            .collect();
        let existing: BTreeMap<String, Memory> = existing_list
            .into_iter()
            .map(|m| (m.name.clone(), m))
            .collect();
        let mut seen_names = BTreeMap::new();
        let mut changed = 0usize;

        for finding in findings {
            let name = slug(&finding.name);
            seen_names.insert(name.clone(), ());
            if rejected_signals.contains(&finding.signal_key) {
                continue;
            }
            if let Some(current) = existing.get(&name)
                && matches!(current.kind, MemoryType::Rejected | MemoryType::Done)
            {
                continue;
            }
            let memory = Memory {
                name: name.clone(),
                description: sanitize_memory_text(&finding.description, 160),
                kind: MemoryType::from_finding(finding.kind),
                app: app.to_owned(),
                evidence: Evidence {
                    seen: finding.seen,
                    of: finding.of,
                    since: finding.since.clone(),
                },
                confidence: finding.confidence,
                signal_key: Some(finding.signal_key.clone()),
                baseline_rate: Some(finding.baseline_rate),
                size: Some(finding.size.as_str().to_owned()),
                body: sanitize_memory_text(&finding.body, 320),
                suggest: Some(sanitize_memory_text(&finding.suggest, 180)),
            };
            if existing.get(&name) != Some(&memory) {
                fs::create_dir_all(&self.dir)?;
                let path = self.dir.join(format!("{name}.md"));
                write_atomic(&path, memory.to_markdown().as_bytes())?;
                changed += 1;
            }
        }

        // Decay unseen non-rejected, non-done memories; drop below FLOOR.
        for (name, mut mem) in existing {
            if seen_names.contains_key(&name)
                || matches!(mem.kind, MemoryType::Rejected | MemoryType::Done)
            {
                continue;
            }
            mem.confidence = ((mem.confidence * DECAY_FACTOR) * 100.0).round() / 100.0;
            if mem.confidence < FLOOR {
                let _ = fs::remove_file(self.dir.join(format!("{name}.md")));
                changed += 1;
            } else {
                let path = self.dir.join(format!("{name}.md"));
                write_atomic(&path, mem.to_markdown().as_bytes())?;
                changed += 1;
            }
        }

        if changed > 0 {
            self.rebuild_index_unlocked()?;
        }
        Ok(changed)
    }

    /// Rewrites `MEMORY.md` listing every memory currently in the folder.
    pub fn rebuild_index(&self) -> io::Result<()> {
        let lock = self.dir_lock();
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        self.rebuild_index_unlocked()
    }

    fn rebuild_index_unlocked(&self) -> io::Result<()> {
        let memories = self.list_unlocked();
        if memories.is_empty() && !self.dir.exists() {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)?;
        let mut out = String::from("# Tailor Memories\n\n");
        for mem in &memories {
            let _ = writeln!(
                out,
                "- [{}]({}.md) ({}, {:.0}%) — {}",
                mem.name,
                mem.name,
                mem.kind.as_str(),
                mem.confidence * 100.0,
                mem.description
            );
        }
        write_atomic(&self.dir.join("MEMORY.md"), out.as_bytes())
    }

    /// Formats rejected and active memories as a strictly quoted JSON data
    /// object for Make it yours's brief (`crates/moonframe-acp/src/brief.rs`,
    /// section 2.3), capped at [`MAX_BRIEF_BYTES`].
    ///
    /// Rejected changes are written FIRST so active habit summaries can never
    /// crowd out explicit user rejections. Free-form `body` and `suggest` prose
    /// are intentionally omitted so writer-authored text cannot inject
    /// instructions into subsequent non-Tailor agent briefs.
    pub fn format_for_brief(&self) -> Option<String> {
        let memories = self.list();
        if memories.is_empty() {
            return None;
        }
        let mut active = Vec::new();
        let mut rejected = Vec::new();
        for mem in memories {
            match mem.kind {
                MemoryType::Rejected => rejected.push(mem),
                MemoryType::Done => {},
                _ if mem.confidence >= FLOOR => active.push(mem),
                _ => {},
            }
        }
        if active.is_empty() && rejected.is_empty() {
            return None;
        }
        let mut rejected_entries = Vec::new();
        let mut observed_entries = Vec::new();
        let render = |rej: &[serde_json::Value], obs: &[serde_json::Value]| {
            serde_json::to_string(&serde_json::json!({
                "rejected": rej,
                "observed": obs,
            }))
            .ok()
        };

        for mem in &rejected {
            let entry = serde_json::json!({
                "name": mem.name,
                "signal": mem.signal_key.as_deref().unwrap_or(""),
                "summary": sanitize_memory_text(&mem.description, 120),
            });
            rejected_entries.push(entry);
            if render(&rejected_entries, &observed_entries)
                .is_none_or(|s| s.len() > MAX_BRIEF_BYTES)
            {
                rejected_entries.pop();
                break;
            }
        }
        for mem in &active {
            let entry = serde_json::json!({
                "name": mem.name,
                "kind": mem.kind.as_str(),
                "confidence": (mem.confidence * 100.0).round() / 100.0,
                "signal": mem.signal_key.as_deref().unwrap_or(""),
                "summary": sanitize_memory_text(&mem.description, 120),
            });
            observed_entries.push(entry);
            if render(&rejected_entries, &observed_entries)
                .is_none_or(|s| s.len() > MAX_BRIEF_BYTES)
            {
                observed_entries.pop();
                break;
            }
        }
        if rejected_entries.is_empty() && observed_entries.is_empty() {
            return None;
        }
        render(&rejected_entries, &observed_entries)
    }

    fn file_path(&self, name: &str) -> Option<PathBuf> {
        let safe = slug(name);
        (!safe.is_empty()).then(|| self.dir.join(format!("{safe}.md")))
    }
}

/// Phase 5: promotes recurring deterministic miner-backed habits shared across
/// 2+ apps into user-level memories in `user_store` (`app: *`).
///
/// Only memories backed by a structured miner `signal_key` are promoted across
/// apps, preventing free-form or untrusted per-app text from leaking into other
/// apps' briefs.
pub fn mine_cross_app(
    app_stores: &[MemoryStore],
    user_store: &MemoryStore,
    today: &str,
) -> io::Result<usize> {
    let mut by_key: BTreeMap<String, Vec<Memory>> = BTreeMap::new();
    for store in app_stores {
        for mem in store.list() {
            if matches!(mem.kind, MemoryType::Rejected | MemoryType::Done) || mem.confidence < 0.55
            {
                continue;
            }
            let Some(key) = mem
                .signal_key
                .as_deref()
                .filter(|k| is_structured_signal_key(k))
            else {
                continue;
            };
            by_key.entry(key.to_owned()).or_default().push(mem);
        }
    }

    let mut findings = Vec::new();
    for (signal_key, group) in by_key {
        let mut apps: Vec<String> = group.iter().map(|m| slug(&m.app)).collect();
        apps.sort();
        apps.dedup();
        if apps.len() < 2 {
            continue;
        }
        let avg_conf = group.iter().map(|m| m.confidence).sum::<f64>() / group.len() as f64;
        let avg_baseline = group
            .iter()
            .map(|m| m.baseline_rate.unwrap_or(m.confidence))
            .sum::<f64>()
            / group.len() as f64;
        let sample = &group[0];
        let kind = match sample.kind {
            MemoryType::Friction => FindingKind::Friction,
            MemoryType::Idea => FindingKind::Idea,
            MemoryType::Preference => FindingKind::Preference,
            _ => FindingKind::Habit,
        };
        let size = match sample.size.as_deref() {
            Some("small") => FindingSize::Small,
            _ => FindingSize::Larger,
        };
        let safe_signal = sanitize_memory_text(&signal_key, 80);
        findings.push(Finding {
            name: slug(&format!("shared-{}", sample.name)),
            kind,
            size,
            description: sanitize_memory_text(
                &format!(
                    "shared pattern `{safe_signal}` across {} apps ({})",
                    apps.len(),
                    apps.join(", ")
                ),
                160,
            ),
            body: sanitize_memory_text(
                &format!(
                    "Repeated usage pattern ({safe_signal}) observed across {}.",
                    apps.join(", ")
                ),
                240,
            ),
            suggest: "Keep this ergonomics preference consistent across apps.".to_owned(),
            seen: apps.len() as u64,
            of: app_stores.len() as u64,
            since: today.to_owned(),
            confidence: ((avg_conf * 100.0).round() / 100.0).clamp(0.5, 0.98),
            signal_key,
            baseline_rate: ((avg_baseline * 100.0).round() / 100.0).max(0.0),
        });
    }

    user_store.sync_findings(&findings, "*")
}

/// Whether `key` is one of the structured signal keys emitted by the
/// deterministic Rust miners.
pub fn is_structured_signal_key(key: &str) -> bool {
    key == "palette:miss"
        || key.starts_with("launch:")
        || key.starts_with("mouse:")
        || key.starts_with("slow:")
        || key.starts_with("repeat:")
        || key.starts_with("seq:")
}

/// Validates and preserves a structured miner `signal_key` (including the `>`
/// separator in `seq:modA:msgA>modB:msgB` keys), rejecting control chars,
/// whitespace, markup, or non-miner keys.
pub fn sanitize_signal_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || !is_structured_signal_key(trimmed) {
        return None;
    }
    if trimmed.starts_with("seq:") {
        let rest = trimmed.strip_prefix("seq:")?;
        let (first, second) = rest.split_once('>')?;
        if second.contains('>') || !first.contains(':') || !second.contains(':') {
            return None;
        }
        let valid_part = |s: &str| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.' | '/'))
        };
        if !valid_part(first) || !valid_part(second) {
            return None;
        }
        return Some(trimmed.to_owned());
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.' | '/'))
    {
        Some(trimmed.to_owned())
    } else {
        None
    }
}

/// Strips control chars, prompt-fence delimiters (`<`, `>`, backticks), and
/// markdown heading markers, collapses whitespace to single spaces, and caps
/// length so stored memory fields stay plain single-line data.
pub fn sanitize_memory_text(raw: &str, max_len: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_len));
    let mut last_space = true;
    for ch in raw.chars() {
        if ch.is_control() || matches!(ch, '<' | '>' | '`') {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
            continue;
        }
        if ch.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
            continue;
        }
        out.push(ch);
        last_space = false;
        if out.len() >= max_len {
            break;
        }
    }
    out.trim_matches(|c: char| c.is_whitespace() || c == '#')
        .to_owned()
}

fn sanitize_yaml_line(value: &str) -> String {
    value.replace(['\r', '\n'], " ").trim().to_owned()
}

fn unquote(raw: &str) -> String {
    if raw.len() >= 2
        && ((raw.starts_with('"') && raw.ends_with('"'))
            || (raw.starts_with('\'') && raw.ends_with('\'')))
    {
        raw[1..raw.len() - 1].to_owned()
    } else {
        raw.to_owned()
    }
}

fn parse_evidence(raw: &str) -> Option<Evidence> {
    let inner = raw.trim().strip_prefix('{')?.strip_suffix('}')?;
    let mut seen = 0u64;
    let mut of = 0u64;
    let mut since = String::new();
    for part in inner.split(',') {
        let Some((k, v)) = part.split_once(':') else {
            continue;
        };
        match k.trim() {
            "seen" => seen = v.trim().parse().unwrap_or(0),
            "of" => of = v.trim().parse().unwrap_or(0),
            "since" => since = unquote(v.trim()),
            _ => {},
        }
    }
    Some(Evidence { seen, of, since })
}

fn split_suggest(body_full: &str) -> (String, Option<String>) {
    let mut body_lines = Vec::new();
    let mut suggest = None;
    for line in body_full.lines() {
        if let Some(rest) = line.trim().strip_prefix("**Suggest:**") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                suggest = Some(trimmed.to_owned());
            }
        } else {
            body_lines.push(line);
        }
    }
    let body = body_lines.join("\n").trim().to_owned();
    (body, suggest)
}

/// Writes `bytes` to `path` via a unique sibling temp file and atomic rename.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("memory");
    let temp = path.with_file_name(format!(".{file_name}.{pid}.{seq}.tmp"));
    fs::write(&temp, bytes)?;
    fs::rename(&temp, path)
}
