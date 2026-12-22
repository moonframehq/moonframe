//! Host-authorized, bounded Luau source patches (span, unique anchor, or
//! single-line property/style edits) for any module or shared component.
//!
//! No untrusted client bytes become Luau here: the trusted host constructs a
//! [PatchGrant], replays the candidate in fresh isolated VMs across every
//! loaded consumer, and receives a single-use inverse [PatchGrant] only after
//! verified reload.

use {
    crate::window_agent::proposal::{
        ApprovedPatch,
        module::{CheckedComponent, ComponentJob, LocalPreview, LocalReview, ModuleReview},
    },
    moonframe_core::{
        CaptureError, CaptureGrant, ComponentCapture, ComponentReplay, InertView, MAX_SOURCE, Node,
        Workspace,
    },
    std::{ops::Range, sync::Arc},
};

const MAX_CONSUMERS: usize = 16;
const MAX_VALUE_LEN: usize = 256;
const MAX_DESCRIPTION_LEN: usize = 128;

/// Which source file a [PatchGrant] targets inside the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatchTarget {
    /// A workspace module (`mods/<name>/main.luau`).
    Module { name: String },
    /// A shared component library (`components/<name>.luau`).
    Component { name: String },
}

impl PatchTarget {
    pub fn module(name: impl Into<String>) -> Self {
        Self::Module { name: name.into() }
    }

    pub fn component(name: impl Into<String>) -> Self {
        Self::Component { name: name.into() }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Module { name } | Self::Component { name } => name,
        }
    }

    /// Owner key passed to [`crate::source_files::commit_reviewed`].
    pub fn publish_owner(&self) -> String {
        match self {
            Self::Module { name } => name.clone(),
            Self::Component { name } => format!("component:{name}"),
        }
    }
}

/// Bounded Luau source edit operation applied to a host-supplied baseline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatchOp {
    /// Replace an exact UTF-8 byte range in the baseline source.
    Span {
        range: Range<usize>,
        replacement: String,
    },
    /// Replace a unique exact substring anchor in the baseline source.
    Anchor { anchor: String, replacement: String },
    /// Set or insert a named key inside a single-line Luau table literal
    /// identified by a unique anchor (e.g. a style rule, label/prop literal,
    /// or layout property).
    Property {
        anchor: String,
        property: String,
        value: String,
    },
}

/// Host-authorized source edit bound to exact before/after bytes and public
/// summary copy. Confers no filesystem authority on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchGrant {
    target: PatchTarget,
    before: String,
    after: String,
    feature: String,
    description: String,
    undo: bool,
}

impl PatchGrant {
    /// Validate `target`, apply `op` to `before`, and bind the resulting
    /// candidate source. Rejects ambiguous anchors, out-of-bounds spans,
    /// oversized sources, no-op edits, and invalid public descriptions.
    pub fn new(
        target: PatchTarget,
        before: impl Into<String>,
        op: PatchOp,
        feature: impl Into<String>,
        description: impl Into<String>,
    ) -> Result<Self, CaptureError> {
        let before = before.into();
        let feature = feature.into();
        let description = description.into();
        validate_target(&target)?;
        validate_meta(&feature, &description)?;
        if before.len() > MAX_SOURCE {
            return Err(CaptureError::Limit);
        }
        let after = apply_op(&before, &op)?;
        if after.len() > MAX_SOURCE {
            return Err(CaptureError::Limit);
        }
        if after.is_empty() || after == before {
            return Err(CaptureError::Unsupported);
        }
        Ok(Self {
            target,
            before,
            after,
            feature,
            description,
            undo: false,
        })
    }

    /// Construct the single-use inverse grant for byte-exact selective undo.
    pub fn inverse(&self) -> Result<Self, CaptureError> {
        validate_target(&self.target)?;
        if self.before.len().max(self.after.len()) > MAX_SOURCE {
            return Err(CaptureError::Limit);
        }
        if self.before.is_empty() || self.before == self.after {
            return Err(CaptureError::Unsupported);
        }
        Ok(Self {
            target: self.target.clone(),
            before: self.after.clone(),
            after: self.before.clone(),
            feature: self.feature.clone(),
            description: self.description.clone(),
            undo: true,
        })
    }

