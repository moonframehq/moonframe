//! Forward host messages and the workspace outbox to the provider manager.
use {super::Hub, moonframe_core::Data};

impl Hub {
    /// Sends one host-originated message directly to `provider` (used by Tailor).
    pub(in crate::app) fn send_provider(
        &mut self,
        provider: &str,
        sender: &str,
        message: Data,
    ) -> Result<(), String> {
        self.providers
            .send_for(provider, sender, 0, message)
            .map_err(|error| error.to_string())
    }

    /// Starts the providers `wanted` names, and hands each message the
    /// window `origin` sent on to its provider.
    pub(in crate::app) fn send(
        &mut self,
        origin: u64,
        wanted: Option<std::collections::BTreeSet<String>>,
        outbox: impl Iterator<Item = moonframe_core::causal::Outgoing>,
        from: &str,
    ) {
        self.providers.want(wanted);
        for (provider, sender, message, cause) in outbox {
            if let Some(tailor) = &self.tailor {
                tailor.observe_provider_send(&provider, &sender, &message);
            }
            if let Err(problem) =
                self.providers
                    .send_causal(&provider, &sender, Some(origin), message, cause)
            {
                tracing::warn!("{from}: {problem}");
            }
        }
    }
}
