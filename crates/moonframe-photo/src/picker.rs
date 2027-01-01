//! Only the native dialog callback may attach paths to a ticket. A ticket is
//! consumed once and disappears when the requesting session is replaced.
use {
    super::{OWNER, PICK, Panel},
    moonframe_core::{Data, Pick, PickKind},
    std::{
        collections::HashMap,
        path::PathBuf,
        sync::{LazyLock, Mutex},
    },
};

struct Pending {
    window: u64,
    panel: Panel,
    chosen: Option<Vec<PathBuf>>,
}
static PENDING: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(Default::default);

pub(super) struct Ticket(pub String);
impl Drop for Ticket {
    fn drop(&mut self) {
        PENDING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}
impl Ticket {
    pub fn issue(window: u64, panel: Panel) -> Result<Self, String> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).map_err(|_| "Could not start the picker.")?;
        let token = format!("{:032x}", u128::from_be_bytes(bytes));
        PENDING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(token.clone(), Pending {
                window,
                panel,
                chosen: None,
            });
        Ok(Self(token))
    }

    pub fn redeem(self, panel: Panel, token: &str, paths: &[PathBuf]) -> Result<(), String> {
        if token != self.0 || paths.is_empty() {
            return Err(PICK.into());
        }
        let pending = PENDING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(token)
            .ok_or(PICK)?;
        if pending.panel != panel || pending.chosen.as_deref() != Some(paths) {
            return Err(PICK.into());
        }
        Ok(())
    }
}

pub fn owns_picker(owner: &str) -> bool {
    owner == OWNER
}

/// Called on the host's background executor. Bind the actual filtered
/// selection before the answer crosses into the plugin's message channel.
pub fn picker_answer(window: u64, pick: &Pick, picked: Option<Vec<PathBuf>>) -> Data {
    let paths = picked.and_then(|paths| {
        paths
            .into_iter()
            .map(|path| {
                let real = if pick.kind == PickKind::Save {
                    path.parent()?.canonicalize().ok()?.join(path.file_name()?)
                } else {
                    path.canonicalize().ok()?
                };
                // Data paths must round-trip exactly, including non-ASCII names.
                real.to_str()?;
                Some(real)
            })
            .collect::<Option<Vec<_>>>()
    });
    let answer = pick.answer(paths);
    if authorize_picker(window, pick.kind, &answer) {
        answer
    } else {
        pick.answer(None)
    }
}

pub(super) fn authorize_picker(window: u64, kind: PickKind, answer: &Data) -> bool {
    let Some(Data::String(token)) = answer.get("token") else {
        return false;
    };
    let paths = match (answer.get("paths"), answer.get("path")) {
        (Some(Data::List(paths)), None) => paths
            .iter()
            .map(|p| match p {
                Data::String(s) => Some(PathBuf::from(s)),
                _ => None,
            })
            .collect::<Option<Vec<_>>>(),
        (None, Some(Data::String(s))) => Some(vec![PathBuf::from(s)]),
        _ => None,
    };
    let mut map = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    let Some(grant) = map.get_mut(token) else {
        return false;
    };
    if grant.window != window || grant.chosen.is_some() {
        return false;
    }
    let expected = match grant.panel {
        Panel::Open | Panel::Import => PickKind::Open,
        Panel::Card | Panel::Folder => PickKind::Folder,
        Panel::Save | Panel::Batch => PickKind::Save,
    };
    if kind != expected
        || paths.as_ref().is_none_or(Vec::is_empty)
        || answer.get("cancelled").is_some()
    {
        map.remove(token);
        return false;
    }
    grant.chosen = paths;
    true
}
