//! One host-authored numeric layout choice. A peer selects a public key.
//! Only the host receives the candidate, worker, preview and undo capability.
// keep-sorted start
mod review;
mod validate;
// keep-sorted end

pub use review::{
    CheckedThreshold, PendingThreshold, ThresholdJob, ThresholdPreview, WrittenThreshold,
};

use {
    crate::{
        to_json,
        window_agent::outcome::{Confirmation, Receipt, Reporter},
    },
    moonframe_core::{
        CaptureError, CaptureGrant, ComponentCapture, MAX_SOURCE, SemanticAction, Workspace,
    },
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, BTreeSet},
        ops::Range,
        path::PathBuf,
        sync::{Arc, mpsc::SyncSender},
    },
};

pub enum ThresholdMode {
    Apply(ThresholdGrant),
    Undo(ThresholdUndo),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::window_agent) struct ThresholdMeta {
    pub module: String,
    pub feature: String,
    pub from: u32,
    pub to: u32,
    pub undo: bool,
}

pub struct ThresholdGrant {
    module: String,
    source: String,
    target: SemanticAction,
    feature: String,
    line: u32,
    range: Range<usize>,
    minimum: u32,
    choices: BTreeMap<String, u32>,
    intents: BTreeMap<String, String>,
}

fn key(s: &str) -> bool {
    (1..=48).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

fn identifier(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(super) fn valid_intent(intent: &str) -> bool {
    intent.len() <= 96
        && intent.trim() == intent
        && intent.bytes().any(|b| b.is_ascii_alphabetic())
        && intent
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" -:.,!?".contains(&b))
}

pub(super) fn numeric_site(
    module: &str,
    source: &str,
    feature: &str,
    constant: &str,
    minimum: u32,
) -> Result<(u32, Range<usize>), CaptureError> {
    if source.len() > MAX_SOURCE {
        return Err(CaptureError::Limit);
    }
    if !moonframe_core::entries::module_name(module)
        || module.contains(':')
        || !identifier(feature)
        || !identifier(constant)
        || minimum > 100_000
    {
        return Err(CaptureError::Unsupported);
    }
    let statement = format!("local {constant} = {minimum}");
    let mut lines = source
        .lines()
        .enumerate()
        .filter(|(_, line)| *line == statement);
    let (index, text) = lines.next().ok_or(CaptureError::Missing)?;
    if lines.next().is_some() {
        return Err(CaptureError::Denied);
    }
    let line = u32::try_from(index + 1).map_err(|_| CaptureError::Limit)?;
    let end = source
        .split_inclusive('\n')
        .take(index)
        .map(str::len)
        .sum::<usize>()
        + text.trim_end().len();
    let range = end - minimum.to_string().len()..end;
    Ok((line, range))
}

impl ThresholdGrant {
    /// Trust this entire program, including all uses of the constant and
    /// future mounts. Only feature, choice keys and intents are public.
    /// Accept a unique plain local declaration with a decimal integer.
    pub fn new(
        module: &str,
        source: &str,
        target: SemanticAction,
        feature: &str,
        constant: &str,
        minimum: u32,
        choices: &[(&str, u32, &str)],
    ) -> Result<Self, CaptureError> {
        if choices.len() > 16 {
            return Err(CaptureError::Limit);
        }
        if target.id.is_empty() || target.action.is_empty() || choices.is_empty() {
            return Err(CaptureError::Unsupported);
        }
        let (line, range) = numeric_site(module, source, feature, constant, minimum)?;
        let mut allowed = BTreeMap::new();
        let mut intents = BTreeMap::new();
        let mut descriptions = BTreeSet::new();
        let mut values = BTreeSet::from([minimum]);
        for &(choice, next, intent) in choices {
            if !key(choice)
                || next > 100_000
                || !values.insert(next)
                || !valid_intent(intent)
                || !descriptions.insert(intent.to_ascii_lowercase())
                || source.len() - range.len() + next.to_string().len() > MAX_SOURCE
                || allowed.insert(choice.to_owned(), next).is_some()
            {
                return Err(CaptureError::Unsupported);
            }
            intents.insert(choice.to_owned(), intent.to_owned());
        }
        Ok(Self {
            module: module.into(),
            source: source.into(),
            target,
            feature: feature.into(),
            line,
            range,
            minimum,
            choices: allowed,
            intents,
        })
    }
}

struct Change {
    module: String,
    owner: String,
    path: PathBuf,
    target: SemanticAction,
    feature: String,
    line: u32,
    original: String,
    applied: String,
    from: u32,
    to: u32,
}

/// Keep only after successful publication. Reusing this evidence requires
/// a new pick, new isolated previews and a new explicit host decision.
pub struct ThresholdUndo {
    change: Arc<Change>,
    revision: String,
}

pub struct ThresholdEdit {
    change: Arc<Change>,
    revision: String,
    undo: bool,
    reporter: Option<Reporter>,
}

impl ThresholdMode {
    /// Clone an undo grant so a host can restore undo capability if an undo
    /// review is rejected, stale, or fails before publication. Returns `None`
    /// for forward apply grants.
    pub fn retry_undo(&self) -> Option<Self> {
        match self {
            Self::Apply(_) => None,
            Self::Undo(undo) => Some(Self::Undo(ThresholdUndo {
                change: Arc::clone(&undo.change),
                revision: undo.revision.clone(),
            })),
        }
    }

    pub(in crate::window_agent) fn meta(
        &self,
        choice: Option<&str>,
    ) -> Result<ThresholdMeta, CaptureError> {
        match (self, choice) {
            (Self::Apply(site), Some(key)) => {
                let to = *site.choices.get(key).ok_or(CaptureError::Unsupported)?;
                Ok(ThresholdMeta {
                    module: site.module.clone(),
                    feature: site.feature.clone(),
                    from: site.minimum,
                    to,
                    undo: false,
                })
            },
            (Self::Undo(undo), None) => Ok(ThresholdMeta {
                module: undo.change.module.clone(),
                feature: undo.change.feature.clone(),
                from: undo.change.to,
                to: undo.change.from,
                undo: true,
            }),
            _ => Err(CaptureError::Unsupported),
        }
    }

    pub(in crate::window_agent) fn describe(&self, method: &str) -> Value {
        match self {
            Self::Apply(site) => json!({"method":method,"mode":"apply","field":"threshold",
                "site":site.feature,"choices":site.choices.keys().collect::<Vec<_>>(),"intents":site.intents}),
            Self::Undo(undo) => {
                json!({"method":method,"mode":"undo","field":"threshold","site":undo.change.feature})
            },
        }
    }

    pub(in crate::window_agent) fn queue(
        &self,
        ws: &Workspace,
        saved: &ComponentCapture,
        grant: CaptureGrant<'_>,
        choice: Option<&str>,
        sender: &SyncSender<ThresholdEdit>,
    ) -> Result<(Receipt, bool), CaptureError> {
        let target = saved.picked_action().ok_or(CaptureError::Denied)?;
        let (mut edit, confirmation) = self.build(ws, saved, grant, target, choice)?;
        let (receipt, reporter) =
            Receipt::new(edit.revision(), edit.before(), edit.after(), confirmation);
        edit.reporter = Some(reporter);
        Ok((receipt, sender.try_send(edit).is_ok()))
    }

    /// Trusted window controller only. Bind a host-selected public row to
    /// its exact draw. No client request can select the owner or the row.
    pub fn prepare_local<'a>(
        &self,
        ws: &Workspace,
        owner: &str,
        revision: &str,
        choice: Option<&str>,
        grants: &[CaptureGrant<'a>],
    ) -> Result<(PendingThreshold<'a>, ThresholdJob), CaptureError> {
        let target = match self {
            Self::Apply(site) => &site.target,
            Self::Undo(undo) => &undo.change.target,
        };
        let grant = *grants
            .iter()
            .find(|grant| grant.owner == owner)
            .ok_or(CaptureError::Denied)?;
        let saved = ws.capture_component(owner, revision, grant)?;
        let (edit, _) = self.build(ws, &saved, grant, target, choice)?;
        edit.freeze(ws, grants, Some(saved))
    }

    fn build(
        &self,
        ws: &Workspace,
        saved: &ComponentCapture,
        grant: CaptureGrant<'_>,
        target: &SemanticAction,
        choice: Option<&str>,
    ) -> Result<(ThresholdEdit, Option<Confirmation>), CaptureError> {
        let revision = saved.revision();
        let (change, confirmation) = match (self, choice) {
            (Self::Apply(site), Some(key)) => {
                if &site.target != target {
                    return Err(CaptureError::Denied);
                }
                let to = *site.choices.get(key).ok_or(CaptureError::Unsupported)?;
                let intent = site.intents.get(key).ok_or(CaptureError::Unsupported)?;
                let path = saved.checked_module_path(ws, grant, &site.module, &site.source)?;
                let mut applied = site.source.clone();
                applied.replace_range(site.range.clone(), &to.to_string());
                let change = Change {
                    module: site.module.clone(),
                    owner: grant.owner.into(),
                    path: path.into(),
                    target: target.clone(),
                    feature: site.feature.clone(),
                    line: site.line,
                    original: site.source.clone(),
                    applied,
                    from: site.minimum,
                    to,
                };
                (
                    Arc::new(change),
                    Some(Confirmation {
                        site: site.feature.clone(),
                        change: key.into(),
                        intent: intent.clone(),
                    }),
                )
            },
            (Self::Undo(undo), None) => {
                let change = &undo.change;
                if change.owner != grant.owner || &change.target != target {
                    return Err(CaptureError::Denied);
                }
                if revision == undo.revision
                    || saved.checked_module_path(ws, grant, &change.module, &change.applied)?
                        != change.path
                {
                    return Err(CaptureError::Stale);
                }
                (change.clone(), None)
            },
            _ => return Err(CaptureError::Unsupported),
        };
        ws.check_module_owners(&change.module, grant.owner)?;
        let undo = matches!(self, Self::Undo(_));
        let report = to_json(
            &ws.explain_row(grant.owner, target, false)
                .map_err(|_| CaptureError::Denied)?,
        );
        let layout = &report["declared"]["layout"];
        let (from, to) = change.values(undo);
        if layout["feature"] != change.feature
            || layout["minimum"] != from
            || layout["minimum_line"] != change.line
            || !matches!(layout["input"].as_str(), Some("measured" | "prop"))
        {
            return Err(CaptureError::Denied);
        }
        let width = layout["width"].as_f64().ok_or(CaptureError::Unsupported)?;
        if layout["shown"] != (width >= f64::from(from))
            || (!undo && (width >= f64::from(from)) == (width >= f64::from(to)))
        {
            return Err(CaptureError::Unsupported);
        }
        let edit = ThresholdEdit {
            change,
            revision: revision.into(),
            undo,
            reporter: None,
        };
        Ok((edit, confirmation))
    }
}

impl Change {
    fn values(&self, undo: bool) -> (u32, u32) {
        if undo {
            (self.to, self.from)
        } else {
            (self.from, self.to)
        }
    }
}

impl ThresholdEdit {
    pub fn name(&self) -> &str {
        &self.change.module
    }

    pub fn owner(&self) -> &str {
        &self.change.owner
    }

    pub fn target(&self) -> &SemanticAction {
        &self.change.target
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn before(&self) -> &str {
        if self.undo {
            &self.change.applied
        } else {
            &self.change.original
        }
    }

    pub fn after(&self) -> &str {
        if self.undo {
            &self.change.original
        } else {
            &self.change.applied
        }
    }

    pub fn conflict(self) {
        if let Some(report) = self.reporter {
            report.conflict();
        }
    }

    pub fn superseded(self) {
        if let Some(report) = self.reporter {
            report.superseded();
        }
    }

    /// Host attestation after successful commit_reviewed, never after preview.
    pub fn written(mut self) -> Option<WrittenThreshold> {
        let report = self.reporter.take()?.written();
        Some(WrittenThreshold { edit: self, report })
    }
}
