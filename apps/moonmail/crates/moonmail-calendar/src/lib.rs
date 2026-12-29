//! Blocking calendar adapters. Call from a connection-owning worker.
// keep-sorted start
mod dav;
mod duration;
mod event;
mod folder;
mod google;
mod graph;
mod http;
mod ical;
mod imip;
mod windows_tz;
// keep-sorted end

pub use {
    dav::CalDav,
    event::{Calendar, CalendarApi, Event, Invitation, Participant, RsvpStatus, Window},
    folder::{Folder, FolderFingerprint},
    google::Google,
    graph::{DeltaPage, EventPatch, Graph, Rsvp},
    http::Error,
    imip::{MailReply, mail_reply},
    windows_tz::windows_to_iana,
};
