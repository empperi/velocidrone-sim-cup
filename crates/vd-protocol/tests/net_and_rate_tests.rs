#![allow(missing_docs, clippy::indexing_slicing)]

use std::net::Ipv4Addr;
use std::time::Duration;

use vd_protocol::{
    ProtocolError, RateMonitorConfig, RateWindow, evaluate_frame_rate, resolve_target_url_with,
};
use vd_types::time::UnixMicros;

#[test]
fn resolve_target_url_accepts_explicit_ws_and_wss_urls() {
    let ws = resolve_target_url_with(Some("ws://192.168.1.50:60003"), 60003, || {
        unreachable!("detector must not be called when explicit url is given")
    })
    .unwrap();
    assert_eq!(ws.scheme(), "ws");
    assert_eq!(ws.host_str(), Some("192.168.1.50"));
    assert_eq!(ws.port(), Some(60003));

    let wss = resolve_target_url_with(Some("wss://race.example.com:8443/live"), 60003, || {
        unreachable!("detector must not be called when explicit url is given")
    })
    .unwrap();
    assert_eq!(wss.scheme(), "wss");
    assert_eq!(wss.host_str(), Some("race.example.com"));
    assert_eq!(wss.path(), "/live");
}

#[test]
fn resolve_target_url_rejects_invalid_scheme_missing_host_and_malformed_urls() {
    for bad in [
        "http://192.168.1.50:60003",
        "https://192.168.1.50:60003",
        "ws://:60003",
        "not a valid url",
    ] {
        let err = resolve_target_url_with(Some(bad), 60003, || Ok(Ipv4Addr::new(192, 168, 1, 50)))
            .unwrap_err();
        assert!(
            matches!(err, ProtocolError::InvalidWebSocketUrl { .. }),
            "expected InvalidWebSocketUrl for `{bad}`, got {err:?}"
        );
    }
}

#[test]
fn resolve_target_url_uses_detected_lan_ip_and_rejects_unspecified_or_loopback() {
    let resolved =
        resolve_target_url_with(None, 60003, || Ok(Ipv4Addr::new(192, 168, 1, 50))).unwrap();
    assert_eq!(resolved.as_str(), "ws://192.168.1.50:60003/velocidrone");

    for unusable in [Ipv4Addr::UNSPECIFIED, Ipv4Addr::LOCALHOST] {
        let err = resolve_target_url_with(None, 60003, || Ok(unusable)).unwrap_err();
        assert!(
            matches!(err, ProtocolError::LanIpDetectionFailed(_)),
            "expected LanIpDetectionFailed for {unusable}, got {err:?}"
        );
    }
}

#[test]
fn rate_monitor_ignores_short_burst_below_threshold_over_window() {
    let config = RateMonitorConfig::default();
    let mut window = RateWindow::default();
    let start = UnixMicros::from_micros(1_000_000);

    // 5 frames in 40ms is 100Hz instantaneously, but only 2.5 Hz over the 2s window.
    for i in 0..5_u64 {
        let ts = start.saturating_add(Duration::from_millis(i * 10));
        let (next_window, warning) = evaluate_frame_rate(&window, config, ts);
        window = next_window;
        assert!(
            warning.is_none(),
            "short burst should not trigger warning at frame {i}"
        );
    }
}

#[test]
fn rate_monitor_warns_above_threshold_and_respects_cooldown() {
    let config = RateMonitorConfig::default();
    let mut window = RateWindow::default();
    let start = UnixMicros::from_micros(10_000_000);

    // 50 frames inside 2s = 25.0 Hz (must strictly exceed 25.0 Hz, so no warning yet).
    for i in 0..50_u64 {
        let ts = start.saturating_add(Duration::from_millis(i * 35));
        let (next_window, warning) = evaluate_frame_rate(&window, config, ts);
        window = next_window;
        assert!(warning.is_none(), "expected no warning at count {}", i + 1);
    }

    // 51st frame within 2s => 51 / 2.0 = 25.5 Hz > 25.0 Hz -> emits warning.
    let warn_ts = start.saturating_add(Duration::from_millis(50 * 35));
    let (next_window, warning) = evaluate_frame_rate(&window, config, warn_ts);
    window = next_window;
    let hz = warning.expect("51 frames inside 2s window should trigger warning");
    assert!((hz - 25.5).abs() < 1e-9);

    // Subsequent high-rate frames within 30s cooldown must not re-warn.
    for i in 1..=10_u64 {
        let ts = warn_ts.saturating_add(Duration::from_millis(i * 20));
        let (next_window, suppressed) = evaluate_frame_rate(&window, config, ts);
        window = next_window;
        assert!(
            suppressed.is_none(),
            "warning must be suppressed during 30s cooldown"
        );
    }

    // Advance past 30s cooldown and feed another sustained burst -> warns again.
    let after_cooldown = warn_ts.saturating_add(Duration::from_secs(30));
    for i in 0..50_u64 {
        let ts = after_cooldown.saturating_add(Duration::from_millis(i * 30));
        let (next_window, _) = evaluate_frame_rate(&window, config, ts);
        window = next_window;
    }
    let second_warn_ts = after_cooldown.saturating_add(Duration::from_millis(50 * 30));
    let (_final_window, second_warning) = evaluate_frame_rate(&window, config, second_warn_ts);
    assert!(
        second_warning.is_some(),
        "sustained >25 Hz after 30s cooldown should warn again"
    );
}
