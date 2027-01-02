//! Client context injection, server extraction and parent selection.
use std::convert::Infallible;

use http::{Request, Response};
use http_body::Frame;
use http_body_util::{BodyExt, Empty, StreamBody};
use opentelemetry::{Context, global, trace::TraceContextExt as _};
use opentelemetry_sdk::propagation::TraceContextPropagator;
use tokio_stream::StreamExt as _;
use tonic::body::Body;
use tonic_otel::ServerLayer;
use tower::{Layer, ServiceExt, service_fn};
use tracing::{Instrument, level_filters::LevelFilter};

pub mod common;
use common::{capture, capture_at, test_client_layer, unknown_request};

const TRACEPARENT: &str = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";

fn incoming(parent: &str) -> Request<()> {
    Request::post("/test.Echo/Unary")
        .header("traceparent", parent)
        .header("tracestate", "example=abc")
        .body(())
        .unwrap()
}

#[tokio::test]
async fn filtered_server_preserves_remote_parent_for_handler_and_nested_rpc() {
    let (exporter, _guard) = capture_at(LevelFilter::WARN);
    let server = service_fn(|_| {
        tracing::warn_span!("call").in_scope(|| {});
        async {
            tokio::task::yield_now().await;
            tracing::warn_span!("handler").in_scope(|| {});
            let client = service_fn(|req: Request<()>| async move {
                assert_eq!(req.headers()["traceparent"], TRACEPARENT);
                assert_eq!(req.headers()["tracestate"], "example=abc");
                Ok::<_, Infallible>(tonic::Status::ok("").into_http::<Body>())
            });
            test_client_layer()
                .layer(client)
                .oneshot(unknown_request())
                .await
        }
    });
    ServerLayer::new()
        .layer(server)
        .oneshot(incoming(TRACEPARENT))
        .await
        .unwrap();

    let spans = exporter.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 2);
    for span in spans {
        assert_eq!(
            span.span_context.trace_id().to_string(),
            "4bf92f3577b34da6a3ce929d0e0e4736"
        );
        assert_eq!(span.parent_span_id.to_string(), "00f067aa0ba902b7");
    }
    assert!(!Context::current().has_active_span());
}

