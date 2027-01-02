//! The single-instance check an app can run at the very top of its `main`,
//! before its own start-up ([`Moonframe::hand_over_if_running`]): the
//! command line read as `run` reads it, so the lock and the running app it
//! hands over to are the ones `run` would find.

use {
    super::args::parse_args,
    crate::{launch::Moonframe, packages},
    std::process::ExitCode,
};

/// `None` when the launch goes on: this one now holds the lock, or it is
/// no window run (a command, a helper, `--help`, a mistake `run` will
/// report). Else the code to exit with, the running app asked to come
/// forward with the links on the command line.
pub(crate) fn hand_over_if_running(launch: &mut Moonframe) -> Option<ExitCode> {
    #[cfg(all(unix, feature = "chat"))]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "workflow")
    {
        return None;
    }
    if !launch.single_instance || crate::helper::asked() || crate::mcp::asked() {
        return None;
    }
    // As `run` takes them: the app's own options (its hook runs here, once;
    // `run` finds it taken), then Moonframe's.
    let argv = std::env::args().skip(1).collect();
    let argv = crate::launch::take_options(launch, argv).ok()?;
    if !packages::valid_name(&launch.identity.name) {
        return None;
    }
    // The folders are the app's: named from its identity, as `run` names
    // them (it sets the same one).
    let _ = crate::IDENTITY.set(launch.identity.clone());
    let host = launch.app.as_ref().filter(|_| launch.identity.hosted);
    if launch.identity.hosted && host.is_none() {
        return None;
    }
    let args = parse_args(argv, host, &launch.keep, launch.project.as_deref())
        .ok()
        .flatten()?;
    if !args.opens_window() {
        return None;
    }
    let user = args.folders.user.as_ref()?;
    crate::instance::claim_or_hand_over(user, args.folders.profile.as_deref(), args.links)
}
