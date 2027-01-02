//! The Luau side of moonframe. Luau modules describe the whole window: an
//! app folder holds `main.luau`, the shell that lays out the window, and
//! `mods/<name>/main.luau`, extensions the shell places by name or by region.
//! Each module returns `mod { init, update, view }`; `view` returns a tree of
//! plain tables that [`Node`] checks, so the app draws data and never calls
//! Lua while painting.
//!
//! ```lua
//! return mod {
//!   region = "left",
//!   init = function(previous) return previous or { count = 0 } end,
//!   update = function(state, msg)
//!     if msg == "add" then state.count += 1 end
//!   end,
//!   view = function(state, app)
//!     return ui.panel { title = "Counter", grow = true,
//!       ui.text(`Clicked {state.count} times`),
//!       ui.button { "Add", msg = "add" },
//!     }
//!   end,
//! }
//! ```
//!
//! Nothing here touches GPUI, files outside the app folder, or the network.

#[macro_use]
mod tokens;

// keep-sorted start
mod chats;
mod component;
mod data;
mod diagnostic;
mod disk;
pub mod entries;
mod error;
mod file_drag;
mod headroom;
mod host_permissions;
mod keys;
pub mod luau_mount;
mod menus;
mod miniature;
mod module;
mod node;
mod peaks;
pub mod perf;
mod persist;
mod pick_report;
pub mod player_check;
pub mod plugin_tests;
mod read;
mod received;
mod request;
mod roots;
mod schema;
mod scroll_follow;
mod sketch;
mod style;
#[cfg(feature = "moondata")]
pub mod transform;
mod view_access;
mod vm;
mod window;
pub mod words;
mod workspace;
pub mod xml;
// keep-sorted end

pub use {
    component::{Component, Demo, catalogue},
    data::{Data, ListSource, SharedList},
    diagnostic::{ViewDiagnostic, ViewLevel},
    error::Error,
    file_drag::file_drag_paths,
    host_permissions::{Granted, HostPermission, HostPermissions, Needs},
    keys::{Chord, KeyAnswer, Keys, Once, Pressed},
    menus::{About, AppMenu, MenuCommand, MenuEntry, MenuNeed},
    miniature::{Card, Ink, Miniature, Piece},
    module::{
        Meta,
        agent_tools::{AgentTool, AgentToolField, AgentToolKind},
        agents::{AgentCommand, AgentView},
    },
    node::*,
    persist::{Persist, PrefixReader, part_state_key},
    pick_report::{PickReport, Sends},
    read::MAX_DOCUMENT,
    request::{
        APP, AccessibilityRequest, AllowFiles, AllowHttp, AppIcon, Appearance, Awake, Brief,
        Capture, Captured, ChatAsk, ChatAskKind, CornerAt, CornerRequest, DesktopCommand,
        DesktopComponent, DesktopComponentSize, DesktopRequest, DesktopScope, DesktopStateSchema,
        Devtools, DevtoolsPlace, Dock, Edit, EditChange, FrontApp, FrontSelection, Guard, Hotkey,
        ICON_TYPES, Launcher, LauncherAsk, LauncherIcon, LauncherRequest, MAX_BRIEF, MAX_DROPPED,
        MAX_LAUNCHER_NAME, MAX_SELECTION, MAX_SOURCE, MAX_SUGGESTED, MAX_SUGGESTED_LINES, MAX_ZOOM,
        MIN_ZOOM, Notification, NowPlaying, PageAct, PageKey, PageRequest, PaneWindow, Paper, Pdf,
        PdfSource, Pick, PickBlock, PickKind, PickedBlock, PrivacyPane, PrivacyRequest, Record,
        Request, Room, SETTINGS_CONNECTIONS, SOUND_TYPES, ScratchWindow, Selected,
        SelectionRequest, Share, Sound, Splice, StatusEntry, StatusIcon, StatusItem, StatusLook,
        Suggestion, TextOf, TextRequest, ToolAnswer, TryVariant, Update, WindowRequest,
        WindowRestoreRequest, WindowStateRequest, launcher_color, public_address,
    },
    roots::{AppLayer, Grants, Replaces, Roots, mod_name},
    schema::{
        ElementSchema, KeySchema, KeyType, SCHEMA_VERSION, Schema, StyleSchema, TokenSet, schema,
    },
    scroll_follow::{SCROLL_JITTER, ScrollFollow},
    style::{
        Case, Color, Corners, Curve, Font, Gradient, Look, MonoFont, Paint, Part, Resolved, Rules,
        Shade, Shadow, ShadowLayer, ShadowPreset, Sides, States, Style, Stylesheet, Token,
        Transition, TransitionKind,
    },
    view_access::{
        Acting, MAX_VIEW_NODES, NamedSpot, ViewAct, ViewList, ViewNode, ViewTarget, ViewTree,
        actions::{ActionCatalog, ActionError, ActionPermission, ActionScope, ViewAction},
        query::{ActionSnapshot, ActionSubscription},
    },
    vm::printable,
    window::{
        Chrome, Display, Material, ModWindowSize, Platform, Remember, SMALLEST_WINDOW,
        ScreenCorner, Titlebar, WindowPlace, WindowState,
    },
    workspace::{
        AgentOffer, AgentQuestion, AgentTools, CaptureError, CaptureGrant, CapturePicker,
        CatalogueJob, ComponentCapture, ComponentReplay, DEMO, DEVTOOLS, DEVTOOLS_ACTIVITY,
        EditPreview, EditUndo, FEEDBACK, FEEDBACK_WINDOW, InertView, PROVIDER, PageAccess,
        PreparedCatalogue, PreparedShell, ReadAhead, ReplayJob, ReplayResult, ReplayedEdit, SHELL,
        ShellLoader, ShellReload, Slot, TOPIC, TabsJob, ViewCause, ViewContext, ViewDiagnostics,
        ViewSample, ViewWork, WaitingTabs, Witness, Witnessed, WitnessedLook, Workspace, agent_mod,
        causal, personal,
    },
};

/// Jobs and results passed between the host and its interaction replay worker.
pub use workspace::{InteractionPreview, InteractionReplay};

/// What another window's mods start from.
pub use workspace::handover::Handover;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
