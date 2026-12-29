use std::env;

use opentelemetry::{
    global,
    trace::{Span, Tracer},
};
use otel_logger::setup_tracing;
use rstest::rstest;
use tracing::Level;

mod common;

#[rstest]
#[case::metrics("METRICS", true, "Failed to build OTLP metric exporter")]
#[case::logs("LOGS", true, "Failed to build OTLP log exporter")]
#[case::logs_disabled("LOGS", false, "ok")]
fn setup_tracing_with_invalid_endpoint(
    #[case] signal: &str,
    #[case] logs: bool,
    #[case] expected: &str,
) {
    common::run_child("init_child", |cmd| {
        cmd.env("OTEL_KIT_INIT_TEST_LOGS", logs.to_string())
            .env("OTEL_KIT_INIT_EXPECTED", expected)
            .env(
                format!("OTEL_EXPORTER_OTLP_{signal}_ENDPOINT"),
                "http://bad endpoint",
            );
    });
}

fn assert_tracer_active(expected: bool) {
    let span = global::tracer("probe").start("check");
    assert_eq!(span.is_recording(), expected);
    assert_eq!(span.span_context().is_valid(), expected);
}

#[test]
fn init_child() {
    let Ok(enabled) = env::var("OTEL_KIT_INIT_TEST_LOGS") else {
        return;
    };
    let outcome = match setup_tracing("test", &[], Level::INFO, vec![], enabled == "true") {
        Ok(guard) => {
            assert_tracer_active(true);
            guard.shutdown().unwrap();
            "ok".to_owned()
        }
        Err(error) => error.to_string(),
    };
    assert_eq!(outcome, env::var("OTEL_KIT_INIT_EXPECTED").unwrap());
    assert_tracer_active(false);
    common::child_done();
}
