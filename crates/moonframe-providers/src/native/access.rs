//! The host calls a native provider may make, gated by the `capabilities`
//! of its provider.toml as a wasm provider's are: what lets a portable
//! provider behave the same compiled in.

use {
    crate::{Caller, Capabilities, Capability, Context, capability::DispatchContext},
    std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct Access {
    declared: Vec<Capability>,
    host: Capabilities,
    caller: Caller,
    dispatch: DispatchContext,
    busy: Arc<AtomicBool>,
    /// Those of provider.toml's the user turned off.
    refused: Vec<String>,
    /// `http` and `storage`, as a wasm provider has them.
    #[cfg(feature = "wasm")]
    builtin: std::sync::Mutex<crate::builtin::Builtins>,
    /// Apart from those, so a request that is waited for holds up no thread
    /// that signs in.
    #[cfg(feature = "secrets")]
    secrets: std::sync::Mutex<crate::secrets::Secrets>,
    /// See [`super::Handle::files_dir`].
    #[cfg(feature = "secrets")]
    pub(super) files: Option<std::path::PathBuf>,
    #[cfg(feature = "system")]
    system: std::sync::Mutex<Option<crate::system::SystemLoad>>,
}

impl Drop for Access {
    fn drop(&mut self) {
        self.detach();
    }
}

impl Access {
    pub(super) fn of(context: &Context) -> Self {
        Self {
            declared: context.manifest.capabilities.clone(),
            host: context.capabilities.clone(),
            caller: context.caller.clone(),
            dispatch: DispatchContext {
                epoch: context.instance_epoch,
                stop: Arc::clone(&context.stop),
                alive: Arc::new(AtomicBool::new(true)),
                inbox: context.inbox.clone(),
            },
            busy: Arc::default(),
            refused: context.builtin.refused.clone(),
            #[cfg(feature = "wasm")]
            builtin: std::sync::Mutex::new(crate::builtin::Builtins::new(context)),
            #[cfg(feature = "secrets")]
            secrets: std::sync::Mutex::new(crate::secrets::Secrets::new(
                &crate::builtin::slot(&context.name, &context.dir),
                context
                    .builtin
                    .data_dir
                    .as_ref()
                    .map(|dir| dir.join("secrets")),
            )),
            #[cfg(feature = "secrets")]
            files: context.builtin.data_dir.as_ref().map(|dir| {
                dir.join("files")
                    .join(crate::builtin::slot(&context.name, &context.dir))
            }),
            #[cfg(feature = "system")]
            system: std::sync::Mutex::default(),
        }
    }

    #[cfg(feature = "secrets")]
    pub(super) fn secrets_in_keyring(&self) -> bool {
        self.secrets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .in_keyring()
    }

    pub(super) fn detach(&self) {
        self.dispatch.alive.store(false, Ordering::Release);
        self.host.detach_instance(self.dispatch.epoch);
    }

    pub(super) fn host_call(
        &self,
        capability: &str,
        method: &str,
        args: &str,
    ) -> Result<String, String> {
        if !self.dispatch.is_active() {
            return Err("provider is stopping".into());
        }
        if capability == Capability::Secrets.name() {
            return self.secrets(method, args);
        }
        #[cfg(feature = "wasm")]
        if [Capability::Http.name(), Capability::Storage.name()].contains(&capability)
            && let Some(answer) = self.builtins().call(capability, method, args)
        {
            return answer;
        }
        self.host.call_with_context(
            &self.caller,
            Some(&self.dispatch),
            &self.busy,
            capability,
            method,
            args,
        )
    }

    #[cfg(feature = "wasm")]
    fn builtins(&self) -> std::sync::MutexGuard<'_, crate::builtin::Builtins> {
        self.builtin
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The provider takes `message`: if it is an answer of `http`, there is
    /// room for the next.
    pub(super) fn taking(&self, message: &crate::Message) {
        #[cfg(feature = "wasm")]
        if crate::http_access::answer(message) {
            let size = crate::json::json(&message.data).to_string().len();
            self.builtins().taken_http(size);
        }
        #[cfg(not(feature = "wasm"))]
        let _ = message;
    }

    /// The `secrets` capability, as a wasm provider has it.
    fn secrets(&self, method: &str, args: &str) -> Result<String, String> {
        let name = Capability::Secrets.name();
        if !self.declared.contains(&Capability::Secrets) || self.refused.iter().any(|no| no == name)
        {
            return Err(
                "needs `capabilities = [\"secrets\"]` in provider.toml, allowed".to_owned(),
            );
        }
        #[cfg(feature = "secrets")]
        {
            self.secrets
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .call(method, args)
        }
        #[cfg(not(feature = "secrets"))]
        {
            let _ = (method, args);
            Err("this build leaves out the `secrets` capability; enable its feature".to_owned())
        }
    }

    pub(super) fn system_load(&self) -> Result<serde_json::Value, String> {
        if !self.declared.contains(&Capability::System) {
            return Err("needs `capabilities = [\"system\"]` in provider.toml".to_owned());
        }
        #[cfg(feature = "system")]
        {
            let mut system = self
                .system
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let system = match &mut *system {
                Some(system) => system,
                empty => empty
                    .insert(crate::system::SystemLoad::new().map_err(|error| error.to_string())?),
            };
            Ok(system.sample())
        }
        #[cfg(not(feature = "system"))]
        {
            Err("this build leaves out the `system` capability; enable its feature".to_owned())
        }
    }
}
