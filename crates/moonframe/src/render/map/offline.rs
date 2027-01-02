//! Maps that draw only the tiles and routes kept already, as in a replay of a
//! window: what it showed then must not be asked for now. Tiles are on the
//! disk; the routes a window drew are kept in its recording.

#[cfg(all(feature = "replay", target_os = "macos"))]
pub(crate) use kept::{begin, save, see_anew};
use {super::routing::Way, std::sync::Arc};

#[cfg(all(feature = "replay", target_os = "macos"))]
mod kept {
    use {
        super::Way,
        std::{
            collections::HashMap,
            io,
            path::Path,
            sync::{Arc, OnceLock},
        },
    };

    /// The routes' file in a recording.
    const ROUTES: &str = "routes.json";

    /// The routes there are, once maps ask for nothing.
    pub(super) static KNOWN: OnceLock<HashMap<String, Arc<Way>>> = OnceLock::new();

    /// From here on, no map of this process asks for anything: routes are those
    /// of the recording in `folder`.
    pub(crate) fn begin(folder: &Path) {
        let read = std::fs::read(folder.join(ROUTES)).unwrap_or_default();
        let ways: HashMap<String, Way> = serde_json::from_slice(&read).unwrap_or_default();
        let ways = ways.into_iter().map(|(ask, way)| (ask, Arc::new(way)));
        let _ = KNOWN.set(ways.collect());
    }

    /// A recording begins: only the routes drawn from now on are part of it.
    pub(crate) fn see_anew() {
        super::super::routing::see_anew();
    }

    /// Keeps the routes drawn since in the recording in `folder`.
    pub(crate) fn save(folder: &Path) -> io::Result<()> {
        let seen = super::super::routing::seen();
        if seen.is_empty() {
            return Ok(());
        }
        let ways: HashMap<&str, &Way> = (seen.iter())
            .map(|(ask, way)| (ask.as_str(), way.as_ref()))
            .collect();
        let file = moonframe_replay::private_file(&folder.join(ROUTES))?;
        serde_json::to_writer(io::BufWriter::new(file), &ways).map_err(io::Error::other)
    }
}

/// The way a recording kept for what a route is asked with.
pub(super) fn way(ask: &str) -> Option<Arc<Way>> {
    #[cfg(all(feature = "replay", target_os = "macos"))]
    return kept::KNOWN.get()?.get(ask).cloned();
    #[cfg(not(all(feature = "replay", target_os = "macos")))]
    {
        let _ = ask;
        None
    }
}

/// Called right before anything is asked for: an error where nothing may be.
pub(super) fn check() -> Result<(), String> {
    if crate::player::running() {
        return Err("this app asks for nothing".to_owned());
    }
    #[cfg(all(feature = "replay", target_os = "macos"))]
    if kept::KNOWN.get().is_some() {
        return Err("this window asks for nothing".to_owned());
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    /// In a process of its own, as it is for as long as one lasts.
    #[test]
    fn an_exported_app_asks_for_no_tile_or_route() {
        const CHILD: &str = "MOONFRAME_TEST_EXPORTED_APP";
        if std::env::var_os(CHILD).is_some() {
            assert_eq!(super::check(), Ok(()));
            crate::player::set_running();
            assert!(super::check().is_err());
            return;
        }
        let name = std::thread::current().name().unwrap().to_owned();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && said.contains("1 passed"),
            "{said}"
        );
    }
}