#[tokio::test]
async fn filtered_rpc_uses_the_active_handler_as_parent() {
    use opentelemetry::trace::TracerProvider as _;
    use opentelemetry_sdk::trace::SdkTracerProvider;
    use tracing_opentelemetry::OpenTelemetrySpanExt as _;
    use tracing_subscriber::layer::SubscriberExt as _;

    global::set_text_map_propagator(TraceContextPropagator::new());
    let provider = SdkTracerProvider::default();
    for activate in [true, false] {
        let subscriber = tracing_subscriber::registry().with(LevelFilter::WARN).with(
            tracing_opentelemetry::layer()
                .with_tracer(provider.tracer("test"))
                .with_context_activation(activate),
        );
        let _guard = tracing::subscriber::set_default(subscriber);
        let server = service_fn(move |_| async move {
            let handler = tracing::warn_span!("handler");
            let parent = handler.context().span().span_context().span_id();
            let client = service_fn(move |req: Request<()>| async move {
                assert_eq!(
                    req.headers()["traceparent"],
                    format!("00-4bf92f3577b34da6a3ce929d0e0e4736-{parent}-01"),
                    "context_activation={activate}"
                );
                Ok::<_, Infallible>(tonic::Status::ok("").into_http::<Body>())
            });
            test_client_layer()
                .layer(client)
                .oneshot(unknown_request())
                .instrument(handler)
                .await
        });
        ServerLayer::new()
            .layer(server)
            .oneshot(incoming(TRACEPARENT))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn filtered_rpc_keeps_the_remote_parent_over_an_unrelated_span() {
    let (_traces, _guard) = capture_at(LevelFilter::WARN);
    let server = service_fn(|_| async {
        let client = service_fn(|req: Request<()>| async move {
            assert_eq!(req.headers()["traceparent"], TRACEPARENT);
            Ok::<_, Infallible>(tonic::Status::ok("").into_http::<Body>())
        });
        test_client_layer()
            .layer(client)
            .oneshot(unknown_request())
            .await
    });
    ServerLayer::new()
        .layer(server)
        .oneshot(incoming(TRACEPARENT))
        .instrument(tracing::warn_span!("unrelated"))
        .await
        .unwrap();
}

#[tokio::test]
async fn otel_layer_filter_preserves_context_even_when_tracing_is_enabled() {
    use tracing_subscriber::{
        Layer as _,
        layer::{Identity, SubscriberExt},
    };

    global::set_text_map_propagator(TraceContextPropagator::new());
    let subscriber = tracing_subscriber::registry()
        .with(Identity::new().with_filter(LevelFilter::TRACE))
        .with(tracing_opentelemetry::layer().with_filter(LevelFilter::WARN));
    let _guard = tracing::subscriber::set_default(subscriber);
    let server = service_fn(|_| async {
        assert!(tracing::Span::current().id().is_some());
        let client = service_fn(|req: Request<()>| async move {
            assert_eq!(req.headers()["traceparent"], TRACEPARENT);
            Ok::<_, Infallible>(tonic::Status::ok("").into_http::<Body>())
        });
        test_client_layer()
            .layer(client)
            .oneshot(unknown_request())
            .await
    });
    ServerLayer::new()
        .layer(server)
        .oneshot(incoming(TRACEPARENT))
        .await
        .unwrap();
    assert!(!Context::current().has_active_span());
}

#[tokio::test]
async fn filtered_server_keeps_interleaved_stream_contexts_separate() {
    let (_traces, _guard) = capture_at(LevelFilter::WARN);
    let call = |parent: &'static str| async move {
        assert!(!Context::current().has_active_span());
        let request = incoming(parent);
        let expected = otel_http::propagation::extract_context_from_headers(request.headers())
            .span()
            .span_context()
            .trace_id();
        let server = service_fn(move |_| async move {
            tokio::task::yield_now().await;
            assert_eq!(
                Context::current().span().span_context().trace_id(),
                expected
            );
            let frames = tokio_stream::once(()).then(move |_| async move {
                tokio::task::yield_now().await;
                assert_eq!(
                    Context::current().span().span_context().trace_id(),
                    expected
                );
                let mut trailers = http::HeaderMap::new();
                trailers.insert("grpc-status", "0".parse().unwrap());
                Ok::<_, Infallible>(Frame::<&[u8]>::trailers(trailers))
            });
            Ok::<_, Infallible>(Response::new(StreamBody::new(frames)))
        });
        let response = ServerLayer::new()
            .layer(server)
            .oneshot(request)
            .await
            .unwrap();
        assert!(!Context::current().has_active_span());
        response.into_body().collect().await.unwrap();
        assert!(!Context::current().has_active_span());
    };
    tokio::join!(
        call(TRACEPARENT),
        call("00-11111111111111111111111111111111-2222222222222222-01")
    );
}

#[tokio::test]
async fn filtered_client_span_propagates_the_active_parent() {
    let (traces, _guard) = capture_at(LevelFilter::WARN);
    let service = service_fn(|req: Request<()>| async move {
        Ok::<_, Infallible>(Response::new(Body::new(
            req.headers()["traceparent"].to_str().unwrap().to_owned(),
        )))
    });
    let response = test_client_layer()
        .layer(service)
        .oneshot(unknown_request())
        .instrument(tracing::warn_span!("parent"))
        .await
        .unwrap();
    let header = response.into_body().collect().await.unwrap().to_bytes();
    let spans = traces.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 1);
    let parent = &spans[0].span_context;
    assert_eq!(
        header,
        format!("00-{}-{}-01", parent.trace_id(), parent.span_id())
    );
}

#[tokio::test]
async fn remote_parent_and_tracestate_survive_a_nested_call() {
    let (exporter, _guard) = capture();
    let request = incoming(TRACEPARENT);
    let server = service_fn(|_| async {
        let client = service_fn(|req: Request<()>| async move {
            assert_eq!(req.headers()["tracestate"], "example=abc");
            assert!(
                req.headers()["traceparent"]
                    .to_str()
                    .unwrap()
                    .starts_with("00-4bf92f3577b34da6a3ce929d0e0e4736-")
            );
            Ok::<_, Infallible>(
                Response::builder()
                    .header("grpc-status", "0")
                    .body(Empty::<&[u8]>::new())
                    .unwrap(),
            )
        });
        test_client_layer()
            .layer(client)
            .oneshot(unknown_request())
            .await
    });
    ServerLayer::new()
        .layer(server)
        .oneshot(request)
        .await
        .unwrap();
    let spans = exporter.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[1].parent_span_id.to_string(), "00f067aa0ba902b7");
    assert_eq!(spans[0].parent_span_id, spans[1].span_context.span_id());
}
