use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use axum::{
    Router,
    body::Body,
    http::{Request, Response, StatusCode},
    routing::get,
};
use axum_otel::{AxumOtelOnFailure, Level, trace_layer};
use http_body_util::{BodyExt, Limited};
use opentelemetry::{
    KeyValue,
    trace::{Status, TracerProvider},
};
use opentelemetry_sdk::trace::{InMemorySpanExporter, Sampler, SdkTracerProvider};
use rstest::rstest;
use tower::{ServiceBuilder, ServiceExt, service_fn};
use tower_http::trace::OnFailure;
use tracing::{Span, subscriber::DefaultGuard};
use tracing_subscriber::{Registry, filter::LevelFilter, layer::SubscriberExt};

fn capture_spans() -> (SdkTracerProvider, InMemorySpanExporter, DefaultGuard) {
    let exporter = InMemorySpanExporter::default();
    let provider = SdkTracerProvider::builder()
        .with_sampler(Sampler::AlwaysOn)
        .with_span_limits(Default::default())
        .with_simple_exporter(exporter.clone())
        .build();
    let subscriber = Registry::default()
        .with(
            tracing_opentelemetry::OpenTelemetryLayer::new(provider.tracer("response"))
                .with_level(true),
        )
        .with(LevelFilter::INFO);
    let guard = tracing::subscriber::set_default(subscriber);
    (provider, exporter, guard)
}

fn broken_body() -> Body {
    // Headers succeed, but polling the body exceeds its byte limit.
    Body::new(Limited::new(Body::from("ab"), 1))
}

#[tokio::test(flavor = "current_thread")]
async fn body_error_marks_the_span_without_changing_http_status() {
    let (_provider, exporter, _guard) = capture_spans();
    let app = Router::new()
        .route("/", get(|| async { broken_body() }))
        .route_layer(trace_layer());
    let response = app.oneshot(Request::new(Body::empty())).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let error = response.into_body().collect().await.unwrap_err();

    let spans = exporter.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 1);
    let span = &spans[0];
    assert!(
        span.attributes
            .contains(&KeyValue::new("http.response.status_code", 200_i64))
    );
    assert_eq!(span.status, Status::error(error.to_string()));
    assert!(
        span.attributes
            .contains(&KeyValue::new("error.type", "_OTHER"))
    );
    assert!(span.attributes.contains(&KeyValue::new("level", "INFO")));
    let [response, failure] = &span.events[..] else {
        panic!(
            "expected one response and one failure, got {:?}",
            span.events
        );
    };
    assert_eq!(response.name, "response");
    assert!(
        response
            .attributes
            .contains(&KeyValue::new("level", "INFO"))
    );
    assert_eq!(failure.name, "response failed");
    assert!(
        failure
            .attributes
            .contains(&KeyValue::new("level", "ERROR"))
    );
}

#[tokio::test(flavor = "current_thread")]
async fn server_error_is_reported_before_the_body_and_only_once() {
    let (_provider, exporter, _guard) = capture_spans();
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    let layer = trace_layer().on_failure(move |failure, latency, span: &Span| {
        observed.fetch_add(1, Ordering::Relaxed);
        AxumOtelOnFailure::new().on_failure(failure, latency, span);
    });
    let status = StatusCode::INTERNAL_SERVER_ERROR;
    let app = Router::new()
        .route("/", get(move || async move { (status, broken_body()) }))
        .route_layer(layer);
    let response = app.oneshot(Request::new(Body::empty())).await.unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert!(response.into_body().collect().await.is_err());
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    let spans = exporter.get_finished_spans().unwrap();
    assert_eq!(spans[0].status, Status::error(""));
    assert!(
        spans[0]
            .attributes
            .contains(&KeyValue::new("error.type", "500"))
    );
}

#[rstest]
#[case::bad_request("/bad-request", true, false)]
#[case::unread("/broken", false, false)]
#[case::body_error("/broken", true, true)]
#[tokio::test(flavor = "current_thread")]
async fn filtered_failure_events_do_not_hide_body_errors_or_mark_unread_bodies(
    #[case] path: &str,
    #[case] read_body: bool,
    #[case] failed: bool,
) {
    let (_provider, exporter, _guard) = capture_spans();
    let app = Router::new()
        .route("/bad-request", get(|| async { StatusCode::BAD_REQUEST }))
        .route(
            "/broken",
            get(|| async { (StatusCode::BAD_REQUEST, broken_body()) }),
        )
        .route_layer(trace_layer().on_failure(AxumOtelOnFailure::new().level(Level::DEBUG)));
    let response = app
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    if read_body {
        assert_eq!(response.into_body().collect().await.is_err(), failed);
    } else {
        drop(response);
    }
    let spans = exporter.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 1);
    let span = &spans[0];
    if failed {
        assert!(matches!(span.status, Status::Error { .. }));
    } else {
        assert_eq!(span.status, Status::Unset);
    }
    assert_eq!(
        span.attributes
            .iter()
            .any(|attr| attr.key.as_str() == "error.type"),
        failed
    );
    assert!(span.events.iter().all(|e| e.name != "response failed"));
}

#[tokio::test(flavor = "current_thread")]
async fn service_error_has_no_http_status() {
    let (_provider, exporter, _guard) = capture_spans();
    let service = ServiceBuilder::new()
        .layer(trace_layer())
        .service(service_fn(|_: Request<Body>| async {
            Err::<Response<Body>, _>(std::io::Error::other("before headers"))
        }));
    let Err(error) = service.oneshot(Request::new(Body::empty())).await else {
        panic!("expected a service error");
    };
    assert_eq!(error.to_string(), "before headers");
    let spans = exporter.get_finished_spans().unwrap();
    assert_eq!(spans[0].status, Status::error("before headers"));
    assert!(
        spans[0]
            .attributes
            .contains(&KeyValue::new("error.type", "_OTHER"))
    );
    assert!(
        !spans[0]
            .attributes
            .iter()
            .any(|attr| attr.key.as_str() == "http.response.status_code")
    );
}
