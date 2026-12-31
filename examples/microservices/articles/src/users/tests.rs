use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{Router, http::StatusCode, routing::get};
use http::HeaderMap;
use opentelemetry::{
    global,
    trace::{SpanKind, Status, TraceContextExt as _, TracerProvider as _},
};
use opentelemetry_http::HeaderExtractor;
use opentelemetry_sdk::{
    propagation::TraceContextPropagator,
    trace::{InMemorySpanExporter, Sampler, SdkTracerProvider, SpanData},
};
use reqwest::Client;
use tokio::{
    net::TcpListener,
    time::{Instant, timeout},
};
use tracing::{Instrument as _, instrument::WithSubscriber as _};
use tracing_opentelemetry::OpenTelemetrySpanExt as _;
use tracing_subscriber::layer::SubscriberExt as _;

use super::{UsersClient, build_http_client};

fn only_client_span(spans: &[SpanData]) -> &SpanData {
    let mut clients = spans.iter().filter(|s| s.span_kind == SpanKind::Client);
    let client = clients.next().expect("missing client span");
    assert!(clients.next().is_none(), "unexpected extra client span");
    client
}

#[tokio::test(start_paused = true)]
async fn author_lookup_timeout_marks_the_client_span_as_failed() {
    // Keep the port open without sending a response.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let client = build_http_client(Client::builder().no_proxy().build().unwrap());
    let exporter = InMemorySpanExporter::default();
    let provider = SdkTracerProvider::builder()
        .with_simple_exporter(exporter.clone())
        .build();
    let subscriber = tracing_subscriber::registry()
        .with(tracing_opentelemetry::layer().with_tracer(provider.tracer("timeout-test")));

    let users = UsersClient::new(&url, client);
    let lookup = users.ensure_author_exists(1).with_subscriber(subscriber);
    let start = Instant::now();
    let result = timeout(Duration::from_secs(11), lookup)
        .await
        .expect("author lookup exceeded its deadline");
    assert_eq!(start.elapsed().as_secs(), 10);
    assert_eq!(result.unwrap_err().0, StatusCode::GATEWAY_TIMEOUT);

    let spans = exporter.get_finished_spans().unwrap();
    assert!(matches!(
        only_client_span(&spans).status,
        Status::Error { .. }
    ));
}

#[tokio::test]
async fn author_lookup_distinguishes_missing_users_from_failures() {
    let app = Router::new()
        .route("/users/0", get(|| async { StatusCode::OK }))
        .route("/users/1", get(|| async { StatusCode::NOT_FOUND }))
        .route("/users/2", get(|| async { StatusCode::FORBIDDEN }))
        .route(
            "/users/3",
            get(|| async { StatusCode::SERVICE_UNAVAILABLE }),
        )
        .route("/users/4", get(|| async { StatusCode::GATEWAY_TIMEOUT }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = Client::builder().no_proxy().build().unwrap().into();
    let users = UsersClient::new(&url, client);
    let lookup = |id| users.ensure_author_exists(id);

    assert_eq!(lookup(0).await, Ok(()));
    assert_eq!(
        lookup(1).await,
        Err((StatusCode::NOT_FOUND, "Author with id 1 not found".into()))
    );
    let unavailable = Err((StatusCode::BAD_GATEWAY, "Failed to verify author".into()));
    assert_eq!(lookup(2).await, unavailable);
    assert_eq!(lookup(3).await, unavailable);
    assert_eq!(lookup(4).await, unavailable);
    assert_eq!(
        UsersClient::new("bad-url", users.client)
            .ensure_author_exists(1)
            .await,
        Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to verify author".into()
        ))
    );
    server.abort();
}