    pub fn target(&self) -> &PatchTarget {
        &self.target
    }

    pub fn publish_owner(&self) -> String {
        self.target.publish_owner()
    }

    pub fn before(&self) -> &str {
        &self.before
    }

    pub fn after(&self) -> &str {
        &self.after
    }

    pub fn feature(&self) -> &str {
        &self.feature
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn is_undo(&self) -> bool {
        self.undo
    }

    /// Snapshot live consumers on the window thread without executing candidate
    /// Luau, returning a host-local [PendingPatch] and a `Send + 'static`
    /// [PatchJob] for off-thread isolated replay.
    pub fn prepare(
        self,
        ws: &Workspace,
        grants: &[CaptureGrant<'static>],
        inert_subtree: Option<&str>,
    ) -> Result<(PendingPatch, PatchJob), CaptureError> {
        if grants.is_empty() {
            return Err(CaptureError::Denied);
        }
        if grants.len() > MAX_CONSUMERS {
            return Err(CaptureError::Limit);
        }
        match &self.target {
            PatchTarget::Component { name } => {
                let mut draws = Vec::with_capacity(grants.len());
                for &grant in grants {
                    let revision = ws.component_revision(grant.owner, grant)?;
                    let capture = ws.capture_component(grant.owner, &revision, grant)?;
                    draws.push((capture, grant));
                }
                let (review, mut job) =
                    LocalReview::prepare(ws, name, self.before.clone(), self.after.clone(), draws)?;
                if let Some(key) = inert_subtree {
                    job = job.inert_subtree(key);
                }
                Ok((
                    PendingPatch {
                        grant: self,
                        kind: PendingKind::Component(review),
                    },
                    PatchJob {
                        kind: JobKind::Component(job),
                    },
                ))
            },
            PatchTarget::Module { name } => {
                let ordered = order_module_grants(name, grants)?;
                let picked = ordered
                    .last()
                    .map(|grant| grant.owner)
                    .ok_or(CaptureError::Denied)?;
                ws.check_module_owners(name, picked)?;
                let mut draws = Vec::with_capacity(ordered.len());
                for grant in ordered {
                    let revision = ws.component_revision(grant.owner, grant)?;
                    let capture = ws.capture_component(grant.owner, &revision, grant)?;
                    capture.checked_module_path(ws, grant, name, &self.before)?;
                    draws.push((capture, grant));
                }
                let evidence: Vec<_> = draws.iter().map(|(draw, grant)| (draw, *grant)).collect();
                // Passing `(0, 0)` requires an exact `candidate.interface() == self.interface`
                // match while exercising full isolated Luau parse/compile & strict evaluation.
                let mut replay = ws.prepare_threshold_change(
                    name,
                    &self.before,
                    &self.after,
                    (0, 0),
                    &evidence,
                )?;
                if let Some(key) = inert_subtree {
                    replay = replay.inert_subtree(key);
                }
                let ticket = Arc::new(());
                Ok((
                    PendingPatch {
                        grant: self,
                        kind: PendingKind::Module {
                            picked,
                            draws,
                            ticket: ticket.clone(),
                        },
                    },
                    PatchJob {
                        kind: JobKind::Module { ticket, replay },
                    },
                ))
            },
        }
    }
}

enum PendingKind {
    Component(LocalReview),
    Module {
        picked: &'static str,
        draws: Vec<(ComponentCapture, CaptureGrant<'static>)>,
        ticket: Arc<()>,
    },
}

/// Host-local half of an in-flight general patch review.
pub struct PendingPatch {
    grant: PatchGrant,
    kind: PendingKind,
}

enum JobKind {
    Component(ComponentJob),
    Module {
        ticket: Arc<()>,
        replay: ComponentReplay,
    },
}

/// Owned, `Send + 'static` worker replay job with no references to live VMs.
pub struct PatchJob {
    kind: JobKind,
}

enum CheckedKind {
    Component(CheckedComponent),
    Module {
        ticket: Arc<()>,
        inert: Vec<Option<InertView>>,
    },
}

/// Opaque worker verification output bound to the host's [PendingPatch] ticket.
pub struct CheckedPatch {
    kind: CheckedKind,
    changed: Vec<bool>,
}

enum PreviewKind {
    Component(LocalPreview),
    Module {
        picked: &'static str,
        draws: Vec<(ComponentCapture, CaptureGrant<'static>)>,
        inert: Vec<Option<InertView>>,
    },
}

/// Verified host-only preview ready for inert display and explicit approval.
pub struct PatchPreview {
    grant: PatchGrant,
    kind: PreviewKind,
    changed: Vec<bool>,
}

impl PatchJob {
    /// Parse, compile, and strictly evaluate the candidate Luau in isolated VMs
    /// for every captured consumer, running `check(index, old_view, new_view)`
    /// before projecting passive [InertView]s.
    pub fn run_inert(
        self,
        mut check: impl FnMut(usize, Node, &Node) -> Result<(), CaptureError>,
    ) -> Result<CheckedPatch, CaptureError> {
        let mut changed = Vec::new();
        let observe = |index: usize, old: Node, new: &Node| -> Result<(), CaptureError> {
            let diff = old != *new;
            check(index, old, new)?;
            changed.push(diff);
            Ok(())
        };
        let kind = match self.kind {
            JobKind::Component(job) => CheckedKind::Component(job.run_inert(observe)?),
            JobKind::Module { ticket, replay } => {
                let inert = replay.run_inert(observe)?.into_iter().map(Some).collect();
                CheckedKind::Module { ticket, inert }
            },
        };
        Ok(CheckedPatch { kind, changed })
    }
}

impl PendingPatch {
    /// Accept only the matching worker output and revalidate every live consumer.
    pub fn finish(
        self,
        ws: &Workspace,
        checked: CheckedPatch,
    ) -> Result<PatchPreview, CaptureError> {
        let kind = match (self.kind, checked.kind) {
            (PendingKind::Component(review), CheckedKind::Component(checked_component)) => {
                PreviewKind::Component(review.finish(ws, checked_component)?)
            },
            (
                PendingKind::Module {
                    picked,
                    draws,
                    ticket,
                },
                CheckedKind::Module {
                    ticket: checked_ticket,
                    inert,
                },
            ) => {
                if !Arc::ptr_eq(&ticket, &checked_ticket) {
                    return Err(CaptureError::Stale);
                }
                recheck_module(
                    ws,
                    self.grant.target.name(),
                    picked,
                    &self.grant.before,
                    &draws,
                )?;
                PreviewKind::Module {
                    picked,
                    draws,
                    inert,
                }
            },
            _ => return Err(CaptureError::Stale),
        };
        Ok(PatchPreview {
            grant: self.grant,
            kind,
            changed: checked.changed,
        })
    }
}

impl PatchPreview {
    pub fn grant(&self) -> &PatchGrant {
        &self.grant
    }

    pub fn changed_flags(&self) -> &[bool] {
        &self.changed
    }

    pub(in crate::window_agent) fn consumer_revisions(
        &self,
    ) -> Vec<(CaptureGrant<'static>, String)> {
        match &self.kind {
            PreviewKind::Component(preview) => preview.consumer_revisions(),
            PreviewKind::Module { draws, .. } => draws
                .iter()
                .map(|(draw, grant)| (*grant, draw.revision().to_owned()))
                .collect(),
        }
    }

    pub(in crate::window_agent) fn picked_owner(&self) -> Option<&'static str> {
        match &self.kind {
            PreviewKind::Component(_) => None,
            PreviewKind::Module { picked, .. } => Some(*picked),
        }
    }

    /// Move all checked inert views into passive preview workspaces in capture order.
    pub fn take_all_inert_workspaces(
        &mut self,
        ws: &Workspace,
    ) -> Result<Vec<(&'static str, Workspace)>, CaptureError> {
        match &mut self.kind {
            PreviewKind::Component(preview) => preview.take_all_inert_workspaces(ws),
            PreviewKind::Module {
                picked,
                draws,
                inert,
            } => {
                recheck_module(
                    ws,
                    self.grant.target.name(),
                    picked,
                    &self.grant.before,
                    draws,
                )?;
                if inert.len() != draws.len() || inert.iter().any(Option::is_none) {
                    return Err(CaptureError::Missing);
                }
                inert
                    .iter_mut()
                    .zip(draws.iter())
                    .map(|(view, (_, grant))| {
                        let view = view.take().ok_or(CaptureError::Missing)?;
                        Ok((grant.owner, view.into_workspace(ws)))
                    })
                    .collect()
            },
        }
    }

    /// Revalidate disk baseline bytes and every live consumer at approval.
    pub fn approve(
        self,
        ws: &Workspace,
        current_source: &str,
    ) -> Result<ApprovedPatch, CaptureError> {
        match self.kind {
            PreviewKind::Component(preview) => preview.approve(ws, current_source),
            PreviewKind::Module { picked, draws, .. } => {
                if current_source != self.grant.before {
                    return Err(CaptureError::Stale);
                }
                let name = self.grant.target.name();
                recheck_module(ws, name, picked, &self.grant.before, &draws)?;
                let (base_draw, base_grant) = draws.first().ok_or(CaptureError::Missing)?;
                ModuleReview::new(base_draw, name, &self.grant.before, &self.grant.after)?.approve(
                    ws,
                    *base_grant,
                    current_source,
                )
            },
        }
    }
}

fn order_module_grants(
    module: &str,
    grants: &[CaptureGrant<'static>],
) -> Result<Vec<CaptureGrant<'static>>, CaptureError> {
    if grants.len() > 2 {
        return Err(CaptureError::Denied);
    }
    let mut base = None;
    let mut mount = None;
    for &grant in grants {
        if grant.owner == module {
            if base.replace(grant).is_some() {
                return Err(CaptureError::Denied);
            }
        } else if mount.replace(grant).is_some() {
            return Err(CaptureError::Denied);
        }
    }
    let base = base.ok_or(CaptureError::Denied)?;
    let mut ordered = vec![base];
    if let Some(mount) = mount {
        ordered.push(mount);
    }
    Ok(ordered)
}

fn recheck_module(
    ws: &Workspace,
    module: &str,
    picked: &str,
    before: &str,
    draws: &[(ComponentCapture, CaptureGrant<'static>)],
) -> Result<(), CaptureError> {
    ws.check_module_owners(module, picked)?;
    for (draw, grant) in draws {
        draw.checked_module_path(ws, *grant, module, before)?;
    }
    Ok(())
}

fn validate_target(target: &PatchTarget) -> Result<(), CaptureError> {
    let name = target.name();
    if name == moonframe_core::SHELL
        || name.contains(':')
        || !moonframe_core::entries::module_name(name)
    {
        return Err(CaptureError::Denied);
    }
    Ok(())
}

fn is_identifier(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn validate_meta(feature: &str, description: &str) -> Result<(), CaptureError> {
    if !is_identifier(feature) {
        return Err(CaptureError::Unsupported);
    }
    if description.is_empty()
        || description.len() > MAX_DESCRIPTION_LEN
        || description.trim() != description
        || description.chars().any(char::is_control)
    {
        return Err(CaptureError::Unsupported);
    }
    Ok(())
}

fn apply_op(before: &str, op: &PatchOp) -> Result<String, CaptureError> {
    match op {
        PatchOp::Span { range, replacement } => {
            if range.start > range.end
                || range.end > before.len()
                || !before.is_char_boundary(range.start)
                || !before.is_char_boundary(range.end)
            {
                return Err(CaptureError::Unsupported);
            }
            let mut after = String::with_capacity(before.len() - range.len() + replacement.len());
            after.push_str(&before[..range.start]);
            after.push_str(replacement);
            after.push_str(&before[range.end..]);
            Ok(after)
        },
        PatchOp::Anchor {
            anchor,
            replacement,
        } => {
            if anchor.is_empty() || anchor == replacement {
                return Err(CaptureError::Unsupported);
            }
            let (start, len) = unique_match(before, anchor)?;
            let mut after = String::with_capacity(before.len() - len + replacement.len());
            after.push_str(&before[..start]);
            after.push_str(replacement);
            after.push_str(&before[start + len..]);
            Ok(after)
        },
        PatchOp::Property {
            anchor,
            property,
            value,
        } => apply_property(before, anchor, property, value),
    }
}

fn unique_match(source: &str, needle: &str) -> Result<(usize, usize), CaptureError> {
    let mut matches = source.match_indices(needle);
    let (start, matched) = matches.next().ok_or(CaptureError::Missing)?;
    if matches.next().is_some() {
        return Err(CaptureError::Denied);
    }
    Ok((start, matched.len()))
}

fn apply_property(
    before: &str,
    anchor: &str,
    property: &str,
    value: &str,
) -> Result<String, CaptureError> {
    if anchor.is_empty()
        || anchor.contains(['\n', '\r'])
        || !is_identifier(property)
        || value.is_empty()
        || value.len() > MAX_VALUE_LEN
        || value.trim() != value
        || value.chars().any(char::is_control)
    {
        return Err(CaptureError::Unsupported);
    }
    let (anchor_start, _) = unique_match(before, anchor)?;
    let line_start = before[..anchor_start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = before[anchor_start..]
        .find('\n')
        .map_or(before.len(), |i| anchor_start + i);
    let line = &before[line_start..line_end];
    let rel_anchor = anchor_start - line_start;
    let rel_end = rel_anchor + anchor.len();
    let (open, close) =
        find_anchor_table(line, rel_anchor, rel_end).ok_or(CaptureError::Unsupported)?;
    let body = &line[open + 1..close];
    let replacement = if let Some(val_range) = find_property_value(body, property)? {
        let mut next = String::with_capacity(body.len() - val_range.len() + value.len());
        next.push_str(&body[..val_range.start]);
        next.push_str(value);
        next.push_str(&body[val_range.end..]);
        next
    } else {
        insert_property(body, property, value)
    };
    let mut after = String::with_capacity(before.len() - body.len() + replacement.len());
    after.push_str(&before[..line_start + open + 1]);
    after.push_str(&replacement);
    after.push_str(&before[line_start + close..]);
    Ok(after)
}

/// If `bytes[start..]` starts a Luau long-bracket delimiter (`[[`, `[=[`, ...),
/// return the index immediately after its matching closing delimiter (`]]`, `]=]`,
/// ...), or `bytes.len()` if unclosed on this slice.
fn skip_long_bracket(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start) != Some(&b'[') {
        return None;
    }
    let mut eq = 0usize;
    while bytes.get(start + 1 + eq) == Some(&b'=') {
        eq += 1;
    }
    if bytes.get(start + 1 + eq) != Some(&b'[') {
        return None;
    }
    let mut pos = start + 2 + eq;
    while pos < bytes.len() {
        if bytes[pos] == b']'
            && pos + 1 + eq < bytes.len()
            && bytes[pos + 1..pos + 1 + eq].iter().all(|&b| b == b'=')
            && bytes[pos + 1 + eq] == b']'
        {
            return Some(pos + 2 + eq);
        }
        pos += 1;
    }
    Some(bytes.len())
}

/// Select the table `{ ... }` targeted by `rel_anchor..rel_end` on `line`:
/// 1. If the anchor itself contains a `{` outside strings/comments, pick the first one.
/// 2. Else pick the innermost table enclosing the anchor (`open < rel_anchor && close >= rel_end`),
///    so anchoring on `key = "target"` never jumps forward into a child table.
/// 3. Else fall back to the first table starting at or after `rel_end`.
fn find_anchor_table(line: &str, rel_anchor: usize, rel_end: usize) -> Option<(usize, usize)> {
    let bytes = line.as_bytes();
    let mut stack: Vec<usize> = Vec::new();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let mut idx = 0usize;
    while idx < bytes.len() {
        let b = bytes[idx];
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                quote = None;
            }
            idx += 1;
            continue;
        }
        if b == b'-' && bytes.get(idx + 1) == Some(&b'-') {
            if let Some(next) = skip_long_bracket(bytes, idx + 2) {
                idx = next;
                continue;
            }
            break;
        }
        if b == b'['
            && let Some(next) = skip_long_bracket(bytes, idx)
        {
            idx = next;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'{' => stack.push(idx),
            b'}' => {
                if let Some(open) = stack.pop() {
                    pairs.push((open, idx));
                }
            },
            _ => {},
        }
        idx += 1;
    }
    if let Some(pair) = pairs
        .iter()
        .copied()
        .filter(|&(open, _)| open >= rel_anchor && open < rel_end)
        .min_by_key(|&(open, _)| open)
    {
        return Some(pair);
    }
    if let Some(pair) = pairs
        .iter()
        .copied()
        .filter(|&(open, close)| open < rel_anchor && close >= rel_end)
        .max_by_key(|&(open, _)| open)
    {
        return Some(pair);
    }
    pairs
        .into_iter()
        .filter(|&(open, _)| open >= rel_end)
        .min_by_key(|&(open, _)| open)
}

fn find_property_value(body: &str, property: &str) -> Result<Option<Range<usize>>, CaptureError> {
    let bytes = body.as_bytes();
    let mut i = 0;
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let mut found: Option<Range<usize>> = None;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            if let Some(next) = skip_long_bracket(bytes, i + 2) {
                i = next;
                continue;
            }
            break;
        }
        if b == b'['
            && let Some(next) = skip_long_bracket(bytes, i)
        {
            i = next;
            continue;
        }
        match b {
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
            },
            b'{' | b'(' | b'[' => {
                depth += 1;
                i += 1;
            },
            b'}' | b')' | b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
            },
            _ if depth == 0 && (b.is_ascii_alphabetic() || b == b'_') => {
                let ident_start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let ident = &body[ident_start..i];
                let mut j = i;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if ident == property
                    && bytes.get(j) == Some(&b'=')
                    && bytes.get(j + 1) != Some(&b'=')
                {
                    j += 1;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    let val_start = j;
                    let val_end = scan_value_end(body, val_start)?;
                    if found.replace(val_start..val_end).is_some() {
                        return Err(CaptureError::Denied);
                    }
                    i = val_end;
                }
            },
            _ => {
                i += 1;
            },
        }
    }
    Ok(found)
}

fn scan_value_end(body: &str, start: usize) -> Result<usize, CaptureError> {
    let bytes = body.as_bytes();
    let mut i = start;
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            if let Some(next) = skip_long_bracket(bytes, i + 2) {
                i = next;
                continue;
            }
            break;
        }
        if b == b'['
            && let Some(next) = skip_long_bracket(bytes, i)
        {
            i = next;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'{' | b'(' | b'[' => depth += 1,
            b'}' | b')' | b']' => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            },
            b',' if depth == 0 => break,
            _ => {},
        }
        i += 1;
    }
    if quote.is_some() || depth != 0 {
        return Err(CaptureError::Unsupported);
    }
    let trimmed = body[start..i].trim_end();
    if trimmed.is_empty() {
        return Err(CaptureError::Unsupported);
    }
    Ok(start + trimmed.len())
}

fn insert_property(body: &str, property: &str, value: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return format!(" {property} = {value} ");
    }
    let without_trailing = body.trim_end();
    let trailing_ws = &body[without_trailing.len()..];
    if without_trailing.ends_with(',') {
        format!("{without_trailing} {property} = {value},{trailing_ws}")
    } else {
        format!("{without_trailing}, {property} = {value}{trailing_ws}")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
