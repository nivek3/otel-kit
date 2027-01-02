//! Local deadlines, Tower timeouts and gRPC status propagation.
use std::{convert::Infallible, error::Error as _, time::Duration};

use http::{Request, Response};
use http_body::Frame;
use http_body_util::StreamBody;
use opentelemetry::trace::Status;
use opentelemetry_sdk::{metrics::data::Histogram, trace::SpanData};
use tokio::net::TcpListener;
use tokio_stream::{StreamExt, wrappers::TcpListenerStream};
use tonic::{
    Code, Request as RpcRequest, Response as RpcResponse, Status as RpcStatus,
    body::Body,
    client::Grpc,
    transport::{Endpoint, Server},
};
use tonic_otel::{ClientLayer, ServerLayer};
use tower::{
    Layer, ServiceBuilder, ServiceExt,
    buffer::error::ServiceError,
    service_fn,
    timeout::{TimeoutLayer, error::Elapsed},
};
use tower_http::timeout::ResponseBodyTimeoutLayer;

pub mod common;
use common::{
    Codec, Metrics, assert_dropped_server_call, attr, capture, metric_attr, path, request,
    span_pair, stalled_response, test_client_layer, unknown_request,
};

#[tokio::test]
async fn transport_timeout_is_forwarded_and_recorded_as_deadline() {
    let (exporter, _guard) = capture();
    let service = service_fn(|_| async { Err::<Response<Body>, _>(tonic::TimeoutExpired(())) });
    let error = test_client_layer()
        .layer(service)
        .oneshot(unknown_request())
        .await
        .unwrap_err();
    let status = error.downcast_ref::<RpcStatus>().unwrap();
    assert_eq!(status.code(), Code::DeadlineExceeded);
    assert!(status.source().unwrap().is::<tonic::TimeoutExpired>());
    let spans = exporter.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 1);
    assert_deadline_span(&spans[0]);
}

#[tokio::test(start_paused = true)]
async fn in_process_server_ignores_the_client_deadline() {
    let (traces, _guard) = capture();
    let metrics = Metrics::default();
    let server = ServerLayer::new()
        .with_meter(&metrics.meter)
        .layer(service_fn(|req: Request<Body>| {
            assert!(req.headers().contains_key("grpc-timeout"));
            stalled_response(false)
        }));
    // Without a transport or client layer, request extensions reach the server.
    let mut client = Grpc::new(server);
    client.ready().await.unwrap();
    let error = tonic_otel::with_timeout(
        Duration::from_secs(1),
        request("Unary", String::new()),
        |req| client.unary(req, path("Unary"), Codec::default()),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code(), Code::DeadlineExceeded);

    assert_dropped_server_call(&traces.get_finished_spans().unwrap(), &metrics);
}

#[tokio::test(start_paused = true)]
async fn client_deadline_takes_precedence_over_pending_http_fallback() {
    let (traces, _guard) = capture();
    let metrics = Metrics::default();
    let service = service_fn(|_: Request<Body>| async {
        let mut response = stalled_response(true).await?;
        *response.status_mut() = http::StatusCode::SERVICE_UNAVAILABLE;
        Ok::<_, Infallible>(response)
    });
    let mut client = Grpc::new(
        test_client_layer()
            .with_meter(&metrics.meter)
            .layer(service),
    );
    client.ready().await.unwrap();
    let error = tonic_otel::with_timeout(
        Duration::from_secs(1),
        request("Unary", String::new()),
        |req| client.unary(req, path("Unary"), Codec::default()),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code(), Code::DeadlineExceeded);

    assert_client_deadline(&traces.get_finished_spans().unwrap(), &metrics);
}

#[tokio::test(start_paused = true)]
async fn client_deadline_covers_headers_and_body_but_not_early_drop() {
    let (traces, _guard) = capture();
    let metrics = Metrics::default();
    let layer = test_client_layer().with_meter(&metrics.meter);

    for send_headers in [false, true] {
        let service = service_fn(move |req: Request<Body>| async move {
            assert!(req.headers().contains_key("grpc-timeout"));
            stalled_response(send_headers).await
        });
        let mut client = Grpc::new(layer.layer(service));
        client.ready().await.unwrap();
        let err = tonic_otel::with_timeout(
            Duration::from_secs(5),
            request("Unary", "test".to_owned()),
            |req| client.unary(req, path("Unary"), Codec::default()),
        )
        .await
        .unwrap_err();
        assert_eq!(err.code(), Code::DeadlineExceeded);
    }
    let spans = traces.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 2);
    for span in &spans {
        assert_deadline_span(span);
    }

    let service =
        service_fn(|_: Request<Body>| std::future::pending::<Result<Response<Body>, Infallible>>());
    let mut client = Grpc::new(layer.layer(service));
    client.ready().await.unwrap();
    let call = tonic_otel::with_timeout(
        Duration::from_secs(5),
        request("Unary", "test".to_owned()),
        |req| client.unary(req, path("Unary"), Codec::default()),
    );
    assert!(
        tokio::time::timeout(Duration::from_secs(1), call)
            .await
            .is_err()
    );
    let spans = traces.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 3);
    assert_eq!(spans[2].status, Status::Unset);
    assert_eq!(attr(&spans[2], "rpc.status_code"), None);
    assert_eq!(attr(&spans[2], "error.type"), None);

    let histograms = metrics.histograms();
    let histogram = &histograms["rpc.client.call.duration"];
    assert_eq!(histogram.data_points().count(), 2);
    for point in histogram.data_points() {
        let attr = |name| metric_attr(point, name);
        let expected = match point.count() {
            2 => Some("DEADLINE_EXCEEDED"),
            1 => None,
            count => panic!("unexpected observation count {count}"),
        };
        assert_eq!(attr("rpc.status_code").as_deref(), expected);
        assert_eq!(attr("error.type").as_deref(), expected);
    }
}

