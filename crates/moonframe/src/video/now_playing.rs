//! MediaPlayer has one command center per process. Only the window and
//! mod that published the current item can release it. Callbacks may run
//! on a system queue, so they only enqueue messages for the UI thread.
#![allow(unsafe_code, reason = "macOS MediaPlayer Objective-C API")]

use {
    block2::RcBlock,
    futures::channel::mpsc::UnboundedSender,
    gpui_kit::{App, Global, WindowId},
    moonframe_core::{Data, NowPlaying},
    objc2::{class, msg_send, rc::Retained, runtime::AnyObject},
    objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString},
    std::{ptr, time::Instant},
};

#[link(name = "MediaPlayer", kind = "framework")]
unsafe extern "C" {
    static MPMediaItemPropertyTitle: &'static NSString;
    static MPMediaItemPropertyPlaybackDuration: &'static NSString;
    static MPNowPlayingInfoPropertyElapsedPlaybackTime: &'static NSString;
    static MPNowPlayingInfoPropertyPlaybackRate: &'static NSString;
    static MPNowPlayingInfoPropertyMediaType: &'static NSString;
}

#[derive(Default)]
struct Center(Option<Session>);
impl Global for Center {}

struct Session {
    window: WindowId,
    owner: String,
    info: NowPlaying,
    published: Instant,
    center: Retained<AnyObject>,
    bindings: Vec<(Retained<AnyObject>, Retained<AnyObject>)>,
}

pub(crate) fn close(window: WindowId, cx: &mut App) {
    let active = &mut cx.default_global::<Center>().0;
    if active.as_ref().is_some_and(|s| s.window == window) {
        *active = None;
    }
}

pub(crate) fn update(window: WindowId, from: &str, item: Option<NowPlaying>, cx: &mut App) {
    let active = &mut cx.default_global::<Center>().0;
    let ours = active
        .as_mut()
        .filter(|s| s.window == window && s.owner == from);
    let Some(info) = item else {
        if ours.is_some() {
            *active = None;
        }
        return;
    };
    if let Some(session) = ours
        && capabilities(&info) == capabilities(&session.info)
    {
        if needs_update(
            &session.info,
            &info,
            session.published.elapsed().as_secs_f64(),
        ) {
            session.info = info;
            session.publish();
        }
        return;
    }
    let Some(sender) = crate::video::messages_for(window) else {
        return;
    };
    *active = None;
    // SAFETY: both centers are process singletons returned retained by objc2.
    let center = unsafe { msg_send![class!(MPNowPlayingInfoCenter), defaultCenter] };
    let mut session = Session {
        window,
        owner: from.to_owned(),
        info,
        published: Instant::now(),
        center,
        bindings: Vec::new(),
    };
    session.bind(sender);
    session.publish();
    *active = Some(session);
}

fn capabilities(info: &NowPlaying) -> (bool, bool, bool) {
    (info.duration > 0., info.next, info.previous)
}

// macOS advances elapsed time itself. Correct seeks and drift without
// republishing a dictionary for every tick of the player clock.
fn needs_update(old: &NowPlaying, new: &NowPlaying, elapsed: f64) -> bool {
    old.rate != new.rate
        || old.title != new.title
        || old.duration != new.duration
        || (old.position + elapsed * old.rate - new.position).abs()
            > if new.rate == 0. {
                0.
            } else {
                0.5
            }
}

impl Session {
    fn publish(&mut self) {
        self.published = Instant::now();
        let title = NSString::from_str(&self.info.title);
        let duration = NSNumber::new_f64(self.info.duration);
        let elapsed = NSNumber::new_f64(self.info.position);
        let rate = NSNumber::new_f64(self.info.rate);
        let video = NSNumber::new_u32(2); // MPNowPlayingInfoMediaTypeVideo
        let state = if self.info.rate == 0. {
            2usize
        } else {
            1usize
        }; // Paused or Playing
        // SAFETY: MediaPlayer exports these keys as constant NSStrings.
        // The center copies the dictionary and playbackState is NSUInteger.
        unsafe {
            let fields = NSDictionary::<NSString, AnyObject>::from_slices(
                &[
                    MPMediaItemPropertyTitle,
                    MPMediaItemPropertyPlaybackDuration,
                    MPNowPlayingInfoPropertyElapsedPlaybackTime,
                    MPNowPlayingInfoPropertyPlaybackRate,
                    MPNowPlayingInfoPropertyMediaType,
                ],
                &[&*title, &*duration, &*elapsed, &*rate, &*video],
            );
            let _: () = msg_send![&*self.center, setNowPlayingInfo: &*fields];
            let _: () = msg_send![&*self.center, setPlaybackState: state];
        }
    }

