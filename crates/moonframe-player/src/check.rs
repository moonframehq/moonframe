//! `--check`: whether the app would open, played without a window on a store
//! of its own, and said in one line of JSON.

use {
    crate::content,
    moonframe::{
        moonframe_core::{Persist, player_check},
        player::{Place, Problem, capabilities, roots},
    },
    moonframe_player_kit::validate,
    moonframe_store::durable::{DurableHandle, DurableStore, SaveStatus},
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        process::ExitCode,
        sync::mpsc,
        time::Duration,
    },
};

/// How long one launch's last save may take.
const SAVES: Duration = Duration::from_secs(20);

pub fn run(store: PathBuf) -> ExitCode {
    let checked = std::thread::Builder::new()
        .name("check".to_owned())
        // Luau nests as deep as in the window.
        .stack_size(8 << 20)
        .spawn(move || check(&store))
        .map_err(|error| error.to_string())
        .and_then(|check| check.join().map_err(|_| "the check crashed".to_owned()))
        .unwrap_or_else(|error| report(vec![said(&error, None, None)], &[]));
    println!("{checked}");
    if checked["ok"] == true {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn said(message: &str, location: Option<&str>, fix: Option<&str>) -> Value {
    json!({ "message": message, "location": location, "fix": fix })
}

fn report(problems: Vec<Value>, exercised: &[String]) -> Value {
    json!({ "ok": problems.is_empty(), "problems": problems, "exercised": exercised })
}

fn check(folder: &Path) -> Value {
    let problem = |problem: Problem| {
        report(
            vec![said(&problem.message, None, problem.fix.as_deref())],
            &[],
        )
    };
    let Some(resources) = moonframe::player::resources() else {
        return problem(Problem::new("Nothing was exported beside this program."));
    };
    let package = match validate(&resources) {
        Ok(package) => package,
        Err(error) => {
            let said = said(&error.to_string(), error.location(), error.fix());
            return report(vec![said], &[]);
        },
    };
    let entries = moonframe::Entries::default();
    let profile = package.info.identity.profile();
    let roots = content::register(&entries, &package).and_then(|()| roots(&entries, &profile));
    let roots = match roots {
        Ok(roots) => roots,
        Err(error) => return problem(error),
    };
    let path = Place::within(folder, &profile).store();
    let mut last: Option<DurableHandle> = None;
    let mut open = || {
        if let Some(last) = last.take() {
            saved(&last)?;
        }
        let persist = content::records(&path, package.seed.as_ref())
            .and_then(DurableStore::preload)
            .map_err(|error| error.to_string())?;
        last = Some(persist.handle());
        Ok(Box::new(persist) as Box<dyn Persist>)
    };
    let played = player_check::check(&roots, &capabilities(), &mut open);
    let mut problems: Vec<Value> = (played.problems.iter())
        .map(|problem| {
            said(
                &problem.message,
                problem.location.as_deref(),
                problem.fix.as_deref(),
            )
        })
        .collect();
    if let Some(Err(error)) = last.as_ref().map(saved) {
        problems.push(said(&error, None, None));
    }
    report(problems, &played.exercised)
}

/// Waits until all that one launch left is on the disk.
fn saved(launch: &DurableHandle) -> Result<(), String> {
    let (sender, finished) = mpsc::channel();
    launch.finish(move |status| {
        let _ = sender.send(status);
    });
    match finished.recv_timeout(SAVES) {
        Ok(SaveStatus::Saved) => Ok(()),
        _ => Err(match launch.status() {
            SaveStatus::Failed { reason } => format!("its records cannot be saved: {reason}"),
            _ => "its records took too long to save".to_owned(),
        }),
    }
}
