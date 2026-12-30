//! Let GIO resolve desktop entries, including visibility, localization,
//! overrides and D-Bus activation. No Exec parsing or process command line.
//! Load it at runtime so headless/minimal builds don't require a new library.
#![allow(
    unsafe_code,
    reason = "GIO desktop application APIs, loaded at runtime"
)]

use {
    super::App,
    std::{
        ffi::{CStr, c_char, c_int, c_void},
        ptr,
        sync::OnceLock,
    },
};

#[repr(C)]
struct List {
    data: *mut c_void,
    next: *mut List,
    prev: *mut List,
}

type Text = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type Launch = unsafe extern "C" fn(*mut c_void, *mut List, *mut c_void, *mut *mut c_void) -> c_int;
type Unref = unsafe extern "C" fn(*mut c_void);

struct Gio {
    all: unsafe extern "C" fn() -> *mut List,
    visible: unsafe extern "C" fn(*mut c_void) -> c_int,
    id: Text,
    name: Text,
    launch: Launch,
    free: unsafe extern "C" fn(*mut List, Unref),
    unref: Unref,
}

fn gio() -> Option<&'static Gio> {
    static API: OnceLock<Option<Gio>> = OnceLock::new();
    API.get_or_init(|| {
        // SAFETY: GIO and its GLib dependencies remain loaded for the
        // process lifetime. Signatures follow gio/gappinfo.h and glib/glist.h.
        unsafe {
            let lib = libc::dlopen(
                c"libgio-2.0.so.0".as_ptr(),
                libc::RTLD_NOW | libc::RTLD_LOCAL,
            );
            if lib.is_null() {
                return None;
            }
            macro_rules! symbol {
                ($name:literal, $ty:ty) => {{
                    let addr = libc::dlsym(lib, $name.as_ptr());
                    if addr.is_null() {
                        return None;
                    }
                    std::mem::transmute::<*mut c_void, $ty>(addr)
                }};
            }
            Some(Gio {
                all: symbol!(c"g_app_info_get_all", unsafe extern "C" fn() -> *mut List),
                visible: symbol!(
                    c"g_app_info_should_show",
                    unsafe extern "C" fn(*mut c_void) -> c_int
                ),
                id: symbol!(c"g_app_info_get_id", Text),
                name: symbol!(c"g_app_info_get_display_name", Text),
                launch: symbol!(c"g_app_info_launch", Launch),
                free: symbol!(c"g_list_free_full", unsafe extern "C" fn(*mut List, Unref)),
                unref: symbol!(c"g_object_unref", Unref),
            })
        }
    })
    .as_ref()
}

pub(super) fn discover() -> Result<Vec<App>, &'static str> {
    let mut apps = Vec::new();
    visit(None, &mut apps)?;
    Ok(apps)
}

pub(super) fn launch(app: &App) -> bool {
    visit(Some(app), &mut Vec::new()).unwrap_or(false)
}

fn visit(selected: Option<&App>, apps: &mut Vec<App>) -> Result<bool, &'static str> {
    let api = gio().ok_or("This desktop needs GIO to list installed apps.")?;
    let mut opened = false;
    // SAFETY: get_all transfers the list and one reference per GAppInfo.
    // All borrowed strings are copied while those references are live.
    unsafe {
        let list = (api.all)();
        let mut item = list;
        while !item.is_null() {
            let info = (*item).data;
            item = (*item).next;
            if (api.visible)(info) == 0 {
                continue;
            }
            let read = |get: Text| {
                let value = get(info);
                if value.is_null() {
                    return None;
                }
                Some(CStr::from_ptr(value).to_str().ok()?.to_owned())
            };
            let (Some(id), Some(name)) = (read(api.id), read(api.name)) else {
                continue;
            };
            let Some(selected) = selected else {
                apps.extend(App::new(id, name));
                continue;
            };
            // Recheck visibility and identity just before asking GIO to open
            // this exact object, with no files, launch context or arguments.
            if selected.id == id && selected.name == name.trim() {
                opened = (api.launch)(info, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) != 0;
                break;
            }
        }
        (api.free)(list, api.unref);
    }
    Ok(opened)
}

#[cfg(test)]
pub(super) fn gio_available_for_tests() -> bool {
    gio().is_some()
}