#[tokio::test]
async fn timeout_helper_preserves_peer_cancellation() {
    for (error, expected) in [
        (RpcStatus::cancelled("Timeout expired"), Code::Cancelled),
        (
            RpcStatus::from_error(Box::new(tonic::TimeoutExpired(()))),
            Code::DeadlineExceeded,
        ),
    ] {
        let result = tonic_otel::with_timeout(
            Duration::from_secs(1),
            RpcRequest::new(()),
            |_| async move { Err::<(), _>(error) },
        )
        .await;
        assert_eq!(result.unwrap_err().code(), expected);
    }
}

#[tokio::test]
async fn unencodable_budget_does_not_start_the_rpc_or_panic() {
    for timeout in [
        Duration::from_secs(99_999_999 * 3600) + Duration::from_nanos(1),
        Duration::from_secs(100_000_000 * 3600),
        Duration::MAX,
    ] {
        let err = tonic_otel::with_timeout::<_, (), _>(timeout, RpcRequest::new(()), |_| async {
            panic!("must validate the timeout before calling the service")
        })
        .await
        .unwrap_err();
        assert_eq!(err.code(), Code::InvalidArgument);
    }
    tonic_otel::with_timeout(
        Duration::from_secs(99_999_999 * 3600),
        RpcRequest::new(()),
        |req| async move {
            assert_eq!(req.metadata().get("grpc-timeout").unwrap(), "99999999H");
            Ok(())
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn typed_body_timeout_matches_the_call_result() {
    let (traces, _guard) = capture();
    let metrics = Metrics::default();
    let service = service_fn(|_: Request<Body>| async {
        let error = RpcStatus::from_error(Box::new(tonic::TimeoutExpired(())));
        let frames = tokio_stream::once(Err::<Frame<_>, _>(error));
        Ok::<_, Infallible>(Response::new(Body::new(StreamBody::new(frames))))
    });
    let mut client = Grpc::new(
        test_client_layer()
            .with_meter(&metrics.meter)
            .layer(service),
    );
    client.ready().await.unwrap();
    let err = tonic_otel::with_timeout(
        Duration::from_secs(1),
        request("Download", String::new()),
        |req| async move {
            let mut stream = client
                .server_streaming(req, path("Download"), Codec::default())
                .await?
                .into_inner();
            stream.message().await
        },
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), Code::DeadlineExceeded);
    assert_client_deadline(&traces.get_finished_spans().unwrap(), &metrics);
}

fn assert_deadline_metrics(histogram: &Histogram<f64>, calls: usize) {
    assert_eq!(histogram.data_points().count(), calls);
    for point in histogram.data_points() {
        assert_eq!(point.count(), 1);
        for key in ["error.type", "rpc.status_code"] {
            assert_eq!(
                metric_attr(point, key).as_deref(),
                Some("DEADLINE_EXCEEDED")
            );
        }
    }
}

#[tokio::test]
async fn tower_deadlines_reach_both_peers_before_and_after_headers() {
    let (traces, _guard) = capture();
    let metrics = Metrics::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint =
        Endpoint::from_shared(format!("http://{}", listener.local_addr().unwrap())).unwrap();

    let service = service_fn(|req: Request<Body>| async {
        if req.uri().path() == "/test.Echo/Unary" {
            std::future::pending::<()>().await;
        }
        let mut grpc = tonic::server::Grpc::new(Codec::default());
        let response = grpc
            .server_streaming(
                service_fn(|req: RpcRequest<String>| async move {
                    let messages =
                        tokio_stream::once(Ok(req.into_inner())).chain(tokio_stream::pending());
                    Ok(RpcResponse::new(messages))
                }),
                req,
            )
            .await;
        Ok::<_, Infallible>(response)
    });
    let limit = Duration::from_millis(100);
    let server = tokio::spawn(
        Server::builder()
            .layer(
                ServerLayer::new()
                    .with_methods(&["test.Echo/Unary", "test.Echo/Download"])
                    .with_meter(&metrics.meter),
            )
            .layer(TimeoutLayer::new(limit))
            .layer(ResponseBodyTimeoutLayer::new(limit))
            .serve_with_incoming(service, TcpListenerStream::new(listener)),
    );

    // Buffer and Timeout both expose tower::BoxError. Exercise the real
    // Tonic client bounds and give it a longer deadline than the server.
    let channel = ServiceBuilder::new()
        .layer(
            ClientLayer::from_uri(endpoint.uri())
                .unwrap()
                .with_meter(&metrics.meter),
        )
        .buffer(8)
        .timeout(Duration::from_secs(3))
        .service(endpoint.connect().await.unwrap());
    let mut client = Grpc::new(channel);
    client.ready().await.unwrap();
    let error = client
        .unary(
            request("Unary", String::new()),
            path("Unary"),
            Codec::default(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), Code::DeadlineExceeded);

    client.ready().await.unwrap();
    let mut stream = client
        .server_streaming(
            request("Download", "first".to_owned()),
            path("Download"),
            Codec::default(),
        )
        .await
        .unwrap()
        .into_inner();
    assert_eq!(stream.message().await.unwrap().as_deref(), Some("first"));
    let error = tokio::time::timeout(Duration::from_secs(3), stream.message())
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code(), Code::DeadlineExceeded);
    server.abort();

    let spans = traces.get_finished_spans().unwrap();
    for method in ["Unary", "Download"] {
        let (client, server) = span_pair(&spans, method, "DEADLINE_EXCEEDED");
        for span in [client, server] {
            assert_deadline_span(span);
        }
    }
    let histograms = metrics.histograms();
    for name in ["rpc.client.call.duration", "rpc.server.call.duration"] {
        assert_deadline_metrics(&histograms[name], 2);
    }
}

#[tokio::test(start_paused = true)]
async fn buffered_client_timeout_preserves_elapsed() {
    let (traces, _guard) = capture();
    let metrics = Metrics::default();
    let service = ServiceBuilder::new()
        .layer(test_client_layer().with_meter(&metrics.meter))
        .buffer(4)
        .timeout(Duration::from_secs(1))
        .service_fn(|_: Request<Body>| stalled_response(false));
    let mut client = Grpc::new(service);
    client.ready().await.unwrap();
    let error = client
        .unary(
            request("Unary", String::new()),
            path("Unary"),
            Codec::default(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), Code::DeadlineExceeded);
    // Buffer forwards a call future's error directly.
    assert!(error.source().unwrap().is::<Elapsed>());
    assert_client_deadline(&traces.get_finished_spans().unwrap(), &metrics);
}

#[tokio::test]
async fn buffered_client_finds_timeout_in_readiness_error_chain() {
    use std::task::{Context, Poll};

    // The buffer accepts a request before its worker checks inner readiness.
    // This path wraps the error in ServiceError rather than forwarding it.
    struct FailReady;

    impl tower::Service<Request<()>> for FailReady {
        type Response = Response<Body>;
        type Error = Elapsed;
        type Future = std::future::Ready<Result<Self::Response, Self::Error>>;

        fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
            Poll::Ready(Err(Elapsed::new()))
        }

        fn call(&mut self, _: Request<()>) -> Self::Future {
            panic!("the inner service never became ready")
        }
    }

    let (traces, _guard) = capture();
    let metrics = Metrics::default();
    let error = ServiceBuilder::new()
        .layer(test_client_layer().with_meter(&metrics.meter))
        .buffer(4)
        .service(FailReady)
        .oneshot(unknown_request())
        .await
        .unwrap_err();
    let status = error.downcast_ref::<RpcStatus>().unwrap();
    assert_eq!(status.code(), Code::DeadlineExceeded);
    let source = status.source().unwrap();
    assert!(source.is::<ServiceError>());
    assert!(source.source().unwrap().is::<Elapsed>());
    assert_client_deadline(&traces.get_finished_spans().unwrap(), &metrics);
}

