//! Only retry an explicit QUIC refusal before the first relay stream opens.

use {sheprd_relay::client, std::time::Duration};

fn refused(error: &client::Error) -> bool {
    matches!(
        error,
        client::Error::Connection(quinn::ConnectionError::ConnectionClosed(close))
            if close.error_code == quinn::TransportErrorCode::CONNECTION_REFUSED
    )
}

pub(super) async fn connect<F>(
    mut open: impl FnMut() -> F,
) -> Result<quinn::Connection, client::Error>
where
    F: Future<Output = Result<quinn::Connection, client::Error>>,
{
    // The public relay recovers one connection per second. Keep independent
    // guests from racing for the same refill. The caller owns the deadline.
    let mut delays = [1000, 2000].into_iter();
    loop {
        match open().await {
            Err(error) if refused(&error) => {
                let Some(base) = delays.next() else {
                    return Err(error);
                };
                let mut byte = [0];
                let _ = getrandom::fill(&mut byte);
                let jitter = base * u64::from(byte[0]) / 255;
                tokio::time::sleep(Duration::from_millis(base + jitter)).await;
            },
            result => return result,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        crate::editing::retry::{connect, refused},
        sheprd_relay::{Options, client, endpoint::decode_pin, wire::Status},
        std::{cell::Cell, time::Duration},
        tokio::time::timeout,
    };

    async fn after_burst(per_minute: u32) -> (usize, Result<quinn::Connection, client::Error>) {
        let (socket, info) =
            sheprd_relay::bind_quic("127.0.0.1:0".parse().unwrap(), None, None).unwrap();
        let addr = socket.local_addr().unwrap();
        let pin = decode_pin(&info.pin).unwrap();
        let mut options = Options::default();
        options.limits.connections_per_minute = per_minute;
        let (_, hub) = sheprd_relay::app(&options, Some(info)).unwrap();
        let server = tokio::spawn(sheprd_relay::quic::run(socket, hub.clone()));
        let burst = sheprd_relay::bucket::Rate::per_minute(per_minute).burst;
        for _ in 0..burst {
            assert_eq!(
                hub.allow_connect(addr.ip()),
                sheprd_relay::bucket::Outcome::Allowed
            );
        }
        let attempts = Cell::new(0);
        let result = timeout(
            Duration::from_secs(9),
            connect(|| {
                attempts.set(attempts.get() + 1);
                client::connect(addr, pin)
            }),
        )
        .await
        .unwrap();
        server.abort();
        (attempts.get(), result)
    }

    #[tokio::test]
    async fn a_drained_connection_bucket_recovers_before_the_guest_dials() {
        let (attempts, result) = after_burst(60).await;
        assert_eq!(attempts, 2);
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn persistent_refusals_stop_after_two_retries() {
        let (attempts, result) = after_burst(1).await;
        assert_eq!(attempts, 3);
        assert!(refused(&result.unwrap_err()));
    }

    #[test]
    fn never_replay_a_pin_mismatch_ambiguous_loss_or_protocol_refusal() {
        for error in [
            client::Error::PinMismatch,
            client::Error::Connection(quinn::ConnectionError::TimedOut),
            client::Error::Refused(Status::Forbidden),
            client::Error::Refused(Status::Busy),
            client::Error::Refused(Status::Limited),
        ] {
            assert!(!refused(&error));
        }
    }
}
