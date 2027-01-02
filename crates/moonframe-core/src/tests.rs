use {
    crate::{
        Action, Border, Color, Command, Corners, Data, Direction, Node, Paint, Part, Rules, SHELL,
        Shade, Shadow, ShadowLayer, ShadowPreset, Sides, Token, Workspace,
    },
    std::{
        fs,
        path::{Path, PathBuf},
    },
};

// keep-sorted start
mod accessible_names;
mod agent_chat;
mod agent_talk_plugin;
mod agent_tools;
mod agents;
mod app_icons;
mod app_panes;
mod bar_chart;
mod broken_windows;
mod browser_blocking;
mod browser_folder;
mod browser_popups;
mod browser_profile;
mod cairn;
mod cells;
mod chat_activity;
mod chat_bypass;
mod chat_composer;
mod chat_context;
mod chat_drops;
mod chat_earlier;
mod chat_embeds;
mod chat_machine;
mod chat_messages;
mod chat_nav;
mod chat_next;
mod chat_people;
mod chat_permissions;
mod chat_primitives;
mod chat_voice;
mod check_data;
mod checks;
mod click_held;
mod clip_editor;
mod commonplace_plugin;
mod components;
mod composer;
mod composer_field;
mod conformance;
mod connect_card;
mod diagram_board;
mod diagram_editor;
mod diagram_export;
mod dictation;
mod document;
mod draw_it_plugin;
mod drawn_text;
mod elements;
mod entries;
mod entry_scopes;
mod entry_start;
mod feed_reader;
mod feed_reader_cost;
mod feedback_variants;
mod flow_diagram;
mod fly;
mod focus_keys;
mod font_size;
mod gestures;
mod guarded_components;
mod history;
mod host_permissions;
mod hover_within;
mod icon_view_cost;
mod input_caret;
mod input_marks;
mod input_view_cost;
mod instance_cost;
mod key_once;
mod large_list;
mod lazy_mods;
mod lightbox;
mod linear_plugin;
mod link_held;
mod list_scoped;
mod list_scroll;
mod listing;
mod luau_mount;
mod luau_mount_cost;
mod machine;
mod maps;
mod maps_of_work;
mod markdown_links;
mod markdown_tooltips;
mod markdown_view_cost;
mod matinee;
mod memories;
mod menu_avatar_cost;
mod menu_checks;
mod messaging;
mod miniature;
mod mods;
mod mooncast;
mod motion;
mod orbit;
mod outside;
mod overlays;
mod packages;
mod paint;
mod persist_idle;
mod plugin_chat_list;
mod plugin_crew;
mod plugin_packages;
mod plugin_report_issue;
mod plugin_show;
mod plugin_worktrees;
mod pointer;
mod private_data;
mod qr_code;
mod reach_end;
mod received;
mod revision_timeline;
mod row_memory;
mod scratch;
mod scroll_end;
mod scroll_sync;
mod scroll_to;
mod scrollbar;
mod scrolled_children;
mod semantic;
mod sent_window;
mod shared_board;
mod shell;
mod sign_in;
mod simple;
mod simple_accounts;
mod simple_agenda;
mod simple_agent_desk;
mod simple_agents;
mod simple_app_go;
mod simple_apps;
mod simple_apps_page;
mod simple_asks;
mod simple_audio;
mod simple_calendars;
mod simple_chats_window;
mod simple_copies;
mod simple_dashboard;
mod simple_database;
mod simple_default_plugins;
mod simple_desktop;
mod simple_discovery;
mod simple_disk;
mod simple_documents;
mod simple_downloads;
mod simple_environment;
mod simple_examples;
mod simple_files;
mod simple_folders;
mod simple_general;
mod simple_git;
mod simple_header;
mod simple_helpers;
mod simple_history;
mod simple_inspector;
mod simple_instruments;
mod simple_knowledge;
mod simple_large_chats;
mod simple_launcher;
mod simple_layouts;
mod simple_learn;
mod simple_mail;
#[path = "../tests/support/simple_manifest.rs"]
mod simple_manifest;
mod simple_maps;
mod simple_media;
mod simple_mends;
mod simple_messaging;
mod simple_navigation;
mod simple_palette;
mod simple_panes;
mod simple_past;
mod simple_planner;
mod simple_plugins;
mod simple_popups;
mod simple_recipes;
mod simple_records;
mod simple_remote;
mod simple_reopen;
mod simple_saved;
mod simple_security;
mod simple_setup;
mod simple_shelf;
mod simple_skill;
mod simple_specialists;
mod simple_stack;
mod simple_stage;
mod simple_tabs;
mod simple_templates;
mod simple_terminals;
mod simple_threads;
mod simple_tools;
mod simple_trail;
mod simple_update;
mod simple_video;
mod simple_voice;
mod simple_welcome;
mod simple_window_manager;
mod simple_workflows;
mod simple_workspace;
mod sketch;
mod split_resize;
mod stack_measure;
mod state;
mod style_ranges;
mod style_resolve_cost;
mod styles;
mod switchyard;
mod system_dark;
mod t3_overview;
mod task_manager;
mod text_marks;
mod topics;
mod transition_identity;
mod video;
mod view_access;
mod view_context;
mod view_diagnostics;
mod viewport;
mod views;
mod virtual_list;
mod web_view;
mod window_panes;
mod window_size;
mod windows;
mod words;
mod work_list;
// keep-sorted end

