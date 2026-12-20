use {
    anyhow::Result,
    std::{
        io::Write,
        path::{Path, PathBuf},
    },
};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct ReaderFont {
    pub family: String,
    pub size: u16,
}

impl Default for ReaderFont {
    fn default() -> Self {
        Self {
            family: "Helvetica".into(),
            size: 12,
        }
    }
}

impl ReaderFont {
    pub fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            !self.family.trim().is_empty()
                && self.family.len() <= 100
                && !self.family.chars().any(char::is_control),
            "Enter a font family (up to 100 characters)"
        );
        anyhow::ensure!(
            (8..=32).contains(&self.size),
            "Reader font size must be between 8 and 32"
        );
        Ok(())
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub security: crate::security_settings::SecuritySettings,
    pub interface_family: String,
    pub list_family: String,
    pub font_size: u16,
    pub folder_row_height: u16,
    pub reader: ReaderFont,
    pub reader_renderer: crate::reader_backend::Renderer,
    pub load_remote_images: bool,
    pub trusted_remote_images: bool,
    pub threaded: bool,
    pub sort: moonmail_core::SortField,
    pub sort_ascending: bool,
    pub related_ascending: bool,
    pub mark_read: bool,
    /// Zero is manual; automatic synchronization only runs while the app is open.
    pub sync_minutes: u16,
    pub sync_paused: bool,
    pub app_icon: crate::app_icon::AppIcon,
    pub list_position: crate::layout::ListPosition,
    pub layout: crate::layout::Layout,
    pub columns: crate::columns::Columns,
    pub badges: crate::unread_badges::Badges,
    /// Customized toolbar buttons; `None` follows the layout's default.
    pub toolbar: Option<Vec<String>>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            security: Default::default(),
            interface_family: ".AppleSystemUIFont".into(),
            list_family: "JetBrains Mono".into(),
            font_size: 12,
            folder_row_height: 20,
            reader: ReaderFont::default(),
            reader_renderer: Default::default(),
            load_remote_images: false,
            trusted_remote_images: false,
            threaded: false,
            sort: moonmail_core::SortField::Date,
            sort_ascending: false,
            related_ascending: false,
            mark_read: true,
            sync_minutes: 15,
            sync_paused: false,
            app_icon: crate::app_icon::AppIcon::default(),
            list_position: Default::default(),
            layout: crate::layout::Layout::default(),
            columns: crate::columns::Columns::default(),
            badges: crate::unread_badges::Badges::default(),
            toolbar: None,
        }
    }
}

impl Preferences {
    pub fn load(root: &Path) -> Result<Self> {
        match std::fs::read(root.join("preferences.json")) {
            Ok(bytes) => {
                let mut settings: Self = serde_json::from_slice(&bytes)?;
                settings.validate()?;
                // Settings saved elsewhere, or before Linux had a reader.
                settings.reader_renderer = settings.reader_renderer.available();
                Ok(settings)
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }
    pub fn validate(&self) -> Result<()> {
        self.security.validate()?;
        self.columns.validate()?;
        if let Some(toolbar) = &self.toolbar {
            crate::toolbar::validate(toolbar)?;
        }
        anyhow::ensure!(
            (20..=32).contains(&self.folder_row_height),
            "Folder row height must be between 20 and 32 points"
        );
        anyhow::ensure!(
            matches!(self.sync_minutes, 0 | 1 | 5 | 15 | 30),
            "Choose manual sync or 1, 5, 15, or 30 minutes"
        );
        for family in [&self.interface_family, &self.list_family] {
            anyhow::ensure!(
                !family.trim().is_empty()
                    && family.len() <= 100
                    && !family.chars().any(char::is_control),
                "Enter a font family (up to 100 characters)"
            );
        }
        anyhow::ensure!(
            (10..=16).contains(&self.font_size),
            "Interface font size must be between 10 and 16"
        );
        self.reader.validate()
    }
    pub fn save(&self, root: &Path) -> Result<()> {
        self.validate()?;
        atomic_write(
            &root.join("preferences.json"),
            &serde_json::to_vec_pretty(self)?,
        )
    }
    pub fn apply_fonts(&self, target: &Path) -> Result<()> {
        self.validate()?;
        let original = match std::fs::read_to_string(target) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                "return style {}\n".into()
            },
            Err(error) => return Err(error.into()),
        };
        let original = if original.starts_with(BEGIN) {
            original
                .split_once(END)
                .map(|(_, rest)| rest)
                .ok_or_else(|| anyhow::anyhow!("Incomplete Moonmail font settings block"))?
        } else {
            &original
        };
        // A lexical wrapper changes only fonts. Preserve the user's entire
        // existing stylesheet verbatim below the managed block.
        let interface = serde_json::to_string(family(&self.interface_family))?;
        let list = serde_json::to_string(family(&self.list_family))?;
        let size = self.font_size;
        let text = format!(
            "{BEGIN}local moonmail_style = style\nlocal function style(sheet)\n    sheet.font_family = {interface}\n    sheet.font_size = {size}\n    sheet.mono = sheet.mono or {{}}\n    sheet.mono.family = {list}\n    sheet.mono.size = {size}\n    return moonmail_style(sheet)\nend\n{END}{original}"
        );
        atomic_write(target, text.as_bytes())
    }
}

