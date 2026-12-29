//! Windows, through the shell: the Start menu's apps (`shell:AppsFolder`,
//! which has those of the Store too), their icons, the clipboard, and what
//! runs.

#![allow(unsafe_code, reason = "Win32 and the shell; see the SAFETY notes")]

#[path = "windows/clipboard.rs"]
mod clipboard;
#[path = "windows/icon.rs"]
mod icon;
#[path = "windows/login.rs"]
pub(crate) mod login;

use {
    crate::apps::{Application, Found},
    std::{
        collections::{HashMap, HashSet},
        path::{Path, PathBuf},
    },
    windows::{
        Win32::{
            Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE},
            Storage::{
                EnhancedStorage::PKEY_Link_TargetParsingPath,
                Packaging::Appx::GetApplicationUserModelId,
            },
            System::{
                Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                    TH32CS_SNAPPROCESS,
                },
                Threading::{
                    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                    QueryFullProcessImageNameW,
                },
            },
            UI::{
                Shell::{
                    BHID_EnumItems, IEnumShellItems, IShellItem, IShellItem2,
                    SHCreateItemFromParsingName, SIGDN, SIGDN_NORMALDISPLAY,
                    SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
                },
                WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL},
            },
        },
        core::{HSTRING, Interface as _, PCWSTR, PWSTR, w},
    },
};
pub(crate) use {
    clipboard::{Board, copy},
    icon::icon,
};

const APPS: &str = "shell:AppsFolder";
/// What a Start menu entry opens when it is an app: others are manuals,
/// links and folders.
const PROGRAMS: [&str; 6] = ["appref-ms", "bat", "cmd", "exe", "msc", "ps1"];

/// COM on this thread, for as long as it lives.
struct Com(bool);

impl Com {
    fn start() -> Self {
        // SAFETY: paired with `CoUninitialize` when it worked.
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: see `start`; every COM object is dropped before.
            unsafe { CoUninitialize() };
        }
    }
}

pub(crate) fn folders() -> Vec<PathBuf> {
    ["APPDATA", "ProgramData"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|base| PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs"))
        .collect()
}

pub(crate) fn apps(_: &HashMap<String, Found>) -> Option<Vec<Found>> {
    let _com = Com::start();
    list()
        .inspect_err(|error| tracing::warn!("cannot read the Start menu: {error}"))
        .ok()
}

fn list() -> windows::core::Result<Vec<Found>> {
    let mut all = Vec::new();
    // SAFETY: COM runs on this thread; each object is counted by its type.
    unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(APPS), None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut next = [None];
            items.Next(&mut next, None)?;
            let [Some(item)] = next else {
                return Ok(all);
            };
            all.extend(found(&item));
        }
    }
}

fn found(item: &IShellItem) -> Option<Found> {
    let name = named(item, SIGDN_NORMALDISPLAY)?;
    let id = named(item, SIGDN_PARENTRELATIVEPARSING)?;
    // SAFETY: as in `list`; the text is freed by `taken`.
    let program = unsafe {
        item.cast::<IShellItem2>()
            .and_then(|item| item.GetString(&PKEY_Link_TargetParsingPath))
            .ok()
            .and_then(|text| taken(text))
    }
    .unwrap_or_default();
    described(id, name, program)
}

/// The app of a Start menu entry: `None` when it opens something else. One
/// from the Store has no `program`.
fn described(id: String, name: String, program: String) -> Option<Found> {
    let path = Path::new(&program);
    let kind = path.extension().and_then(|kind| kind.to_str());
    let runs = program.is_empty()
        || kind.is_some_and(|kind| PROGRAMS.contains(&kind.to_lowercase().as_str()));
    if !runs || id.starts_with("http") || name.to_lowercase().starts_with("uninstall") {
        return None;
    }
    // `winword` for Word.
    let words = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.eq_ignore_ascii_case(&name))
        .map(str::to_owned);
    Some(Found {
        id,
        name,
        words: words.into_iter().collect(),
        program,
        ..Found::default()
    })
}

fn named(item: &IShellItem, form: SIGDN) -> Option<String> {
    // SAFETY: as in `list`; the text is freed by `taken`.
    unsafe { taken(item.GetDisplayName(form).ok()?) }.filter(|text| !text.is_empty())
}

