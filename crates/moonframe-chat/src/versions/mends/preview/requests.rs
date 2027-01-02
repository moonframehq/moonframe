//! A start reply can outlive its component. Register the hidden chat before
//! sending the reply, so leave can release it even without knowing its ID.
use {
    crate::{Chats, lock},
    moonframe_providers::Handle,
    serde_json::Value,
};

impl Chats {
    pub(crate) fn start_change(
        &mut self,
        host: &Handle,
        from: &str,
        msg: &Value,
    ) -> Result<Option<Value>, String> {
        self.release_change(host, from, &Value::Null)?;
        let answer = self.start_chat(host, "shell", msg)?;
        let id = answer["chat"].as_str().ok_or("The agent did not start.")?;
        lock(&self.state)
            .versions
            .changes
            .insert((host.origin(), from.to_owned()), id.to_owned());
        Ok(Some(answer))
    }

    pub(crate) fn release_change(
        &mut self,
        host: &Handle,
        from: &str,
        msg: &Value,
    ) -> Result<Option<Value>, String> {
        let mut state = lock(&self.state);
        let Some(id) = state
            .versions
            .changes
            .remove(&(host.origin(), from.to_owned()))
        else {
            return Ok(None);
        };
        // Registration and cancellation share this lock. An abandoned stage
        // either loses its lease before insertion or is removed here.
        let drafts = &mut state.versions.previews;
        let abandoned = drafts
            .iter()
            .find_map(|(chat, draft)| {
                (draft.by == id && msg["keep"].as_str() != Some(draft.id.as_str()))
                    .then(|| chat.clone())
            })
            .and_then(|chat| drafts.remove(&chat));
        let live = state.chat(&id).is_some();
        drop(state);
        drop(abandoned);
        if live {
            self.close(host, (from, "shell"), &id, msg)?;
        }
        Ok(None)
    }
}