const SHELL_SOURCE: &str = r#"
return mod {
  init = function(previous) return previous or { left = true } end,
  update = function(state, msg)
    if msg == "toggle" then state.left = not state.left end
  end,
  view = function(state, app)
    return ui.column { grow = true,
      ui.hsplit {
        ui.pane { size = 200, fixed = true, visible = state.left, ui.region "left" },
        ui.pane { ui.mount "counter" },
      },
    }
  end,
}
"#;

const COUNTER: &str = r#"
return mod {
  region = "left",
  init = function(previous) return previous or { count = 0 } end,
  update = function(state, msg)
    if msg == "add" then
      state.count += 1
      return state, { { to = "shell", msg = "toggle" } }
    end
  end,
  view = function(state)
    return ui.panel { title = "Counter",
      ui.text(`count {state.count}`),
      ui.button { "Add", msg = "add" },
    }
  end,
}
"#;

fn write(root: &Path, path: &str, source: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, source).unwrap();
}

fn app(mods: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "main.luau", SHELL_SOURCE);
    for (name, source) in mods {
        write(dir.path(), &format!("mods/{name}/main.luau"), source);
    }
    dir
}

/// The first child of mod `name` marked broken, as text.
fn broken(workspace: &Workspace, name: &str) -> String {
    let slot = workspace.slot(name).unwrap();
    assert_eq!(slot.error(), None, "the view as a whole still draws");
    slot.broken()
        .first()
        .map(ToString::to_string)
        .unwrap_or_default()
}

fn panel_text(workspace: &Workspace, name: &str) -> String {
    let Some(Node::Panel(panel)) = workspace.slot(name).unwrap().view() else {
        panic!("{name} drew no panel");
    };
    let Node::Text(text) = &panel.children[0] else {
        panic!("no text");
    };
    text.text.clone()
}

const STYLE: &str = r##"
return style {
  radius = 6,
  font_size = 13,
  mono = { family = "Fira Code", size = 12, weight = 500, line_height = 1.2,
           fallbacks = { "Symbols Nerd Font Mono" }, ligatures = false },
  colors = {
    accent = { light = "#4f46e5", dark = "#818cf8" },
    paper = { light = "#fff", dark = "#1f1f23" },
  },
  rules = {
    panel = { radius = 10, background = "paper", shadow = "small", padding = "large" },
    [".loud"] = { color = "danger", weight = "bold", padding = 3 },
    ["item:selected"] = { background = "accent/20" },
    ["item:hover"] = { background = "list-hover" },
  },
}
"##;

const STYLED: &str = r#"
return mod {
  view = function()
    return ui.panel { class = "loud", style = { radius = 2 },
      ui.item { "a", selected = true, class = { "loud" } },
    }
  end,
}
"#;

const BADGE_COMPONENT: &str = r#"
return component {
  title = "Pill",
  category = "Data",
  description = "A labelled value.",
  example = { label = "CPU", value = 12 },
  build = function(props)
    return ui.row {
      ui.text { props.label },
      ui.badge { tostring(props.value) },
    }
  end,
}
"#;

/// The view of a mod made from `source`, or its problem.
fn view_of(source: &str) -> Result<Node, String> {
    let dir = app(&[("probe", source)]);
    let workspace = Workspace::open(dir.path(), false);
    let slot = workspace.slot("probe").unwrap();
    match slot.error() {
        Some(error) => Err(error.to_string()),
        None => Ok(slot.view().unwrap().clone()),
    }
}

/// Keeps saved state in memory, and counts the saves.
#[derive(Clone, Default)]
struct Memory(std::rc::Rc<std::cell::RefCell<(std::collections::BTreeMap<String, Data>, usize)>>);

impl crate::Persist for Memory {
    fn state(&self, key: &str) -> Option<Data> {
        self.0.borrow().0.get(key).cloned()
    }

    fn states_with_prefix(&self, prefix: &str) -> std::collections::BTreeMap<String, Data> {
        self.0
            .borrow()
            .0
            .iter()
            .filter(|(key, _)| key.starts_with(prefix))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }

    fn save_state(&self, key: &str, value: &Data) {
        let mut inner = self.0.borrow_mut();
        inner.0.insert(key.to_owned(), value.clone());
        inner.1 += 1;
    }

    fn forget_states(&self, prefix: &str) {
        let mut inner = self.0.borrow_mut();
        inner.0.retain(|key, _| !key.starts_with(prefix));
    }

    fn topics(&self) -> std::collections::BTreeMap<String, Data> {
        self.0
            .borrow()
            .0
            .iter()
            .filter_map(|(key, value)| {
                Some((key.strip_prefix("topic:")?.to_owned(), value.clone()))
            })
            .collect()
    }

    fn save_topic(&self, name: &str, value: &Data) {
        self.0
            .borrow_mut()
            .0
            .insert(format!("topic:{name}"), value.clone());
    }
}

/// The text an instance's view draws.
fn instance_text(workspace: &Workspace, key: &str) -> String {
    match workspace.slot(key).and_then(crate::Slot::view) {
        Some(Node::Text(text)) => text.text.clone(),
        other => panic!("{key}: {other:?}"),
    }
}
