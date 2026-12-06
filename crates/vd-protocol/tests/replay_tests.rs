#![allow(missing_docs, clippy::indexing_slicing)]

use std::time::Duration;

use vd_protocol::{
    CaptureEvent, CaptureRecord, ProtocolError, ReplaySpeed, ReplayStream, build_record,
    compute_replay_delay,
};
use vd_types::time::{ElapsedMicros, UnixMicros};

fn sample_records() -> Vec<CaptureRecord> {
    let start = UnixMicros::from_micros(10_000_000);
    vec![
        build_record(
            0,
            start,
            start,
            CaptureEvent::SessionStarted {
                target_url: "ws://192.168.1.42:60003".to_owned(),
                cli_version: "0.1.0".to_owned(),
            },
        ),
        build_record(
            1,
            start,
            start.saturating_add(Duration::from_secs(1)),
            CaptureEvent::Connected {
                remote_addr: "192.168.1.42:60003".to_owned(),
            },
        ),
        build_record(
            2,
            start,
            start.saturating_add(Duration::from_millis(3_500)),
            CaptureEvent::WsText {
                raw: r#"{"gate":1}"#.to_owned(),
            },
        ),
    ]
}

async fn ensure_pending_for(
    fut: &mut std::pin::Pin<&mut impl std::future::Future<Output = Option<CaptureRecord>>>,
    early: Duration,
) -> bool {
    if early.is_zero() {
        return true;
    }
    tokio::select! {
        biased;
        _ = fut.as_mut() => false,
        () = tokio::time::sleep(early) => true,
    }
}

async fn next_after_expected_delay(
    stream: &mut ReplayStream,
    expected_delay: Duration,
) -> Option<CaptureRecord> {
    let fut = stream.next_record();
    tokio::pin!(fut);
    let early = expected_delay.saturating_sub(Duration::from_millis(1));
    assert!(
        ensure_pending_for(&mut fut, early).await,
        "record resolved earlier than {expected_delay:?}"
    );
    let window = if expected_delay.is_zero() {
        Duration::from_nanos(1)
    } else {
        Duration::from_millis(2)
    };
    tokio::select! {
        biased;
        rec = &mut fut => rec,
        () = tokio::time::sleep(window) => None,
    }
}

#[test]
fn replay_speed_from_factor_validates_inputs() {
    assert_eq!(
        ReplaySpeed::from_factor(1.0).unwrap(),
        ReplaySpeed::Factor(1.0)
    );
    assert_eq!(
        ReplaySpeed::from_factor(10.0).unwrap(),
        ReplaySpeed::Factor(10.0)
    );
    assert_eq!(
        ReplaySpeed::from_factor(0.25).unwrap(),
        ReplaySpeed::Factor(0.25)
    );

    for invalid in [0.0, -0.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let err = ReplaySpeed::from_factor(invalid).unwrap_err();
        assert!(matches!(err, ProtocolError::InvalidReplaySpeed(_)));
    }
}

#[test]
fn compute_replay_delay_handles_instant_factor_and_saturating_order() {
    let t0 = ElapsedMicros::from_micros(1_000_000);
    let t1 = ElapsedMicros::from_micros(3_000_000);

    assert_eq!(
        compute_replay_delay(t0, t1, ReplaySpeed::Instant),
        Duration::ZERO
    );
    assert_eq!(
        compute_replay_delay(t1, t0, ReplaySpeed::Factor(1.0)),
        Duration::ZERO
    );
    assert_eq!(
        compute_replay_delay(t0, t0, ReplaySpeed::Factor(1.0)),
        Duration::ZERO
    );
    assert_eq!(
        compute_replay_delay(t0, t1, ReplaySpeed::Factor(1.0)),
        Duration::from_secs(2)
    );
    assert_eq!(
        compute_replay_delay(t0, t1, ReplaySpeed::Factor(2.0)),
        Duration::from_secs(1)
    );
    assert_eq!(
        compute_replay_delay(t0, t1, ReplaySpeed::Factor(10.0)),
        Duration::from_millis(200)
    );
    assert_eq!(
        compute_replay_delay(t0, t1, ReplaySpeed::Factor(0.5)),
        Duration::from_secs(4)
    );
}

#[tokio::test(start_paused = true)]
async fn replay_stream_1x_pacing_with_virtual_clock() {
    let mut stream = ReplayStream::new(sample_records(), ReplaySpeed::Factor(1.0));
    assert_eq!(stream.speed(), ReplaySpeed::Factor(1.0));
    assert_eq!(stream.remaining(), 3);

    assert_eq!(
        next_after_expected_delay(&mut stream, Duration::ZERO)
            .await
            .unwrap()
            .seq,
        0
    );
    assert_eq!(
        next_after_expected_delay(&mut stream, Duration::from_secs(1))
            .await
            .unwrap()
            .seq,
        1
    );
    assert_eq!(
        next_after_expected_delay(&mut stream, Duration::from_millis(2_500))
            .await
            .unwrap()
            .seq,
        2
    );
    assert!(stream.next_record().await.is_none());
}

#[tokio::test(start_paused = true)]
async fn replay_stream_10x_pacing_with_virtual_clock() {
    let mut stream = ReplayStream::new(sample_records(), ReplaySpeed::from_factor(10.0).unwrap());

    assert_eq!(
        next_after_expected_delay(&mut stream, Duration::ZERO)
            .await
            .unwrap()
            .seq,
        0
    );
    assert_eq!(
        next_after_expected_delay(&mut stream, Duration::from_millis(100))
            .await
            .unwrap()
            .seq,
        1
    );
    assert_eq!(
        next_after_expected_delay(&mut stream, Duration::from_millis(250))
            .await
            .unwrap()
            .seq,
        2
    );
    assert!(stream.next_record().await.is_none());
}

#[tokio::test(start_paused = true)]
async fn replay_stream_instant_yields_all_records_without_waiting() {
    let mut stream = ReplayStream::new(sample_records(), ReplaySpeed::Instant);
    for expected_seq in 0..3 {
        let rec = next_after_expected_delay(&mut stream, Duration::ZERO)
            .await
            .unwrap();
        assert_eq!(rec.seq, expected_seq);
    }
    assert!(stream.next_record().await.is_none());
}
