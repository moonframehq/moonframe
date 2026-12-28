//! Joins changes not saved yet with what another profile saved meanwhile.

use {
    crate::{Var, var::MAX_NAME},
    secrecy::ExposeSecret as _,
};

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
        let clash = merged.iter().find(|other| taken(other, &var, &var.name));
        if let Some(clash) = clash {
            // The same one added on both sides.
            if was.is_none() && same_value(clash, &var) && clash.secret == var.secret {
                continue;
            }
            // Each passed as free where it was named: both are kept, and the
            // user sees them.
            var.name = free_name(&merged, &var);
        }
        match was.and_then(|_| find(&merged, var.id)) {
            Some(at) => merged[at] = var,
            None => merged.push(var),
        }
    }
    merged
}

/// Whether `other` is another than `var` and has `name` where `var` is given.
fn taken(other: &Var, var: &Var, name: &str) -> bool {
    other.id != var.id && other.name == name && other.scope == var.scope
}

/// The first of `NAME_2`, `NAME_3`… no other has where `var` is given.
fn free_name(vars: &[Var], var: &Var) -> String {
    // Room for the number: a name has a longest length.
    let stem: String = var.name.chars().take(MAX_NAME - 8).collect();
    let mut count = 2_u32;
    loop {
        let name = format!("{stem}_{count}");
        if !vars.iter().any(|other| taken(other, var, &name)) {
            return name;
        }
        count += 1;
    }
}

fn same_value(one: &Var, other: &Var) -> bool {
    one.value.expose_secret() == other.value.expose_secret()
}

/// Leaves in `ours` only what it changed since `was`, the rest as `theirs`
/// has it: a scope narrowed there is not widened by a host noted here.
fn join(was: &Var, ours: &mut Var, theirs: &Var) {
    if ours.name == was.name {
        ours.name.clone_from(&theirs.name);
    }
    // A key's folder goes with the scope that names it.
    let within = |var: &Var| var.ssh.as_ref().and_then(|ssh| ssh.within.clone());
    if ours.scope == was.scope && within(ours) == within(was) {
        ours.scope = theirs.scope.clone();
        if let Some(ssh) = &mut ours.ssh {
            ssh.within = within(theirs);
        }
    }
    // A value and whether it is secret go together: every mod reads a plain
    // one, so only who typed it may have made it so.
    if same_value(ours, was) && ours.secret == was.secret {
        ours.value = theirs.value.clone();
        ours.secret = theirs.secret;
    } else if theirs.secret && !was.secret {
        ours.secret = true;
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
