//! Saving how the window looks and behaves.

use crate::provider::*;

impl Mail {
    pub(super) fn edit_columns(&mut self, message: &Data) -> Result<()> {
        let text = |key| {
            message
                .get(key)
                .and_then(Data::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        anyhow::ensure!(
            text("base") == serde_json::to_string(&self.preferences.columns)?,
            "Column layout changed; use the refreshed controls"
        );
        let prev_spam = self
            .preferences
            .columns
            .0
            .iter()
            .any(|c| c.visible && c.field == crate::columns::Field::SpamsieveScore);
        let mut settings = self.preferences.clone();
        settings.columns = settings.columns.edit(
            &text("operation"),
            &text("field"),
            message.get("width").and_then(Data::as_i64),
        )?;
        settings.save(&self.root)?;
        let next_spam = settings
            .columns
            .0
            .iter()
            .any(|c| c.visible && c.field == crate::columns::Field::SpamsieveScore);
        self.preferences = settings;
        if prev_spam != next_spam {
            self.mark_list_dirty();
        }
        self.status = "Column layout saved".into();
        Ok(())
    }

    pub(super) fn set_folder_spacing(&mut self, message: &Data) -> Result<()> {
        let step = match message.get("step").and_then(Data::as_i64) {
            Some(-2) => -2,
            Some(2) => 2,
            _ => anyhow::bail!("Invalid folder spacing step"),
        };
        let mut settings = self.preferences.clone();
        settings.folder_row_height = settings
            .folder_row_height
            .saturating_add_signed(step)
            .clamp(20, 32);
        settings.save(&self.root)?;
        self.preferences = settings;
        Ok(())
    }

    pub(super) fn set_list_position(&mut self, message: &Data) -> Result<()> {
        let text = |key| {
            message
                .get(key)
                .and_then(Data::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let mut settings = self.preferences.clone();
        let value = text("value");
        let position = if value == "toggle" {
            settings.list_position.toggle(settings.layout)
        } else {
            crate::layout::ListPosition::parse(&value)?
        };
        settings.list_position = position;
        settings.save(&self.root)?;
        self.status = position.status_label(settings.layout);
        self.preferences = settings;
        Ok(())
    }

    pub(super) fn set_layout(&mut self, message: &Data) -> Result<()> {
        let text = |key| {
            message
                .get(key)
                .and_then(Data::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let layout = crate::layout::Layout::parse(&text("value"))?;
        let zen_changed = (self.preferences.layout == crate::layout::Layout::Zen)
            != (layout == crate::layout::Layout::Zen);
        let mut settings = self.preferences.clone();
        settings.layout = layout;
        settings.save(&self.root)?;
        self.preferences = settings;
        self.reader_cache.invalidate_all();
        if zen_changed {
            self.mark_list_dirty();
        }
        self.status = format!("{} layout", layout.label());
        Ok(())
    }

    pub(super) fn save_settings(&mut self, message: &Data) -> Result<()> {
        let text = |key| {
            message
                .get(key)
                .and_then(Data::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let settings = crate::fonts::Preferences {
            security: crate::security_settings::SecuritySettings {
                verified_rendering: message
                    .get("verified_rendering")
                    .and_then(Data::as_bool)
                    .unwrap_or(self.preferences.security.verified_rendering),
                lookup_keys: message
                    .get("lookup_keys")
                    .and_then(Data::as_bool)
                    .unwrap_or(self.preferences.security.lookup_keys),
                collect_certificates: message
                    .get("collect_certificates")
                    .and_then(Data::as_bool)
                    .unwrap_or(self.preferences.security.collect_certificates),
                ..self.preferences.security.clone()
            },
            interface_family: text("interface_family").trim().to_owned(),
            list_family: text("list_family").trim().to_owned(),
            folder_row_height: match message.get("folder_row_height") {
                Some(height) => height
                    .as_i64()
                    .and_then(|n| u16::try_from(n).ok())
                    .context("Invalid folder row height")?,
                None => self.preferences.folder_row_height,
            },
            font_size: text("font_size")
                .parse()
                .context("Enter an interface font size between 10 and 16")?,
            reader: crate::fonts::ReaderFont {
                family: text("reader_family").trim().to_owned(),
                size: text("reader_size")
                    .parse()
                    .context("Enter a reader font size between 8 and 32")?,
            },
            reader_renderer: match text("reader_renderer").as_str() {
                "" => self.preferences.reader_renderer,
                name => serde_json::from_value::<crate::reader_backend::Renderer>(json!(name))
                    .context("Unknown reader renderer")?
                    .available(),
            },
            trusted_remote_images: message
                .get("trusted_remote_images")
                .and_then(Data::as_bool)
                .unwrap_or(self.preferences.trusted_remote_images),
            load_remote_images: message
                .get("load_remote_images")
                .and_then(Data::as_bool)
                .unwrap_or(self.preferences.load_remote_images),
            threaded: message
                .get("threaded")
                .and_then(Data::as_bool)
                .unwrap_or(false),
            sort: self.preferences.sort,
            sort_ascending: self.preferences.sort_ascending,
            related_ascending: self.preferences.related_ascending,
            mark_read: message
                .get("mark_read")
                .and_then(Data::as_bool)
                .unwrap_or(true),
            sync_paused: self.preferences.sync_paused,
            sync_minutes: if text("sync_minutes").is_empty() {
                self.preferences.sync_minutes
            } else {
                text("sync_minutes")
                    .parse()
                    .context("Invalid sync interval")?
            },
            // A client that does not know about icons keeps the saved one.
            app_icon: match text("app_icon").as_str() {
                "" => self.preferences.app_icon,
                name => crate::app_icon::AppIcon::parse(name)?,
            },
            list_position: match text("list_position").as_str() {
                "" => self.preferences.list_position,
                name => crate::layout::ListPosition::parse(name)?,
            },
            layout: match text("layout").as_str() {
                "" => self.preferences.layout,
                name => crate::layout::Layout::parse(name)?,
            },
            columns: self.preferences.columns.clone(),
            badges: self.preferences.badges,
            toolbar: self.preferences.toolbar.clone(),
        };
        settings.validate()?;
        settings.apply_fonts(&self.font_config)?;
        settings.save(&self.root)?;

        if (self.preferences.load_remote_images && !settings.load_remote_images)
            || (self.preferences.trusted_remote_images && !settings.trusted_remote_images)
        {
            self.image_state.clear_remote();
        }
        let zen_changed = (self.preferences.layout == crate::layout::Layout::Zen)
            != (settings.layout == crate::layout::Layout::Zen);
        self.query.threaded = settings.threaded;
        self.query.before = None;
        self.collapsed_branches.clear();
        self.expanded.clear();
        self.preferences = settings;
        self.reader_cache.invalidate_all();
        if zen_changed {
            self.mark_list_dirty();
        }
        self.configure_workers()?;
        self.refresh()?;
        // Re-render without treating a preference change as reading mail.
        if let Some(id) = self.selected.as_ref().map(|detail| detail.summary.id) {
            let mark_read = self.preferences.mark_read;
            self.preferences.mark_read = false;
            let result = self.select(id, false);
            self.preferences.mark_read = mark_read;
            result?;
        }
        if let Some(id) = self.outbox_reader.id {
            self.select_outbox(id)?;
        }
        self.status = "Settings saved".into();
        Ok(())
    }
}
