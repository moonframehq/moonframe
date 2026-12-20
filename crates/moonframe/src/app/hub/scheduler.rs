//! An always-ready stream never yields in a plain next().await loop.
use {
    super::{Hub, budget::Budget, deliver},
    futures::{StreamExt, channel::mpsc::UnboundedReceiver},
    gpui_kit::Context,
    moonframe_providers::Event,
    std::{future::poll_fn, task::Poll, time::Duration},
};

pub(super) fn listen(events: UnboundedReceiver<Event>, cx: &mut Context<Hub>) {
    cx.spawn(async move |hub, cx| {
        let executor = cx.background_executor().clone();
        run(
            events,
            |event| {
                let Ok(deliveries) = hub.update(cx, |hub, _| hub.route(event)) else {
                    return false;
                };
                cx.update(|cx| deliver(deliveries, cx));
                true
            },
            || executor.timer(Duration::from_millis(1)),
        )
        .await;
    })
    .detach();
}

/// Route and deliver each event together. A short background timer between
/// full slices lets the platform service input even on executors that run
/// ready tasks until empty. Never arm one without a confirmed next event.
async fn run<T, F: Future>(
    mut events: UnboundedReceiver<T>,
    mut deliver: impl FnMut(T) -> bool,
    pause: impl Fn() -> F,
) {
    let mut pending = None;
    loop {
        let more = poll_fn(|cx| {
            let mut budget = Budget::new();
            loop {
                let next = match pending.take() {
                    Some(event) => Some(event),
                    None => std::task::ready!(events.poll_next_unpin(cx)),
                };
                let Some(event) = next else {
                    return Poll::Ready(false);
                };
                if !deliver(event) {
                    return Poll::Ready(false);
                }
                if budget.spent() {
                    // When empty the receiver registers this task for the
                    // next send. No timer needed on idle or disconnect.
                    pending = std::task::ready!(events.poll_next_unpin(cx));
                    return Poll::Ready(pending.is_some());
                }
            }
        })
        .await;
        if !more {
            return;
        }
        pause().await;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::{super::budget::LIMIT, *},
        futures::{
            channel::mpsc,
            task::{ArcWake, waker},
        },
        std::{
            cell::RefCell,
            pin::pin,
            sync::{
                Arc,
                atomic::{AtomicBool, Ordering},
            },
            task::Context,
        },
    };

    #[derive(Default)]
    struct Signal(AtomicBool);
    impl ArcWake for Signal {
        fn wake_by_ref(signal: &Arc<Self>) {
            signal.0.store(true, Ordering::SeqCst);
        }
    }

    // A manual executor: only a real wake can start another turn.
    #[test]
    fn continuous_replies_yield_and_idle_rearms() {
        let signal = Arc::new(Signal::default());
        let waker = waker(signal.clone());
        let mut cx = Context::from_waker(&waker);
        let (send, events) = mpsc::unbounded();
        let seen = RefCell::new(Vec::new());
        let end = LIMIT * 20;
        let mut task = pin!(run(
            events,
            |i| {
                seen.borrow_mut().push(i);
                if i < end {
                    send.unbounded_send(i + 1).unwrap();
                }
                true
            },
            || {
                let mut first = true;
                poll_fn(move |cx| {
                    if std::mem::take(&mut first) {
                        cx.waker().wake_by_ref();
                        Poll::Pending
                    } else {
                        Poll::Ready(())
                    }
                })
            }
        ));
        assert!(task.as_mut().poll(&mut cx).is_pending());
        assert!(!signal.0.load(Ordering::SeqCst));
        send.unbounded_send(0).unwrap();
        while seen.borrow().len() <= end {
            assert!(signal.0.swap(false, Ordering::SeqCst));
            let before = seen.borrow().len();
            assert!(task.as_mut().poll(&mut cx).is_pending());
            assert!((1..=LIMIT).contains(&(seen.borrow().len() - before)));
        }
        assert_eq!(*seen.borrow(), (0..=end).collect::<Vec<_>>());
        assert!(!signal.0.load(Ordering::SeqCst));
        send.unbounded_send(end + 1).unwrap();
        send.close_channel();
        assert!(signal.0.load(Ordering::SeqCst));
        assert!(task.as_mut().poll(&mut cx).is_ready());
        assert_eq!(seen.borrow().last(), Some(&(end + 1)));
    }

    #[test]
    fn dropped_hub_stops_with_events_queued() {
        let (send, events) = mpsc::unbounded();
        send.unbounded_send(1).unwrap();
        send.unbounded_send(2).unwrap();
        let seen = RefCell::new(Vec::new());
        let mut task = pin!(run(
            events,
            |event| {
                seen.borrow_mut().push(event);
                false
            },
            || std::future::pending::<()>()
        ));
        assert!(
            task.as_mut()
                .poll(&mut Context::from_waker(std::task::Waker::noop()))
                .is_ready()
        );
        assert!(send.is_closed());
        assert_eq!(*seen.borrow(), [1]);
    }
}
