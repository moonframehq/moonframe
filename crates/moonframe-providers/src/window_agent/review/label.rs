//! Host capability for editing the typography and spacing of a picked control.
//! No client-supplied source, path, property name or Luau value.

use {
    super::ReviewError,
    crate::window_agent::proposal::patch::{PatchGrant, PatchOp, PatchTarget},
    moonframe_core::{CaptureError, Node, SemanticAction, Space, Weight, Workspace},
    std::path::{Path, PathBuf},
};

const ANCHOR: &str = r#"ui.text { weight = "normal","#;
const REPLACEMENT: &str = r#"ui.text { weight = "semibold","#;

/// A module selected from workspace metadata by the trusted host.
/// Construct on the window thread. Read and prepare source on a worker.
#[derive(Clone, PartialEq, Eq)]
pub struct LabelSource {
    root: PathBuf,
    module: String,
}

impl LabelSource {
    /// Only an ordinary, single-consumer application module is eligible.
    pub fn from_workspace(ws: &Workspace, owner: &str) -> Result<Self, ReviewError> {
        if owner == moonframe_core::SHELL
            || owner.contains([':', '#', '/', '\\'])
            || !moonframe_core::entries::module_name(owner)
        {
            return Err(ReviewError::Denied);
        }
        ws.check_module_owners(owner, owner)?;
        let source = ws
            .slot(owner)
            .and_then(|slot| slot.source())
            .ok_or(ReviewError::Missing)?;
        let root = ws
            .roots()
            .app_layers()
            .find(|root| root.join("mods").join(owner).join("main.luau") == source)
            .filter(|_| ws.roots().in_app_layer(source))
            .ok_or(ReviewError::Denied)?;
        Ok(Self {
            root: root.to_path_buf(),
            module: owner.to_owned(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn path(&self) -> PathBuf {
        self.root.join("mods").join(&self.module).join("main.luau")
    }

    /// Off-thread only. Pin every directory and bound the read itself.
    /// Match the disposable-project policy of reviewed publication.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn read(&self) -> Result<String, ReviewError> {
        use {
            moonframe_core::MAX_SOURCE,
            rustix::fs::{self, FileType, Mode, OFlags},
            std::{fs::File, io::Read, path::Component},
        };

        let temp = std::env::temp_dir()
            .canonicalize()
            .map_err(|_| ReviewError::Denied)?;
        if temp.parent().is_none()
            || self.root == temp
            || !self.root.starts_with(&temp)
            || crate::installed().is_some_and(|install| install.holds(&self.root))
        {
            return Err(ReviewError::Denied);
        }
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        let mut dir = fs::open("/", flags | OFlags::DIRECTORY, Mode::empty())
            .map_err(|_| ReviewError::Denied)?;
        let folder = self.root.join("mods").join(&self.module);
        for component in folder.components().skip(1) {
            let Component::Normal(name) = component else {
                return Err(ReviewError::Denied);
            };
            if name.eq_ignore_ascii_case(".git") {
                return Err(ReviewError::Denied);
            }
            dir = fs::openat(&dir, name, flags | OFlags::DIRECTORY, Mode::empty())
                .map_err(|_| ReviewError::Denied)?;
        }
        let fd = fs::openat(&dir, "main.luau", flags | OFlags::NONBLOCK, Mode::empty())
            .map_err(|_| ReviewError::Conflict)?;
        let stat = fs::fstat(&fd).map_err(|_| ReviewError::Denied)?;
        if stat.st_nlink != 1 || !FileType::from_raw_mode(stat.st_mode).is_file() {
            return Err(ReviewError::Denied);
        }
        let mut source = String::new();
        File::from(fd)
            .take(MAX_SOURCE as u64 + 1)
            .read_to_string(&mut source)
            .map_err(|_| ReviewError::Conflict)?;
        if source.len() > MAX_SOURCE {
            return Err(ReviewError::Limit);
        }
        Ok(source)
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub fn read(&self) -> Result<String, ReviewError> {
        Err(ReviewError::Unsupported)
    }

    /// The host grants exactly one literal substitution. The general property
    /// editor must independently produce exactly those bytes.
    pub fn grant(&self) -> Result<PatchGrant, ReviewError> {
        let before = self.read()?;
        let expected = before.replacen(ANCHOR, REPLACEMENT, 1);
        let patch = PatchGrant::new(
            PatchTarget::module(&self.module),
            before,
            PatchOp::Property {
                anchor: ANCHOR.into(),
                property: "weight".into(),
                value: r#""semibold""#.into(),
            },
            "label_weight",
            "Change the picked label from normal to semibold",
        )?;
        if patch.after() != expected {
            return Err(ReviewError::Denied);
        }
        Ok(patch)
    }

    /// The supported control is a static stack with one direct text child.
    /// The action catalog separately establishes uniqueness and read access.
    pub fn weight(node: &Node, target: &SemanticAction) -> Option<Weight> {
        let Node::Stack(stack) = node else {
            return None;
        };
        if node.semantic_action() == Some(target) {
            let [Node::Text(text)] = stack.children.as_slice() else {
                return None;
            };
            return text.weight;
        }
        stack
            .children
            .iter()
            .find_map(|child| Self::weight(child, target))
    }

    pub fn verify(
        old: Node,
        new: &Node,
        target: &SemanticAction,
        undo: bool,
    ) -> Result<(), CaptureError> {
        InspectorEdit::LabelWeight.verify(old, new, target, undo)
    }

    /// Worker only. Rebuild a selective inverse against the exact last verified
    /// publication, retaining any other reviewed property. The caller must
    /// additionally hold a receipt for this property and target.
    pub fn property_grant(
        &self,
        edit: InspectorEdit,
        undo: bool,
        published: Option<&PatchGrant>,
    ) -> Result<PatchGrant, ReviewError> {
        let before = self.read()?;
        if published.is_some_and(|patch| {
            patch.after() != before || patch.target() != &PatchTarget::module(&self.module)
        }) || (undo && published.is_none())
        {
            return Err(ReviewError::Conflict);
        }
        let (base, desired) = match edit {
            InspectorEdit::LabelWeight => (ANCHOR, REPLACEMENT),
            InspectorEdit::Padding => (r#"padding = "small","#, r#"padding = "large","#),
        };
        // Require a unique anchor in both directions so every apply is reversible.
        let (from, to) = if undo {
            (desired, base)
        } else {
            (base, desired)
        };
        if before.matches(from).count() != 1 || before.contains(to) {
            return Err(ReviewError::Unsupported);
        }
        // Padding must be the first literal on a row or column. Do not
        // match a suffix such as helper_padding or a detached variable.
        if edit == InspectorEdit::Padding
            && !before.split_once(from).is_some_and(|(prefix, _)| {
                let prefix = prefix.trim_end();
                prefix.ends_with("ui.row {") || prefix.ends_with("ui.column {")
            })
        {
            return Err(ReviewError::Unsupported);
        }
        let baseline = if undo {
            before.replacen(from, to, 1)
        } else {
            before
        };
        let patch = PatchGrant::new(
            PatchTarget::module(&self.module),
            baseline,
            PatchOp::Anchor {
                anchor: base.into(),
                replacement: desired.into(),
            },
            edit.site(),
            edit.detail(false),
        )?;
        Ok(if undo {
            patch.inverse()?
        } else {
            patch
        })
    }
}

/// Closed property set. Identity comes from the host's app, capture owner
/// and picked SemanticAction. This value alone grants no authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorEdit {
    // keep-sorted start
    LabelWeight,
    Padding,
    // keep-sorted end
}

impl InspectorEdit {
    pub const ALL: &[Self] = &[Self::LabelWeight, Self::Padding];

    pub fn site(self) -> &'static str {
        match self {
            Self::LabelWeight => "label_weight",
            Self::Padding => "padding",
        }
    }

    pub fn detail(self, undo: bool) -> &'static str {
        match (self, undo) {
            (Self::LabelWeight, false) => "Normal → Semibold",
            (Self::LabelWeight, true) => "Semibold → Normal",
            (Self::Padding, false) => "Small → Large",
            (Self::Padding, true) => "Large → Small",
        }
    }

    pub fn weight(edited: bool) -> Weight {
        if edited {
            Weight::Semibold
        } else {
            Weight::Normal
        }
    }

    pub fn padding(edited: bool) -> Space {
        if edited {
            Space::Large
        } else {
            Space::Small
        }
    }

    pub fn matches(self, node: &Node, target: &SemanticAction, edited: bool) -> bool {
        let Node::Stack(stack) = node else {
            return false;
        };
        if node.semantic_action() != Some(target) {
            return stack
                .children
                .iter()
                .any(|c| self.matches(c, target, edited));
        }
        let [Node::Text(text)] = stack.children.as_slice() else {
            return false;
        };
        match self {
            Self::LabelWeight => text.weight == Some(Self::weight(edited)),
            Self::Padding => stack.frame.padding == Some(Self::padding(edited)),
        }
    }

    /// Compare the entire replay tree, including siblings and actions.
    pub fn verify(
        self,
        mut old: Node,
        new: &Node,
        target: &SemanticAction,
        undo: bool,
    ) -> Result<(), CaptureError> {
        fn change(
            node: &mut Node,
            target: &SemanticAction,
            edit: InspectorEdit,
            undo: bool,
        ) -> Result<usize, CaptureError> {
            let matched = node.semantic_action() == Some(target);
            if matched && !edit.matches(node, target, undo) {
                return Err(CaptureError::Stale);
            }
            let Node::Stack(stack) = node else {
                return Ok(0);
            };
            if matched {
                let [Node::Text(text)] = stack.children.as_mut_slice() else {
                    return Err(CaptureError::Unsupported);
                };
                match edit {
                    InspectorEdit::LabelWeight => text.weight = Some(InspectorEdit::weight(!undo)),
                    InspectorEdit::Padding => {
                        stack.frame.padding = Some(InspectorEdit::padding(!undo))
                    },
                }
                return Ok(1);
            }
            let mut count = 0;
            for child in &mut stack.children {
                count += change(child, target, edit, undo)?;
            }
            Ok(count)
        }
        if change(&mut old, target, self, undo)? != 1 || old != *new {
            return Err(CaptureError::Unsupported);
        }
        Ok(())
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, std::fs};

    #[test]
    fn fixed_property_grant_rejects_ambiguity_and_links() {
        let dir = tempfile::tempdir().unwrap();
        let source = LabelSource {
            root: dir.path().canonicalize().unwrap(),
            module: "card".into(),
        };
        let file = source.path();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let line = r#"ui.text { weight = "normal", "Title" }"#;
        fs::write(&file, line).unwrap();
        let grant = source.grant().unwrap();
        assert_eq!(grant.after(), line.replace("normal", "semibold"));
        fs::write(&file, format!("{line}\n{line}")).unwrap();
        assert!(source.grant().is_err());
        fs::write(&file, r#"ui.text { weight = state.weight, "Title" }"#).unwrap();
        assert!(source.grant().is_err());
        let other = dir.path().join("other");
        fs::write(&other, line).unwrap();
        fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(other, &file).unwrap();
        assert!(source.grant().is_err());
    }

    #[test]
    fn padding_requires_a_unique_reversible_literal_and_exact_publication() {
        let dir = tempfile::tempdir().unwrap();
        let source = LabelSource {
            root: dir.path().canonicalize().unwrap(),
            module: "card".into(),
        };
        let file = source.path();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let row = r#"ui.row { padding = "small", ui.text "Hello" }"#;
        let edit = InspectorEdit::Padding;
        for bad in [
            format!("{row} {row}"),
            row.replace("padding", "extra_padding"),
            row.replace(r#""small""#, "state.size"),
            format!("{row} {}", row.replace("small", "large")),
        ] {
            fs::write(&file, bad).unwrap();
            assert!(source.property_grant(edit, false, None).is_err());
        }
        fs::write(&file, row).unwrap();
        let apply = source.property_grant(edit, false, None).unwrap();
        assert_eq!(apply.after(), row.replace("small", "large"));
        fs::write(&file, apply.after()).unwrap();
        assert!(source.property_grant(edit, true, None).is_err());
        let undo = source.property_grant(edit, true, Some(&apply)).unwrap();
        assert!(undo.is_undo());
        assert_eq!(undo.after(), row);
        fs::write(&file, format!("{} -- external", apply.after())).unwrap();
        assert_eq!(
            source.property_grant(edit, true, Some(&apply)),
            Err(ReviewError::Conflict)
        );
    }
}