/// The text COM handed over, freed.
///
/// # Safety
///
/// `text` is null, or ends in a zero, came from COM and is used no more.
unsafe fn taken(text: PWSTR) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: the caller's word.
    unsafe {
        let read = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        read
    }
}

/// `app` as the shell names it.
fn address(app: &Found) -> HSTRING {
    HSTRING::from(format!(r"{APPS}\{}", app.id))
}

pub(crate) fn open(app: &Found) {
    let (address, name) = (address(app), app.name.clone());
    // The shell can take a second to start one.
    std::thread::spawn(move || {
        let _com = Com::start();
        // SAFETY: both texts end in a zero and outlive the call. The new app
        // may come to the front: the user asked for it here.
        let done = unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            ShellExecuteW(
                None,
                w!("open"),
                &address,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        // Above 32 it worked, whatever it is.
        if done.0 as isize <= 32 {
            tracing::warn!("cannot open {name}: the shell says {}", done.0 as isize);
        }
    });
}

/// Those whose program or Store id a process has.
pub(crate) fn running(apps: &[Application]) -> HashSet<String> {
    let here = processes();
    apps.iter()
        .map(|app| &app.found)
        .filter(|app| {
            here.contains(&app.id.to_lowercase())
                || (!app.program.is_empty() && here.contains(&app.program.to_lowercase()))
        })
        .map(|app| app.id.clone())
        .collect()
}

/// The programs and Store ids of every process this user may ask, lowercase.
fn processes() -> HashSet<String> {
    let mut all = HashSet::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..PROCESSENTRY32W::default()
    };
    // SAFETY: a list of our own, closed at the end, read into our own entry.
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return all;
        };
        let mut more = Process32FirstW(list, &raw mut entry).is_ok();
        while more {
            all.extend(of_process(entry.th32ProcessID));
            more = Process32NextW(list, &raw mut entry).is_ok();
        }
        let _ = CloseHandle(list);
    }
    all
}

/// The program process `id` runs, and its Store id.
fn of_process(id: u32) -> impl Iterator<Item = String> {
    // SAFETY: the handle is ours and closed; each call gets a buffer and its
    // length, and says how much it wrote.
    let both = unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).map(|process| {
            let both = [program_of(process), store_id_of(process)];
            let _ = CloseHandle(process);
            both
        })
    };
    both.into_iter()
        .flatten()
        .flatten()
        .map(|text| text.to_lowercase())
}

/// # Safety
///
/// `process` is open, to be asked about.
unsafe fn program_of(process: HANDLE) -> Option<String> {
    let mut text = [0u16; 1024];
    let mut length = text.len() as u32;
    // SAFETY: the caller's word, and see `of_process`.
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(text.as_mut_ptr()),
            &raw mut length,
        )
    }
    .ok()?;
    String::from_utf16(text.get(..length as usize)?).ok()
}

/// # Safety
///
/// As [`program_of`].
unsafe fn store_id_of(process: HANDLE) -> Option<String> {
    let mut text = [0u16; 256];
    let mut length = text.len() as u32;
    // SAFETY: as above. The length counts the zero at the end.
    let done = unsafe {
        GetApplicationUserModelId(process, &raw mut length, Some(PWSTR(text.as_mut_ptr())))
    };
    (done == ERROR_SUCCESS)
        .then(|| text.get(..(length as usize).checked_sub(1)?))
        .flatten()
        .and_then(|text| String::from_utf16(text).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(name: &str, program: &str) -> Option<Vec<String>> {
        described("id".to_owned(), name.to_owned(), program.to_owned()).map(|app| app.words)
    }

    #[test]
    fn only_apps_are_taken() {
        assert_eq!(
            kept("Word", r"C:\Office\WINWORD.EXE"),
            Some(vec!["WINWORD".to_owned()])
        );
        assert_eq!(kept("Photos", ""), Some(Vec::new()));
        assert_eq!(kept("Manual", r"C:\Tool\manual.pdf"), None);
        assert_eq!(kept("Uninstall Tool", r"C:\Tool\un.exe"), None);
    }

    #[test]
    fn this_program_runs() {
        let program = std::env::current_exe().unwrap_or_default();
        assert!(processes().contains(&program.to_string_lossy().to_lowercase()));
    }
}
