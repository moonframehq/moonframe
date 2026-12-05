//! Tests for chat & call icons, presence states on `avatar` and `status-dot`,
//! enhanced `emoji-picker`, and `ui.list` scroll controls.

use {
    super::*,
    crate::{AppLayer, IconName, Roots, schema},
};

fn builtin_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app")
}

fn with_builtin_components(source: &str) -> Workspace {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "main.luau", source);
    let roots = Roots::bundled(builtin_root(), vec![], AppLayer {
        path: dir.path().to_path_buf(),
        keep: vec![],
    });
    let workspace = Workspace::open(roots, false);
    assert!(
        workspace.problems().is_empty(),
        "problems: {:?}",
        workspace.problems()
    );
    workspace
}

fn collect_texts(node: &Node, out: &mut Vec<String>) {
    match node {
        Node::Text(text) => out.push(text.text.clone()),
        Node::Stack(stack) => {
            for child in &stack.children {
                collect_texts(child, out);
            }
        },
        Node::Panel(panel) => {
            for child in &panel.children {
                collect_texts(child, out);
            }
        },
        Node::Popover(popover) => {
            for child in &popover.anchor {
                collect_texts(child, out);
            }
            collect_texts(&popover.content, out);
        },
        Node::List(list) => {
            for row in &list.rows {
                collect_texts(row, out);
            }
        },
        _ => {},
    }
}

fn collect_classes(node: &Node, out: &mut Vec<String>) {
    match node {
        Node::Stack(stack) => {
            out.extend(stack.look.class.iter().cloned());
            for child in &stack.children {
                collect_classes(child, out);
            }
        },
        Node::Text(text) => out.extend(text.look.class.iter().cloned()),
        Node::Image(image) => out.extend(image.look.class.iter().cloned()),
        _ => {},
    }
}

fn collect_images(node: &Node, out: &mut Vec<String>) {
    match node {
        Node::Image(image) => out.push(image.src.clone()),
        Node::Stack(stack) => {
            for child in &stack.children {
                collect_images(child, out);
            }
        },
        Node::Popover(popover) => {
            for child in &popover.anchor {
                collect_images(child, out);
            }
            collect_images(&popover.content, out);
        },
        _ => {},
    }
}

fn collect_scroll_to(node: &Node, out: &mut Vec<usize>) {
    if let Node::Stack(stack) = node {
        if let Some(crate::ScrollTo::Child(index)) = &stack.scroll_to {
            out.push(*index);
        }
        for child in &stack.children {
            collect_scroll_to(child, out);
        }
    }
}

