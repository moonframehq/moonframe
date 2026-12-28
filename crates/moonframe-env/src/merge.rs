//! Joins changes not saved yet with what another profile saved meanwhile.

use {crate::Var, secrecy::ExposeSecret as _};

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
        if let (Some(at), Some(was)) = (at, was) {
            join(was, &mut var, &merged[at]);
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

/// Leaves in `ours` only what it changed since `was`, the rest as `theirs`
/// has it: a scope narrowed there is not widened by a host noted here.
fn join(was: &Var, ours: &mut Var, theirs: &Var) {
    if ours.name == was.name {
        ours.name.clone_from(&theirs.name);
    }
    if ours.scope == was.scope {
        ours.scope = theirs.scope.clone();
    }
    // A value goes with being plain here: one typed there since may be a
    // secret, and every mod reads a plain one.
    let same_value = ours.value.expose_secret() == was.value.expose_secret();
    if same_value && ours.secret == was.secret {
        ours.value = theirs.value.clone();
    }
    if ours.secret == was.secret {
        ours.secret = theirs.secret;
    }
    // Hosts are noted, confirmed and dismissed one at a time.
    if let (Some(was), Some(ours), Some(theirs)) = (&was.ssh, &mut ours.ssh, &theirs.ssh) {
        ours.hosts = names(&was.hosts, &ours.hosts, &theirs.hosts);
        ours.waiting = names(&was.waiting, &ours.waiting, &theirs.waiting);
        ours.waiting.retain(|host| !ours.hosts.contains(host));
    }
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
