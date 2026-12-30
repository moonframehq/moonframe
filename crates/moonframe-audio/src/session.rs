//! Delivery to the requesting window and the lifetime of a visible recorder.
use {
    super::*,
    crate::files::{self, OPEN_FAILED, SAVE_FAILED},
};

impl Native for AudioProvider {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.recorders = Mods::from_settings(host.settings(), "recorders");
        self.allowed_folders = read_allowed_folders(host.settings());
        self.picker_only = host.settings().get("picker_only") == Some(&Data::Bool(true));
        self.stop_on_hide = host.settings().get("stop_on_hide") == Some(&Data::Bool(true));
        if !self.stop_on_hide {
            self.refresh_devices(host);
        }
        self.publish(host);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        // Device enumeration wakes us on completion.
        !matches!(self.phase, Phase::Idle)
    }

    fn tick(&mut self, host: &Handle) {
        let devices_changed = self.sync_devices();
        if devices_changed {
            self.dirty_publish = true;
        }
        if self.stop_on_hide && self.last_visible.elapsed() >= Duration::from_secs(3) {
            // A closed window or a failed reload can lose the normal leave message.
            self.stop_active(true);
        } else if self.needs_tick() {
            self.poll_active();
        }
        if self.dirty_publish {
            self.publish(host);
        }
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let payload = to_json(&message);
        let action = payload
            .as_str()
            .or_else(|| payload.get("action").and_then(Value::as_str));
        let Some(action) = action else {
            return;
        };
        let reply_id = payload
            .get("id")
            .cloned()
            .unwrap_or_else(|| Value::String(action.to_owned()));

        if !self.recorders.allows(from) {
            let err = format!("`{}` isn't in the audio provider's recorders", owner(from));
            reply(host, from, reply_id, action, Err(err));
            return;
        }

        if self.stop_on_hide {
            let mine = self.session_origin == host.origin()
                && self.session_owner.as_deref() == Some(owner(from));
            // The mounted presence component may only release its own window.
            // No reply or final waveform to an instance that has already gone.
            if action == "stop" && from != owner(from) {
                if mine {
                    self.stop_active(true);
                    self.session_owner = None;
                    self.publish(host);
                }
                return;
            }
            if from != owner(from) || (!mine && (action != "subscribe" || self.needs_tick())) {
                reply(
                    host,
                    from,
                    reply_id,
                    action,
                    Err("Reopen Audio Studio after stopping the other session".into()),
                );
                return;
            }
            if action == "visible" {
                self.last_visible = Instant::now();
                return;
            }
            if action == "subscribe" {
                self.stop_active(true);
            }
        }
        self.session_origin = host.origin();
        self.session_owner = Some(from.to_owned());
        let was_idle = !self.needs_tick();
        let result = self.handle_action(host, action, &payload);
        if was_idle && self.needs_tick() {
            self.last_visible = Instant::now();
        }
        if let Err(err) = &result {
            self.error = Some(err.clone());
            self.dirty_publish = true;
        }
        if self.dirty_publish {
            self.publish(host);
        }
        reply(host, from, reply_id, action, result);
    }
}

fn reply(host: &Handle, to: &str, id: Value, action: &str, result: Result<(), String>) {
    let body = match result {
        Ok(()) => json!({ "reply": id, "action": action, "ok": true }),
        Err(error) => json!({ "reply": id, "action": action, "ok": false, "error": error }),
    };
    if let Ok(data) = from_json(&body) {
        host.send(to, data);
    }
}

impl AudioProvider {
    pub(super) fn open_document(&mut self, payload: &Value) -> Result<(), String> {
        self.stop_active(false);
        let raw = payload
            .get("path")
            .and_then(Value::as_str)
            .ok_or(OPEN_FAILED)?;
        let (path, bytes) = if self.picker_only {
            files::open_picked(raw, self.session_owner.as_deref().ok_or(OPEN_FAILED)?)?
        } else {
            files::open_wav(raw, &self.allowed_folders, files::MAX_WAV_OPEN_BYTES)?
        };
        let decoded = wav::decode(&bytes).map_err(|_| OPEN_FAILED.to_owned())?;
        self.buffer =
            AudioBuffer::from_channels(decoded.channels, decoded.sample_rate, decoded.depth);
        self.document_id = self.document_id.saturating_add(1);
        self.cached_overview = None;
        self.cached_waveform = None;
        self.file_path = Some(path);
        self.playhead_frame = 0;
        self.selection = None;
        self.view_start = 0.0;
        self.view_end = 1.0;
        self.error = None;
        self.reset_meters();
        self.dirty_publish = true;
        Ok(())
    }

    pub(super) fn save_document(&mut self, payload: &Value) -> Result<(), String> {
        self.stop_active(false);
        let target = if self.picker_only {
            let raw = payload
                .get("path")
                .and_then(Value::as_str)
                .ok_or(SAVE_FAILED)?;
            files::save_picked(raw, self.session_owner.as_deref().ok_or(SAVE_FAILED)?)?
        } else {
            let raw = payload
                .get("path")
                .and_then(Value::as_str)
                .map(PathBuf::from)
                .or_else(|| self.file_path.clone())
                .ok_or("Missing destination `path`")?;
            files::prepare_save(&raw.to_string_lossy(), &self.allowed_folders)?
        };
        let depth = payload
            .get("depth")
            .and_then(Value::as_str)
            .and_then(BitDepth::parse)
            .unwrap_or(self.buffer.depth);
        let bytes = wav::encode(&self.buffer.channels, self.buffer.sample_rate, depth)?;
        target.write_atomic(&bytes)?;
        self.buffer.depth = depth;
        self.buffer.mark_saved();
        self.file_path = Some(target.into_path());
        self.error = None;
        self.dirty_publish = true;
        Ok(())
    }
}