const BEGIN: &str = "-- BEGIN Moonmail managed fonts\n";
const END: &str = "-- END Moonmail managed fonts\n";

fn atomic_write(target: &Path, bytes: &[u8]) -> Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Missing settings directory"))?;
    std::fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(target)?;
    Ok(())
}

pub fn path(demo: bool) -> PathBuf {
    moonmail_store::config_dir()
        .join(if demo { "moonmail-demo" } else { "moonmail" })
        .join("style.luau")
}

/// The saved name of the system's own interface font, on every platform.
const SYSTEM: &str = ".AppleSystemUIFont";

/// The name GPUI knows `name` by: only macOS has a font called [`SYSTEM`].
pub fn family(name: &str) -> &str {
    if name == SYSTEM && !cfg!(target_os = "macos") {
        ".SystemUIFont"
    } else {
        name
    }
}

/// The families fontconfig lists, each by its first name; none without it.
#[cfg(all(not(target_os = "macos"), not(windows)))]
fn fontconfig() -> Vec<String> {
    std::process::Command::new("fc-list")
        .args(["--format", "%{family[0]}\\n"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter(|name| !name.is_empty() && !name.starts_with('.') && name.len() <= 100)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(windows)]
fn windows_fonts() -> Vec<String> {
    const FALLBACKS: &[&str] = &[
        "Arial",
        "Cascadia Mono",
        "Consolas",
        "JetBrains Mono",
        "Segoe UI",
    ];
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let families: Vec<String> = db
        .faces()
        .flat_map(|face| face.families.iter().map(|(name, _)| name.trim().to_owned()))
        .filter(|name| !name.is_empty() && !name.starts_with('.') && name.len() <= 100)
        .collect();
    if families.is_empty() {
        FALLBACKS.iter().map(|&name| name.to_owned()).collect()
    } else {
        families
    }
}

/// Query the system's fonts on the provider worker, once per settings session.
pub fn installed() -> Vec<String> {
    #[cfg(target_os = "macos")]
    let mut families: Vec<String> = core_text::font_collection::get_family_names()
        .iter()
        .map(|name| name.to_string())
        .filter(|name| !name.starts_with('.') && name.len() <= 100)
        .collect();
    #[cfg(windows)]
    let mut families = windows_fonts();
    #[cfg(all(not(target_os = "macos"), not(windows)))]
    let mut families = fontconfig();
    families.sort_by_key(|name| name.to_lowercase());
    families.dedup();
    families.insert(0, SYSTEM.into());
    families
}

const PREVIEW: &str = "<p>The quick brown fox jumps over the lazy dog.</p><p>ABCDEFGHIJKLMNOPQRSTUVWXYZ<br>abcdefghijklmnopqrstuvwxyz<br>0123456789 &amp; @ # % + − =</p><hr><p>Clara Chen<br>A quieter place to work</p><p>Hi Alex,<br><br>Here are my notes for Thursday. A little more space, a little less noise.<br><br>See you soon,<br>Clara</p>";

pub fn preview(font: &ReaderFont) -> Result<String> {
    font.validate()?;
    Ok(crate::page::html_with_font(PREVIEW, font))
}

/// The same preview for the native reader.
pub fn native_preview(font: &ReaderFont) -> Result<crate::native_reader::NativeDocument> {
    font.validate()?;
    Ok(crate::native_reader::NativeDocument::parse(PREVIEW, font))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn font_changes_preserve_custom_styles_and_roundtrip() -> Result<()> {
        let root = tempfile::tempdir()?;
        let target = root.path().join("style.luau");
        let custom = "-- My colors\nreturn style { colors = { accent = '#123456' } }\n";
        std::fs::write(&target, custom)?;
        let mut settings = Preferences::default();
        settings.apply_fonts(&target)?;
        settings.list_family = "Menlo".into();
        settings.apply_fonts(&target)?;
        let text = std::fs::read_to_string(&target)?;
        assert!(text.ends_with(custom));
        assert_eq!(text.matches(BEGIN).count(), 1);
        assert!(text.contains("\"Menlo\""));
        let workspace = moonframe::moonframe_core::Workspace::open(
            moonframe::moonframe_core::Roots::new([root.path().to_owned()]),
            false,
        );
        assert!(
            workspace.style_error().is_none(),
            "{:?}",
            workspace.style_error()
        );
        settings.save(root.path())?;
        assert_eq!(Preferences::load(root.path())?.list_family, "Menlo");
        settings.font_size = 100;
        assert!(settings.apply_fonts(&target).is_err());
        assert_eq!(std::fs::read_to_string(&target)?, text);
        Ok(())
    }
}
