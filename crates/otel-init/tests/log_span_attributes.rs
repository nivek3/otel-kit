#![cfg(feature = "subscriber")]

use opentelemetry::logs::AnyValue;
use opentelemetry_sdk::{
    logs::{InMemoryLogExporter, SdkLoggerProvider},
    metrics::SdkMeterProvider,
    trace::SdkTracerProvider,
};
use otel_init::init_tracing_subscriber;
use tracing_subscriber::EnvFilter;

#[test]
fn exported_logs_inherit_only_allowlisted_span_fields() {
    let exporter = InMemoryLogExporter::default();
    let provider = SdkLoggerProvider::builder()
        .with_simple_exporter(exporter.clone())
        .build();
    let guard = init_tracing_subscriber(
        "test",
        EnvFilter::new("log_span_attributes=info"),
        vec![],
        SdkTracerProvider::builder().build(),
        SdkMeterProvider::builder().build(),
        Some(provider),
    )
    .unwrap();

    let request = tracing::info_span!(
        "request",
        http.request.method = "GET",
        url.path = "/users/1",
        http.route = tracing::field::Empty,
        request_id = "req-1",
        url.query = "private"
    );
    request.record("http.route", "/users/{id}");
    request.in_scope(|| tracing::info!(status = 200, latency = 7, "response"));
    drop(request);
    tracing::info!("outside request");

    let logs = exporter.get_emitted_logs().unwrap();
    assert_eq!(logs.len(), 2);
    let record = &logs[0].record;
    assert_eq!(record.body(), Some(&AnyValue::from("response")));
    let value = |key: &str| {
        record
            .attributes_iter()
            .find(|(k, _)| k.as_str() == key)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(value("status"), Some(AnyValue::Int(200)));
    assert_eq!(value("latency"), Some(AnyValue::Int(7)));
    assert_eq!(value("http.request.method"), Some(AnyValue::from("GET")));
    assert_eq!(value("url.path"), Some(AnyValue::from("/users/1")));
    assert_eq!(value("http.route"), Some(AnyValue::from("/users/{id}")));
    assert_eq!(value("request_id"), Some(AnyValue::from("req-1")));
    assert_eq!(value("url.query"), None);
    assert!(
        !logs[1]
            .record
            .attributes_iter()
            .any(|(k, _)| k.as_str() == "request_id")
    );
    guard.shutdown().unwrap();
}
