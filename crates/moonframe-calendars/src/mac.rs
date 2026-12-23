//! EventKit: what the Calendar app has, from every account of the user's.
#![allow(unsafe_code)] // EventKit is only reachable through Objective-C messages.

use {
    crate::{
        events::{Event, Source},
        worker::Job,
    },
    block2::RcBlock,
    chrono::{DateTime, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone as _, Weekday},
    objc2::{
        rc::{Retained, autoreleasepool},
        runtime::{Bool, NSObjectProtocol, ProtocolObject},
        sel,
    },
    objc2_core_graphics::CGColor,
    objc2_event_kit::{
        EKAuthorizationStatus, EKEntityType, EKEvent, EKEventStatus, EKEventStore,
        EKEventStoreChangedNotification,
    },
    objc2_foundation::{
        NSBundle, NSCalendar, NSDate, NSError, NSNotification, NSNotificationCenter,
    },
    std::{
        ptr::NonNull,
        sync::{Mutex, mpsc},
        time::Duration,
    },
};

/// How long the user may take to answer macOS's question.
const DECIDE: Duration = Duration::from_secs(120);

const DENIED: &str = "macOS doesn't let this app read the calendars. Allow it in System Settings, Privacy & Security, Calendars.";

/// Whether this process runs from a `.app`: only its Info.plist says why it
/// asks, without which macOS ends a program that does.
pub(crate) fn bundled() -> bool {
    NSBundle::mainBundle()
        .bundlePath()
        .to_string()
        .ends_with(".app")
}

pub(crate) struct Mac {
    store: Retained<EKEventStore>,
    /// Kept to hear of changes: what the notification centre gave for it.
    changes: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

impl Mac {
    pub fn new(jobs: mpsc::Sender<Job>) -> Self {
        let jobs = Mutex::new(jobs);
        let changed = RcBlock::new(move |_: NonNull<NSNotification>| {
            if let Ok(jobs) = jobs.lock() {
                let _ = jobs.send(Job::Changed);
            }
        });
        // SAFETY: the store is used on this thread only; the block is Send
        // and Sync (a locked channel), as any thread may post the change.
        unsafe {
            let store = EKEventStore::new();
            let changes = NSNotificationCenter::defaultCenter()
                .addObserverForName_object_queue_usingBlock(
                    Some(EKEventStoreChangedNotification),
                    Some(&store),
                    None,
                    &changed,
                );
            Self { store, changes }
        }
    }

    /// Asks macOS's question and waits for the user.
    fn request(&self) -> Result<bool, String> {
        let (answer, answered) = mpsc::channel();
        let done = RcBlock::new(move |yes: Bool, _: *mut NSError| {
            let _ = answer.send(yes.as_bool());
        });
        // SAFETY: the block has the signature both methods document, and
        // EventKit copies it; the newer one is there from macOS 14.
        unsafe {
            if self
                .store
                .respondsToSelector(sel!(requestFullAccessToEventsWithCompletion:))
            {
                self.store
                    .requestFullAccessToEventsWithCompletion(RcBlock::as_ptr(&done));
            } else {
                #[allow(deprecated)]
                self.store.requestAccessToEntityType_completion(
                    EKEntityType::Event,
                    RcBlock::as_ptr(&done),
                );
            }
        }
        answered.recv_timeout(DECIDE).map_err(|_| {
            "macOS's question about the calendars was not answered; try again".to_owned()
        })
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        // SAFETY: what the centre returned for this observer.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver(self.changes.as_ref()) };
    }
}

impl Source for Mac {
    fn access(&self) -> Result<(), String> {
        // SAFETY: a class method any thread may call.
        let status = unsafe { EKEventStore::authorizationStatusForEntityType(EKEntityType::Event) };
        let allowed = match status {
            EKAuthorizationStatus::FullAccess => true,
            EKAuthorizationStatus::NotDetermined => {
                let yes = self.request()?;
                if yes {
                    // SAFETY: on the thread that has the store; it was made
                    // before it could see anything.
                    unsafe { self.store.reset() };
                }
                yes
            },
            _ => false,
        };
        if allowed {
            return Ok(());
        }
        Err(DENIED.to_owned())
    }

    fn events(&self, from: NaiveDate, to: NaiveDate) -> Result<Vec<Event>, String> {
        let (from, to) = (moment(from)?, moment(to)?);
        Ok(autoreleasepool(|_| {
            // SAFETY: on the thread that has the store; its events are read
            // here and not kept.
            unsafe {
                let days = self
                    .store
                    .predicateForEventsWithStartDate_endDate_calendars(&from, &to, None);
                self.store
                    .eventsMatchingPredicate(&days)
                    .iter()
                    .filter_map(|event| read(&event))
                    .collect()
            }
        }))
    }

