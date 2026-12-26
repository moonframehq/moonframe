// keep-sorted start
mod account_setup;
mod action;
mod agent;
mod app_icon;
mod archive_backup;
mod cli;
mod columns;
mod composer_windows;
mod date_format;
mod diagnostics;
mod file_export;
mod fonts;
mod forward;
mod history;
mod hooks;
#[cfg(test)]
mod keymap_lint;
mod layout;
#[cfg(any(not(target_os = "macos"), test))]
mod linux_menu;
mod list_source;
mod live_maildir;
mod local;
mod mail_import;
mod mailbox_styles;
mod msgvault;
mod native_reader;
mod navigation;
mod open_files;
mod page;
mod perf;
mod provider;
mod reader_backend;
mod reader_cache;
mod reader_calendar;
mod reader_highlight;
mod reader_message;
mod reader_resources;
mod reader_unsubscribe;
mod reader_worker;
mod remote_images;
mod search_worker;
mod security_settings;
mod sync_slice;
mod toolbar;
mod unread_badges;
// keep-sorted end

use {
    anyhow::Result,
    fs2::FileExt,
    moonframe::{
        Moonframe,
        gpui_kit::{AssetSource, SharedString},
    },
    std::{borrow::Cow, fs::OpenOptions, process::ExitCode},
};

#[derive(moonframe::rust_embed::RustEmbed)]
#[crate_path = "moonframe::rust_embed"]
#[folder = "app"]
struct AppFiles;

#[derive(moonframe::rust_embed::RustEmbed)]
#[crate_path = "moonframe::rust_embed"]
#[folder = "assets"]
#[include = "icons/*.svg"]
struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(Self::get(path).map(|file| file.data))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Self::iter()
            .filter(|name| name.starts_with(path))
            .map(|name| SharedString::from(name.into_owned()))
            .collect())
    }
}

