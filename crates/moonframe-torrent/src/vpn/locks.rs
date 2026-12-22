//! The engine settings the guard owns while it is on, so the settings
//! window shows them locked and never sends a change that loosens it.

use super::Guard;

impl Guard {
    /// Each setting the guard holds, with why. Empty while it is off.
    pub(crate) fn locks(&self) -> Vec<(&'static str, String)> {
        if !self.config.enabled {
            return Vec::new();
        }
        let mut locks = vec![
            (
                "upnp",
                "Off while the VPN guard binds the engine: UPnP would open a port on the home router."
                    .to_owned(),
            ),
            (
                "lsd",
                "Off while the VPN guard binds the engine: local discovery announces you to the home network."
                    .to_owned(),
            ),
        ];
        if let Some(port) = self.port() {
            locks.push((
                "listen_port",
                format!("Port {port} is the one the VPN forwards. Change it under VPN & Privacy."),
            ));
        }
        locks
    }
}