#[tokio::test(flavor = "current_thread")]
async fn propagation_is_omitted_without_context_or_when_disabled() {
    global::set_text_map_propagator(TraceContextPropagator::new());
    let app = Router::new().route("/", get(|headers: HeaderMap| async move { headers }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = build_http_client(Client::builder().no_proxy().build().unwrap());

    let response = client
        .get(format!("http://{address}/"))
        .send()
        .with_subscriber(tracing::subscriber::NoSubscriber::default())
        .await
        .unwrap();
    assert!(!response.headers().contains_key("traceparent"));
    assert!(!response.headers().contains_key("tracestate"));

    let provider = SdkTracerProvider::builder().build();
    let subscriber = tracing_subscriber::registry().with(
        tracing_opentelemetry::layer().with_tracer(provider.tracer("disabled-propagation-test")),
    );
    async {
        let parent = tracing::info_span!("parent");
        assert!(parent.context().span().span_context().is_valid());
        let response = client
            .get(format!("http://{address}/"))
            .with_extension(reqwest_tracing::DisableOtelPropagation)
            .send()
            .instrument(parent)
            .await
            .unwrap();
        assert!(!response.headers().contains_key("traceparent"));
        assert!(!response.headers().contains_key("tracestate"));
    }
    .with_subscriber(subscriber)
    .await;

    server.abort();
    provider.shutdown().unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn client_context_is_propagated_across_retries() {
    assert_client_context_is_propagated_across_retries(true).await;
}

#[tokio::test(flavor = "current_thread")]
async fn unsampled_client_context_is_propagated_across_retries() {
    assert_client_context_is_propagated_across_retries(false).await;
}

async fn assert_client_context_is_propagated_across_retries(sampled: bool) {
    global::set_text_map_propagator(TraceContextPropagator::new());
    let exporter = InMemorySpanExporter::default();
    let provider = SdkTracerProvider::builder()
        .with_sampler(Sampler::ParentBased(Box::new(Sampler::AlwaysOn)))
        .with_simple_exporter(exporter.clone())
        .build();
    let subscriber = tracing_subscriber::registry()
        .with(tracing_opentelemetry::layer().with_tracer(provider.tracer("http-client-test")));

    let received = Arc::new(Mutex::new(Vec::<HeaderMap>::new()));
    let captured = received.clone();
    let app = Router::new().route(
        "/users/1",
        get(move |headers: HeaderMap| {
            let captured = captured.clone();
            async move {
                let mut received = captured.lock().unwrap();
                received.push(headers);
                if received.len() == 1 {
                    StatusCode::SERVICE_UNAVAILABLE
                } else {
                    StatusCode::OK
                }
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let parent_span_context = async {
        let flags = if sampled { "01" } else { "00" };
        let parent_headers = HeaderMap::from_iter([
            (
                http::header::HeaderName::from_static("traceparent"),
                format!("00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-{flags}")
                    .parse()
                    .unwrap(),
            ),
            (
                http::header::HeaderName::from_static("tracestate"),
                "vendor=value".parse().unwrap(),
            ),
        ]);
        let parent_context = global::get_text_map_propagator(|propagator| {
            propagator.extract(&HeaderExtractor(&parent_headers))
        });
        let parent = tracing::info_span!("articles-request");
        parent.set_parent(parent_context).unwrap();
        let parent_span_context = parent.context().span().span_context().clone();
        assert_eq!(parent_span_context.is_sampled(), sampled);
        let client = build_http_client(Client::builder().no_proxy().build().unwrap());
        let users = UsersClient::new(&format!("http://{address}"), client);
        users
            .ensure_author_exists(1)
            .instrument(parent)
            .await
            .unwrap();
        parent_span_context
    }
    .with_subscriber(subscriber)
    .await;

    server.abort();
    provider.force_flush().unwrap();
    let spans = exporter.get_finished_spans().unwrap();
    assert_eq!(
        parent_span_context.trace_id().to_string(),
        "4bf92f3577b34da6a3ce929d0e0e4736"
    );

    let received = received.lock().unwrap();
    assert_eq!(received.len(), 2);
    let first_context = global::get_text_map_propagator(|propagator| {
        propagator.extract(&HeaderExtractor(&received[0]))
    });
    let first_span = first_context.span();
    let client_context = first_span.span_context();
    assert_ne!(client_context.span_id(), parent_span_context.span_id());
    for headers in received.iter() {
        let context = global::get_text_map_propagator(|propagator| {
            propagator.extract(&HeaderExtractor(headers))
        });
        let span = context.span();
        let propagated = span.span_context();
        assert!(propagated.is_valid());
        assert_eq!(propagated.trace_id(), parent_span_context.trace_id());
        assert_eq!(propagated.span_id(), client_context.span_id());
        assert_eq!(propagated.trace_flags(), parent_span_context.trace_flags());
        assert_eq!(propagated.is_sampled(), sampled);
        assert_eq!(propagated.trace_state().header(), "vendor=value");
        assert_eq!(headers["tracestate"], "vendor=value");
    }

    if sampled {
        let parent = spans.iter().find(|s| s.name == "articles-request").unwrap();
        assert_eq!(parent.span_context, parent_span_context);
        assert_eq!(parent.parent_span_id.to_string(), "00f067aa0ba902b7");
        let client = only_client_span(&spans);
        assert_eq!(client.parent_span_id, parent_span_context.span_id());
        assert_eq!(
            client.span_context.trace_id(),
            parent_span_context.trace_id()
        );
        assert_eq!(client.span_context.span_id(), client_context.span_id());
        let status = client
            .attributes
            .iter()
            .find(|attribute| attribute.key.as_str() == "http.response.status_code")
            .map(|attribute| &attribute.value);
        assert_eq!(status, Some(&opentelemetry::Value::String("200".into())));
    } else {
        assert!(spans.is_empty(), "Unsampled spans should not be exported");
    }
    provider.shutdown().unwrap();
}