fn assert_deadline_span(span: &SpanData) {
    assert_eq!(span.status, Status::error(""));
    for key in ["rpc.status_code", "error.type"] {
        assert_eq!(attr(span, key).as_deref(), Some("DEADLINE_EXCEEDED"));
    }
}

fn assert_client_deadline(spans: &[SpanData], metrics: &Metrics) {
    assert_eq!(spans.len(), 1);
    assert_deadline_span(&spans[0]);
    assert_deadline_metrics(&metrics.histograms()["rpc.client.call.duration"], 1);
}

#[tokio::test(start_paused = true)]
async fn client_tower_timeouts_return_deadline_without_a_helper() {
    let (traces, _guard) = capture();
    for send_headers in [false, true] {
        let limit = Duration::from_secs(1);
        let service = ServiceBuilder::new()
            .layer(test_client_layer())
            .timeout(limit)
            .layer(ResponseBodyTimeoutLayer::new(limit))
            .service_fn(move |_: Request<Body>| stalled_response(send_headers));
        let mut client = Grpc::new(service);
        client.ready().await.unwrap();
        let error = client
            .unary(
                request("Unary", String::new()),
                path("Unary"),
                Codec::default(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), Code::DeadlineExceeded);
        assert!(error.source().is_some());
    }
    let spans = traces.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 2);
    for span in &spans {
        assert_deadline_span(span);
    }
}
