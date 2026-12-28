//! Joins changes not saved yet with what another profile saved meanwhile.

use crate::Var;

/// `theirs`, the record as it is now, with what `ours` changed since `base`,
/// the record both began from.
pub(crate) fn merge(base: &[Var], ours: Vec<Var>, theirs: Vec<Var>) -> Vec<Var> {
    let find = |vars: &[Var], id: u64| vars.iter().position(|var| var.id == id);
    let mut merged = theirs;
    // Those deleted here.
    merged.retain(|var| find(base, var.id).is_none() || find(&ours, var.id).is_some());
    for mut var in ours {
        let was = find(base, var.id).map(|at| &base[at]);
        if was.is_some_and(|was| was.to_kept() == var.to_kept()) {
            continue;
        }
        let at = was.and_then(|_| find(&merged, var.id));
        // A key deleted there has no file any more.
        if at.is_none() && was.is_some() && var.ssh.is_some() {
            continue;
        }
        // Hosts are noted, confirmed and dismissed one at a time: each side's
        // changes are kept.
        if let (Some(at), Some(was), Some(ssh)) = (at, was, &mut var.ssh)
            && let (Some(was), Some(theirs)) = (&was.ssh, &merged[at].ssh)
        {
            ssh.hosts = names(&was.hosts, &ssh.hosts, &theirs.hosts);
            ssh.waiting = names(&was.waiting, &ssh.waiting, &theirs.waiting);
            ssh.waiting.retain(|host| !ssh.hosts.contains(host));
        }
        let clash = merged.iter().position(|other| {
            other.id != var.id && other.name == var.name && other.scope == var.scope
        });
        if let Some(clash) = clash {
            // A key an agent may have had put on hosts is never dropped.
            if merged[clash].ssh.is_some() {
                continue;
            }
            merged.remove(clash);
        }
        match was.and_then(|_| find(&merged, var.id)) {
            Some(at) => merged[at] = var,
            None => {
                if find(&merged, var.id).is_some() {
                    var.id = merged.iter().map(|var| var.id).max().unwrap_or(0) + 1;
                }
                merged.push(var);
            },
        }
    }
    merged
}

/// `theirs` without the names `ours` removed since `base`, then those it added.
fn names(base: &[String], ours: &[String], theirs: &[String]) -> Vec<String> {
    let kept = theirs
        .iter()
        .filter(|name| ours.contains(name) || !base.contains(name));
    let added = ours
        .iter()
        .filter(|name| !base.contains(name) && !theirs.contains(name));
    kept.chain(added).cloned().collect()
}
