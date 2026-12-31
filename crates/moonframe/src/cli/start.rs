//! Settling how this run starts: what it logs, its runtime and name, and
//! what the user chose for it before.

use {
    super::developer_file,
    crate::{
        launch::Moonframe,
        packages,
        paths::{self, Folders},
    },
    std::{fs, process::ExitCode, sync::atomic::Ordering},
};

/// Sends events to stderr, the trace and the app's own layers.
pub(super) fn log(launch: &mut Moonframe) {
    use tracing_subscriber::{Layer as _, layer::SubscriberExt as _, util::SubscriberInitExt as _};
    // `RUST_LOG` (else the app's filter) says what reaches stderr; the
    // app's own layers see every event and filter for themselves.
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(&launch.log));
    // An empty list of layers tells tracing its most verbose level is
    // OFF, which turns every event off, the perf log's included: add
    // the app's layers only when it has some.
    let layers = std::mem::take(&mut launch.log_layers);
    tracing_subscriber::registry()
        .with((!layers.is_empty()).then_some(layers))
        .with(crate::trace::layer())
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(std::io::stderr)
                .with_filter(filter),
        )
        .init();
}

/// The app's tokio runtime, else the one `run` is called in
/// (`#[tokio::main]`), for async providers and views.
#[cfg(feature = "tokio")]
pub(super) fn use_runtime(launch: &Moonframe) {
    if let Some(runtime) = launch
        .runtime
        .clone()
        .or_else(|| moonframe_providers::tokio::runtime::Handle::try_current().ok())
        && !moonframe_providers::set_runtime(runtime)
    {
        tracing::warn!(
            "a current-thread tokio runtime would never run beside the window; using one of Moonframe's own"
        );
    }
}

/// Runs as the app `launch` names, once its name can be one.
pub(super) fn take_name(launch: &Moonframe) -> Result<(), ExitCode> {
    let name = &launch.identity.name;
    if !packages::valid_name(name) {
        eprintln!("`{name}` cannot name an app: use a-z, 0-9, - and _");
        return Err(ExitCode::from(2));
    }
    // Set already by an early `hand_over_if_running`: that one stands, so
    // it should name the same app.
    if let Err(asked) = crate::IDENTITY.set(launch.identity.clone())
        && let Some(set) = crate::IDENTITY.get()
        && (set.name != asked.name || set.id != asked.id)
    {
        tracing::warn!(
            "`hand_over_if_running` ran as {} ({}); this run is {} ({}) but keeps the first",
            set.name,
            set.id,
            asked.name,
            asked.id
        );
    }
    // Embedded miniapps wait for the cache, which the identity names.
    let unwritten = launch.entries.set_files_dir(paths::cache().join("entries"));
    if !unwritten.is_empty() {
        for error in unwritten {
            eprintln!("{error}");
        }
        return Err(ExitCode::FAILURE);
    }
    Ok(())
}

/// Makes the user's folder and settles Developer Mode, the title and where
/// updates come from. `release` is what this run asks for.
pub(super) fn settle(folders: &Folders, release: Option<bool>) {
    // The user's folder, or the bundled app's profile in it, exists from
    // the first run, so it is watched and easy to find.
    if let Some(own) = folders.own()
        && let Err(error) = fs::create_dir_all(&own)
    {
        tracing::warn!("cannot create {}: {error}", own.display());
    }
    // Developer Mode (Components, Inspect Element, the Developer tools,
    // Reload Modules) is on until the user turns it off in the app menu,
    // in every build: changing the app as it runs is what Moonframe is
    // for. `--release` and `--dev` override the choice for this run. An
    // app that must never show the tools leaves out the `studio` feature.
    let developer_file = developer_file(folders.profile.as_deref());
    let chosen = crate::developer_choice(&developer_file).map(|on| !on);
    let _ = crate::DEVELOPER_FILE.set(developer_file);
    crate::RELEASE.store(release.or(chosen).unwrap_or_default(), Ordering::Relaxed);
    let _ = crate::TITLE.set(crate::variants::title(folders.title()));
    #[cfg(feature = "updates")]
    {
        let _ = crate::update::SOURCE.set(folders.updates());
        crate::update::load_beta(folders.profile.as_deref());
        crate::update::load_later(folders.profile.as_deref());
        // A run from source, or without the user's folder, is no update.
        if crate::update::checks_by_itself()
            && folders.user.is_some()
            && let Some(source) = crate::update::source()
        {
            crate::update::load_seen(folders.profile.as_deref(), &source.version);
        }
    }
    crate::dock::set_name(&crate::title());
    tracing::info!(
        "starting {} ({}{}) on {}",
        crate::title(),
        folders.app_id(),
        if crate::release() {
            ", release"
        } else {
            ""
        },
        folders.roots()
    );
}

/// Simple's concurrent startup leaves free pages scattered across glibc
/// arenas. Return those pages once, on a worker after opening the window.
/// Leave the allocator's normal thresholds and concurrency alone.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[allow(
    unsafe_code,
    reason = "glibc's thread-safe malloc_trim has no safe wrapper"
)]
pub(super) fn release_startup_memory() {
    let started = std::time::Instant::now();
    // SAFETY: malloc_trim takes a byte count, no pointers. It can run
    // alongside other allocations and only releases unused pages.
    unsafe { libc::malloc_trim(0) };
    tracing::debug!(target: "moonframe::perf", elapsed = ?started.elapsed(), "trimmed startup heap");
}
