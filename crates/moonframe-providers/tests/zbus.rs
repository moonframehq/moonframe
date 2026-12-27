//! The zbus 5 the app links on Linux is the copy in `crates/zbus`, which has
//! the fix for RUSTSEC-2026-0724.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use zbus::{
    Message,
    zvariant::{
        LE,
        serialized::{Context, Data},
    },
};

/// A method call `m` on `/`, whose last header field has the code `code`.
#[allow(unsafe_code, reason = "zbus reads a message from bytes only so")]
fn call_with_field(code: u8) -> zbus::Result<Message> {
    let mut fields = vec![1, 1, b'o', 0, 1, 0, 0, 0, b'/', 0, 0, 0, 0, 0, 0, 0];
    fields.extend([3, 1, b's', 0, 1, 0, 0, 0, b'm', 0, 0, 0, 0, 0, 0, 0]);
    fields.extend([code, 1, b'u', 0, 7, 0, 0, 0]);
    let mut bytes = vec![b'l', 1, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0];
    bytes.extend(u32::try_from(fields.len()).unwrap().to_le_bytes());
    bytes.extend(fields);
    // SAFETY: a whole message, laid out as the D-Bus specification says.
    unsafe { Message::from_bytes(Data::new(bytes, Context::new_dbus(LE, 0))) }
}

#[test]
fn a_header_field_zbus_does_not_know_is_ignored() {
    for code in [10, 200] {
        let message = call_with_field(code).unwrap();
        assert_eq!(message.header().member().unwrap().as_str(), "m");
    }
}