    fn denied(&self) -> Option<String> {
        // SAFETY: a class method any thread may call.
        let status = unsafe { EKEventStore::authorizationStatusForEntityType(EKEntityType::Event) };
        let open = [
            EKAuthorizationStatus::FullAccess,
            EKAuthorizationStatus::NotDetermined,
        ];
        (!open.contains(&status)).then(|| DENIED.to_owned())
    }

    fn week_starts(&self) -> Weekday {
        weekday(NSCalendar::currentCalendar().firstWeekday())
    }
}

/// The system's days: Sunday is 1. Any may start the user's week.
fn weekday(number: usize) -> Weekday {
    match number {
        1 => Weekday::Sun,
        3 => Weekday::Tue,
        4 => Weekday::Wed,
        5 => Weekday::Thu,
        6 => Weekday::Fri,
        7 => Weekday::Sat,
        _ => Weekday::Mon,
    }
}

/// When `day` starts here.
fn moment(day: NaiveDate) -> Result<Retained<NSDate>, String> {
    let midnight = day.and_time(NaiveTime::MIN);
    // Where the clocks change at midnight, the day starts an hour later.
    let start = Local
        .from_local_datetime(&midnight)
        .earliest()
        .or_else(|| {
            Local
                .from_local_datetime(&(midnight + chrono::Duration::hours(1)))
                .earliest()
        })
        .ok_or("that day is out of reach")?;
    #[allow(clippy::cast_precision_loss)] // Whole seconds, far under 2^52.
    Ok(NSDate::dateWithTimeIntervalSince1970(
        start.timestamp() as f64
    ))
}

fn local(date: &NSDate) -> Option<NaiveDateTime> {
    #[allow(clippy::cast_possible_truncation)] // Rounded; saturates past any date.
    let seconds = date.timeIntervalSince1970().round() as i64;
    Some(
        DateTime::from_timestamp(seconds, 0)?
            .with_timezone(&Local)
            .naive_local(),
    )
}

/// SAFETY: call on the thread of the store `event` came from.
unsafe fn read(event: &EKEvent) -> Option<Event> {
    let filled = |text: Retained<objc2_foundation::NSString>| {
        let text = text.to_string();
        (!text.trim().is_empty()).then_some(text)
    };
    // SAFETY: plain properties, as the caller promises the thread.
    unsafe {
        if event.status() == EKEventStatus::Canceled {
            return None;
        }
        let all_day = event.isAllDay();
        let start = local(&event.startDate())?;
        let mut end = local(&event.endDate())?.max(start);
        if all_day {
            // It ends a second before midnight, or at it.
            let last = (end - chrono::Duration::seconds(1)).max(start).date();
            end = last.succ_opt()?.and_time(NaiveTime::MIN);
        }
        let calendar = event.calendar();
        let people = event.attendees().map(|people| {
            people
                .iter()
                .filter_map(|one| one.name().and_then(filled))
                .collect()
        });
        Some(Event {
            id: event.calendarItemIdentifier().to_string(),
            calendar: calendar
                .as_ref()
                .map(|one| one.title().to_string())
                .unwrap_or_default(),
            color: calendar
                .and_then(|one| one.CGColor())
                .and_then(|color| hex(&color)),
            title: filled(event.title()).unwrap_or_else(|| "Untitled".to_owned()),
            start,
            end,
            all_day,
            place: event.location().and_then(filled),
            people: people.unwrap_or_default(),
            url: event
                .URL()
                .and_then(|url| url.absoluteString())
                .map(|url| url.to_string())
                .filter(|url| url.starts_with("https://") && url.len() <= 2000),
            tentative: event.status() == EKEventStatus::Tentative,
        })
    }
}

/// `#rrggbb`, of a colour with red, green and blue.
fn hex(color: &CGColor) -> Option<String> {
    if CGColor::number_of_components(Some(color)) != 4 {
        return None;
    }
    let parts = CGColor::components(Some(color));
    if parts.is_null() {
        return None;
    }
    // SAFETY: the colour outlives the slice, and has four of them.
    let parts = unsafe { std::slice::from_raw_parts(parts, 4) };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0 to 255.
    let byte = |part: f64| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some(format!(
        "#{:02x}{:02x}{:02x}",
        byte(parts[0]),
        byte(parts[1]),
        byte(parts[2])
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_week_may_start_on_any_day() {
        let mut day = Weekday::Sun;
        for number in 1..=7 {
            assert_eq!(weekday(number), day);
            day = day.succ();
        }
    }
}