#[test]
fn chat_and_call_icons_are_registered_and_in_schema() {
    let expected = [
        "forward",
        "hand",
        "headphone-off",
        "mic-off",
        "phone",
        "phone-off",
        "screen-share",
        "smile",
        "video",
        "video-off",
        "volume-2",
        "volume-x",
    ];
    let doc = schema();
    for name in expected {
        assert_eq!(
            IconName::new(name).as_ref().map(IconName::name),
            Some(name),
            "IconName::new({name:?}) failed"
        );
        assert!(
            doc.icons.contains(&name),
            "{name} missing from schema.icons"
        );
    }
    let source = format!(
        "return mod {{ view = function() return ui.row {{ {} }} end }}",
        expected
            .iter()
            .map(|name| format!("ui.icon {{ name = \"{name}\" }}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    assert!(view_of(&source).is_ok());
}

#[test]
fn list_schema_exposes_follow_at_end_and_scroll_end() {
    let doc = schema();
    let list = doc
        .elements
        .iter()
        .find(|el| el.name == "list")
        .expect("list element in schema");
    for key in ["follow", "at_end", "scroll_end"] {
        assert!(
            list.keys.iter().any(|k| k.name == key),
            "list schema missing `{key}`"
        );
    }
}

#[test]
fn avatar_and_status_dot_render_chat_presence_and_agent_states() {
    let source = r#"
local avatar = use "avatar"
local status_dot = use "status-dot"

return mod {
  view = function()
    return ui.column {
      avatar { name = "Alex Kim", status = "online" },
      avatar { name = "Maya Lin", status = "away" },
      avatar { name = "Sam Rivera", status = "dnd" },
      avatar { name = "Jordan Park", status = "offline" },
      avatar { name = "Bot", status = "working" },
      status_dot { status = "online", chip = true },
      status_dot { status = "away", chip = true },
      status_dot { status = "dnd", chip = true },
      status_dot { status = "offline", chip = true },
      status_dot { status = "blocked", chip = true },
    }
  end,
}
"#;
    let workspace = with_builtin_components(source);
    let tree = workspace.slot(SHELL).unwrap().view().unwrap();
    let mut classes = Vec::new();
    let mut texts = Vec::new();
    collect_classes(tree, &mut classes);
    collect_texts(tree, &mut texts);

    for class in [
        "avatar-status-online",
        "avatar-status-away",
        "avatar-status-dnd",
        "avatar-status-dnd-bar",
        "avatar-status-offline",
        "avatar-status-working",
        "status-dot-online",
        "status-dot-away",
        "status-dot-dnd",
        "status-dot-dnd-bar",
        "status-dot-offline",
        "status-dot-chip-online",
        "status-dot-chip-away",
        "status-dot-chip-dnd",
        "status-dot-chip-offline",
    ] {
        assert!(
            classes.iter().any(|c| c == class),
            "missing class `{class}` in {classes:?}"
        );
    }
    for label in ["Online", "Away", "Do not disturb", "Offline", "Needs you"] {
        assert!(
            texts.iter().any(|t| t == label),
            "missing label `{label}` in {texts:?}"
        );
    }
}

#[test]
fn emoji_picker_supports_categories_custom_images_skin_tones_and_preview() {
    let source = r#"
local emoji_picker = use "emoji-picker"

return mod {
  view = function()
    return ui.row {
      -- Legacy minimal call remains fully backwards compatible.
      emoji_picker { recent = { "👍", "🎉" }, search = "search" },
      -- Full chat call with categories, custom image emoji, skin tones, hover preview.
      emoji_picker {
        recent = { "👍" },
        category = "gestures",
        set_category = "cat",
        custom = {
          { code = ":party_parrot:", src = "demos/scan.jpg", label = "Party Parrot" },
        },
        skin_tone = "medium",
        set_skin_tone = "tone",
        hovered = "party_parrot",
        hover = { hover = true },
      },
    }
  end,
}
"#;
    let workspace = with_builtin_components(source);
    let tree = workspace.slot(SHELL).unwrap().view().unwrap();
    let mut texts = Vec::new();
    let mut images = Vec::new();
    let mut scrolls = Vec::new();
    collect_texts(tree, &mut texts);
    collect_images(tree, &mut images);
    collect_scroll_to(tree, &mut scrolls);

    // Fitzpatrick medium skin tone (U+1F3FD) applied to thumbs up.
    assert!(
        texts.iter().any(|t| t == "👍🏽"),
        "expected medium skin-tone thumbs up in {texts:?}"
    );
    // Custom emoji rendered via ui.image and previewed as :party_parrot:.
    assert!(
        images.iter().any(|src| src == "demos/scan.jpg"),
        "expected custom emoji ui.image in {images:?}"
    );
    assert!(
        texts.iter().any(|t| t == ":party_parrot:"),
        "expected :party_parrot: shortcode preview in {texts:?}"
    );
    // Category jump sets scroll_to for "gestures" (section 3 after Frequent + Smileys).
    assert_eq!(scrolls, vec![3]);
    // Legacy call without `set_category` omits the category tab strip;
    // the call with `set_category` renders it once.
    let mut classes = Vec::new();
    collect_classes(tree, &mut classes);
    assert_eq!(
        classes
            .iter()
            .filter(|c| c.as_str() == "emoji-picker-tabs")
            .count(),
        1
    );
}

#[test]
fn a_recipient_suggestion_with_a_picture_shows_the_persons_face() {
    let source = r#"
local recipient_field = use "recipient-field"

return mod {
  view = function()
    return recipient_field {
      label = "To",
      value = "da",
      suggestions = {
        { name = "Dana Holt", email = "dana@acme.example", src = "faces/dana.jpg" },
        { name = "Daniel Reyes", email = "daniel@acme.example" },
      },
    }
  end,
}
"#;
    let workspace = with_builtin_components(source);
    let tree = workspace.slot(SHELL).unwrap().view().unwrap();
    let mut images = Vec::new();
    collect_images(tree, &mut images);
    // Dana's face, read from the mod's folder; Daniel keeps the person icon.
    assert_eq!(images.len(), 1, "{images:?}");
    assert!(images[0].ends_with("faces/dana.jpg"), "{images:?}");
    let mut texts = Vec::new();
    collect_texts(tree, &mut texts);
    assert!(texts.iter().any(|text| text == "Dana Holt"), "{texts:?}");
    assert!(texts.iter().any(|text| text == "Daniel Reyes"), "{texts:?}");
}