fn run() -> Result<ExitCode> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    // Restore has an explicit new destination and must not initialize or lock
    // the currently selected archive before validating that destination.
    if args.first().is_some_and(|arg| arg == "restore") {
        anyhow::ensure!(
            args.len() == 3,
            "Usage: moonmail restore BACKUP NEW_ARCHIVE_DIRECTORY"
        );
        archive_backup::restore(args[1].as_ref(), args[2].as_ref())?;
        println!("Restored archive to {}.", args[2]);
        return Ok(ExitCode::SUCCESS);
    }
    #[cfg(all(feature = "capture", target_os = "macos"))]
    if let [command, output, helper] = args.as_slice()
        && command == "reader-bench"
    {
        provider::reader_bench::run(output.as_ref(), helper.as_ref())?;
        return Ok(ExitCode::SUCCESS);
    }
    #[cfg(feature = "capture")]
    if let [command, manifest, results] = args.as_slice()
        && command == "reader-fidelity"
    {
        provider::reader_fidelity::run(manifest.as_ref(), results.as_ref())?;
        return Ok(ExitCode::SUCCESS);
    }
    let check = args.iter().any(|arg| arg == "--check")
        || matches!(args.first().map(String::as_str), Some("mockup" | "mockups"));
    let packaging = args.first().is_some_and(|arg| arg == "bundle");
    let temporary = if check || packaging {
        Some(tempfile::tempdir()?)
    } else {
        None
    };
    let root = if let Some(dir) = &temporary {
        dir.path().to_owned()
    } else {
        local::root()?
    };
    // Agent tools run beside the open app as a second archive client, so they
    // skip the app's exclusive lock and its startup recovery.
    match args.first().map(String::as_str) {
        Some("verify-sent") => {
            anyhow::ensure!(args.len() == 2, "Usage: moonmail verify-sent OUTBOX_ID");
            let id = args[1].parse::<i64>()?;
            moonmail_network::repair_sent_copy(&root, id)?;
            println!(
                "{}",
                moonmail_store::Archive::open(&root)?
                    .outbox_item(id)?
                    .sent_copy_detail
            );
            return Ok(ExitCode::SUCCESS);
        },
        Some("agent") => return Ok(agent::cli::run(&root, &args[1..])),
        Some("diagnostics") => {
            let profile = if std::env::var_os("MOONMAIL_DEMO").is_some() {
                diagnostics::Profile::Demo
            } else if moonmail_network::READ_ONLY_BUILD {
                diagnostics::Profile::ReadOnly
            } else {
                diagnostics::Profile::Normal
            };
            let logs_dir = diagnostics::logs_dir(profile);
            let redactor = diagnostics::redact::Redactor::new();
            if let Some(flag) = args.get(1) {
                if flag == "--bundle" {
                    let output = args
                        .get(2)
                        .map(std::path::PathBuf::from)
                        .unwrap_or_else(|| {
                            logs_dir.join(format!(
                                "moonmail-diagnostics-{}.txt",
                                chrono::Utc::now().format("%Y%m%d-%H%M%SZ")
                            ))
                        });
                    let written =
                        diagnostics::bundle::write_bundle(&logs_dir, profile, &output, &redactor)?;
                    println!("Wrote redacted diagnostics bundle to {}", written.display());
                    return Ok(ExitCode::SUCCESS);
                }
                anyhow::bail!("Usage: moonmail diagnostics [--bundle OUTPUT_PATH]");
            }
            let summary = diagnostics::bundle::DiagnosticsSummary::gather(&logs_dir, profile);
            print!("{}", summary.render(&redactor));
            return Ok(ExitCode::SUCCESS);
        },
        Some("mcp") => {
            let auth = agent::mcp::parse_auth(&args[1..])?;
            let stdin = std::io::stdin();
            agent::mcp::serve_auth(&root, auth.as_ref(), stdin.lock(), std::io::stdout().lock())?;
            return Ok(ExitCode::SUCCESS);
        },
        Some("watch") => {
            let opts = hooks::watch::parse_args(&args[1..])?;
            hooks::watch::run(&root, &opts, std::io::stdout().lock())?;
            return Ok(ExitCode::SUCCESS);
        },
        _ => {},
    }
    if args.first().is_some_and(|command| command == "import")
        && let Some(source) = args.get(1)
    {
        mail_import::check_destination(source.as_ref(), &root)?;
    }
    std::fs::create_dir_all(&root)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("app.lock"))?;
    lock.try_lock_exclusive().map_err(|_| {
        anyhow::anyhow!(
            "This archive is already open in Moonmail: {}",
            root.display()
        )
    })?;
    let archive = moonmail_store::Archive::open(&root)?;
    archive.recover_interrupted_sends()?;
    archive.recover_interrupted_sent_copies()?;
    archive.recover_interrupted_moves()?;
    archive.recover_interrupted_folders()?;
    archive.recover_interrupted_hook_runs()?;
    drop(archive);
    let first = args.first().map(String::as_str);
    if !check
        && !packaging
        && std::env::var_os("MOONMAIL_DEMO").is_none()
        && first.is_none_or(|arg| arg == "msgvault" || arg.starts_with('-'))
        && let Some(database) = msgvault::locate()
    {
        match msgvault::detect(&root, &database) {
            Ok(added) => {
                for account in added {
                    eprintln!("Moonmail: connected {account} from {}", database.display());
                }
            },
            Err(error) => eprintln!("Moonmail: msgvault was not connected: {error:#}"),
        }
    }
    open_files::raise_limit();
    if cli::dispatch(&root, &args)? {
        return Ok(ExitCode::SUCCESS);
    }
    let demo = !packaging && (check || std::env::var_os("MOONMAIL_DEMO").is_some());
    let profile = if demo {
        diagnostics::Profile::Demo
    } else if moonmail_network::READ_ONLY_BUILD {
        diagnostics::Profile::ReadOnly
    } else {
        diagnostics::Profile::Normal
    };
    let logs_dir = if temporary.is_some() {
        root.join("logs")
    } else {
        diagnostics::logs_dir(profile)
    };
    if !check && !packaging {
        diagnostics::crash::install(
            logs_dir.clone(),
            diagnostics::crash::CrashContext::current(profile),
        );
    }
    let prior_crash = if !check && !packaging {
        diagnostics::crash::note_unseen_crash(&logs_dir)
    } else {
        None
    };
    let watchdog = if !check && !packaging {
        diagnostics::watchdog::HangWatchdog::start(diagnostics::watchdog::WatchdogConfig::new(
            logs_dir.clone(),
            profile,
        ))
        .ok()
    } else {
        None
    };
    let watchdog_handle = watchdog
        .as_ref()
        .map(diagnostics::watchdog::HangWatchdog::handle);
    if demo {
        moonmail_store::seed_demo(
            &mut moonmail_store::Archive::open(&root)?,
            &moonmail_store::FileBlobs::new(&root),
        )?;
    }
    // An unreadable preferences file gets the default icon here; the mail
    // provider loads the same file and reports the error in the window.
    let icon = fonts::Preferences::load(&root)
        .map(|preferences| preferences.app_icon)
        .unwrap_or_default();
    let (log_layer, log_guard) = diagnostics::logger::layer(logs_dir);
    let mut app = Moonframe::new(if demo { "moonmail-demo" } else { "moonmail" })
        .title("Moonmail")
        .app_id("dev.moonmail.app")
        .version(env!("CARGO_PKG_VERSION"))
        .updates("moonframehq/moonframe")
        .update_tags("moonmail-v")
        .icon(icon.png())
        .keep(["feedback"])
        .log_layer(log_layer)
        .visible_mods_only(true)
        .assets(AppAssets)
        .embedded_app::<AppFiles>()
        .project_dir(env!("CARGO_MANIFEST_DIR"));
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/app");
    if cfg!(debug_assertions) {
        app = app.app_dir(source);
    }
    let font_config = args
        .windows(2)
        .find(|pair| pair[0] == "--user")
        .map(|pair| std::path::PathBuf::from(&pair[1]).join("style.luau"))
        .unwrap_or_else(|| {
            if check || args.iter().any(|arg| arg == "--no-user") {
                root.join("ui/style.luau")
            } else {
                fonts::path(demo)
            }
        });
    let documents = reader_backend::DocumentSlot::default();
    let view_documents = documents.clone();
    let web_documents = moonframe::WebDocumentSlot::default();
    let view_web_documents = web_documents.clone();
    let outbox_documents = reader_backend::DocumentSlot::default();
    let view_outbox = outbox_documents.clone();
    let font_documents = reader_backend::DocumentSlot::default();
    let view_fonts = font_documents.clone();
    let sync = sync_slice::SyncSlice::default();
    let sync_for_mail = sync.clone();
    let calendar = provider::CalendarSlot::new(root.clone(), demo);
    let mail_calendar = calendar.clone();
    #[cfg(any(not(target_os = "macos"), test))]
    let app = app.view("application-menu", |init, window, cx| {
        linux_menu::Bar::new(init.props(), window, cx)
    });
    let (app, windows) = composer_windows::Windows::install(app)?;
    let code = app
        .view("mail-reader", move |init, _, cx| {
            native_reader::ReaderView::new(view_documents.clone(), init.props(), cx)
        })
        .view("mail-webkit-reader", move |init, window, cx| {
            moonframe::WebDocumentView::new(view_web_documents.clone(), init.props(), window, cx)
        })
        .view("outbox-reader", move |init, _, cx| {
            native_reader::ReaderView::new(view_outbox.clone(), init.props(), cx)
        })
        .view("font-reader", move |init, _, cx| {
            native_reader::ReaderView::new(view_fonts.clone(), init.props(), cx)
        })
        .native("sync", move || sync_slice::SyncProvider::new(sync.clone()))
        .native("calendar", move || {
            provider::CalendarProvider::new(calendar.clone())
        })
        .native("mail", move || {
            let mut mail = provider::Mail::new(root.clone(), demo)
                .with_calendar(mail_calendar.clone())
                .with_composers(windows.clone())
                .with_font_config(font_config.clone())
                .with_documents(documents.clone())
                .with_web_documents(web_documents.clone())
                .with_outbox_documents(outbox_documents.clone())
                .with_font_documents(font_documents.clone())
                .with_sync_slice(sync_for_mail.clone())
                .with_prior_crash(prior_crash.clone());
            if let Some(handle) = &watchdog_handle {
                mail = mail.with_watchdog(handle.clone());
            }
            mail
        })
        .run();
    drop(watchdog);
    drop(log_guard);
    Ok(code)
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Moonmail: {error:#}");
            ExitCode::FAILURE
        },
    }
}
