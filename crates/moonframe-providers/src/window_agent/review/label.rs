//! A narrow host capability for emphasizing one picked action label.
//! No client-supplied source, path, property name or Luau value.

use {
    super::ReviewError,
    crate::window_agent::proposal::patch::{PatchGrant, PatchOp, PatchTarget},
    moonframe_core::{CaptureError, Node, SemanticAction, Weight, Workspace},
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

    /// Compare the entire checked tree after changing only the intended
    /// property in the old tree. A shared label factory affecting siblings,
    /// an ambiguous target or a different action/message fails closed.
    pub fn verify(
        mut old: Node,
        new: &Node,
        target: &SemanticAction,
        undo: bool,
    ) -> Result<(), CaptureError> {
        fn change(
            node: &mut Node,
            target: &SemanticAction,
            from: Weight,
            to: Weight,
        ) -> Result<usize, CaptureError> {
            let matched = node.semantic_action() == Some(target);
            let Node::Stack(stack) = node else {
                return Ok(0);
            };
            if matched {
                let [Node::Text(text)] = stack.children.as_mut_slice() else {
                    return Err(CaptureError::Unsupported);
                };
                if text.weight != Some(from) {
                    return Err(CaptureError::Stale);
                }
                text.weight = Some(to);
                return Ok(1);
            }
            let mut count = 0;
            for child in &mut stack.children {
                count += change(child, target, from, to)?;
            }
            Ok(count)
        }

        let (from, to) = if undo {
            (Weight::Semibold, Weight::Normal)
        } else {
            (Weight::Normal, Weight::Semibold)
        };
        if change(&mut old, target, from, to)? != 1 || old != *new {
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
}
