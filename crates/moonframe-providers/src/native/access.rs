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
            #[cfg(feature = "system")]
            system: std::sync::Mutex::default(),
        }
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
        self.host.call_with_context(
            &self.caller,
            Some(&self.dispatch),
            &self.busy,
            capability,
            method,
            args,
        )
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