    fn bind(&mut self, sender: UnboundedSender<(String, Data)>) {
        let seekable = self.info.duration > 0.;
        // SAFETY: the command center owns MPRemoteCommand subclasses.
        // Only the two MPSkipIntervalCommands accept preferredIntervals,
        // and only the position command delivers a positionTime event.
        unsafe {
            let commands: Retained<AnyObject> =
                msg_send![class!(MPRemoteCommandCenter), sharedCommandCenter];
            let list: [(Retained<AnyObject>, &str, bool); 8] = [
                (msg_send![&*commands, playCommand], "play", true),
                (msg_send![&*commands, pauseCommand], "pause", true),
                (
                    msg_send![&*commands, togglePlayPauseCommand],
                    "toggle",
                    true,
                ),
                (
                    msg_send![&*commands, nextTrackCommand],
                    "next",
                    self.info.next,
                ),
                (
                    msg_send![&*commands, previousTrackCommand],
                    "previous",
                    self.info.previous,
                ),
                (
                    msg_send![&*commands, skipForwardCommand],
                    "forward",
                    seekable,
                ),
                (
                    msg_send![&*commands, skipBackwardCommand],
                    "backward",
                    seekable,
                ),
                (
                    msg_send![&*commands, changePlaybackPositionCommand],
                    "seek",
                    seekable,
                ),
            ];
            for (command, name, enabled) in list {
                let _: () = msg_send![&*command, setEnabled: enabled];
                if !enabled {
                    continue;
                }
                if matches!(name, "forward" | "backward") {
                    let intervals = NSArray::from_retained_slice(&[NSNumber::new_f64(10.)]);
                    let _: () = msg_send![&*command, setPreferredIntervals: &*intervals];
                }
                let (tx, owner) = (sender.clone(), self.owner.clone());
                let handler = RcBlock::new(move |event: *mut AnyObject| -> isize {
                    let mut fields =
                        std::collections::BTreeMap::from([("media".into(), Data::from(name))]);
                    if name == "seek" {
                        let seconds: f64 = msg_send![event, positionTime];
                        if !seconds.is_finite() {
                            return 200;
                        }
                        fields.insert("position".into(), Data::Number(seconds.max(0.)));
                    }
                    // MPRemoteCommandHandlerStatusSuccess / CommandFailed.
                    if tx
                        .unbounded_send((owner.clone(), Data::Map(fields)))
                        .is_ok()
                    {
                        0
                    } else {
                        200
                    }
                });
                let token = msg_send![&*command, addTargetWithHandler: &*handler];
                self.bindings.push((command, token));
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: remove exactly the opaque tokens returned by this
        // session's addTargetWithHandler: calls. Stopped is NSUInteger 3.
        unsafe {
            for (command, target) in &self.bindings {
                let _: () = msg_send![&**command, removeTarget: &**target];
            }
            let _: () = msg_send![&*self.center, setPlaybackState: 3usize];
            let _: () = msg_send![&*self.center, setNowPlayingInfo: ptr::null::<AnyObject>()];
        }
    }
}

#[cfg(test)]
mod tests {
    use {crate::video::now_playing::needs_update, moonframe_core::NowPlaying};

    #[test]
    fn updates_on_pause_rate_title_seek_and_clock_drift() {
        let old = NowPlaying {
            title: "Movie".into(),
            duration: 50.,
            position: 5.,
            rate: 2.,
            next: false,
            previous: false,
        };
        let mut new = old.clone();
        new.position = 9.1;
        assert!(!needs_update(&old, &new, 2.));
        assert!(needs_update(&old, &new, 0.));
        new.rate = 0.;
        assert!(needs_update(&old, &new, 2.));
        let paused = new.clone();
        assert!(!needs_update(&paused, &new, 30.));
        new.position += 0.1;
        assert!(needs_update(&paused, &new, 0.));
        new.title = "Next".into();
        new.rate = 2.;
        assert!(needs_update(&old, &new, 2.));
    }
}
