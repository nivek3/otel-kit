//! Error forwarding and client/server outcome classification.
use std::{convert::Infallible, time::Duration};

use http::{Request, Response};
use http_body::Frame;
use http_body_util::{BodyExt, Empty, StreamBody};
use opentelemetry::trace::Status;
use tonic::{Code, Request as RpcRequest, Status as RpcStatus, body::Body, client::Grpc};
use tonic_otel::ServerLayer;
use tower::{Layer, ServiceExt, service_fn};

pub mod common;
use common::{
    Codec, Metrics, attr, capture, metric_attr, path, request, test_client_layer, unknown_request,
};

#[tokio::test]
async fn proxy_errors_are_counted_even_when_decoding_stops_before_eof() {
    let (traces, _guard) = capture();
    let metrics = Metrics::default();
    let layer = test_client_layer().with_meter(&metrics.meter);
    for (chunks, expected) in [
        (vec![], Code::Unavailable),
        (vec!["proxy unavailable"], Code::Internal),
        (vec!["proxy", " unavailable"], Code::Internal),
    ] {
        let frames = chunks
            .into_iter()
            .map(|chunk| Ok::<_, RpcStatus>(Frame::data(chunk.into())));
        let mut body = Body::new(StreamBody::new(tokio_stream::iter(frames)));
        let mut client = Grpc::new(layer.layer(service_fn(move |_: Request<Body>| {
            let response = Response::builder()
                .status(503)
                .header("content-type", "text/plain")
                .body(std::mem::take(&mut body))
                .unwrap();
            std::future::ready(Ok::<_, Infallible>(response))
        })));
        client.ready().await.unwrap();
        let error = client
            .unary(
                request("Unary", String::new()),
                path("Unary"),
                Codec::default(),
            )
            .await
            .unwrap_err();
        // Tonic may reject the invalid payload before it maps the HTTP status.
        assert_eq!(error.code(), expected);
    }
    let spans = traces.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 3);
    for span in spans {
        assert_eq!(span.status, Status::error(""));
        assert_eq!(
            attr(&span, "rpc.status_code").as_deref(),
            Some("UNAVAILABLE")
        );
        assert_eq!(attr(&span, "error.type").as_deref(), Some("UNAVAILABLE"));
    }
    let point = metrics.single_point("rpc.client.call.duration", 3);
    for key in ["rpc.status_code", "error.type"] {
        assert_eq!(metric_attr(&point, key).as_deref(), Some("UNAVAILABLE"));
    }
}

#[tokio::test]
async fn client_http_fallback_defers_to_grpc_headers_and_trailers() {
    let (traces, _guard) = capture();
    for (status, expected) in [
        (400, "INTERNAL"),
        (401, "UNAUTHENTICATED"),
        (403, "PERMISSION_DENIED"),
        (404, "UNIMPLEMENTED"),
        (429, "UNAVAILABLE"),
        (502, "UNAVAILABLE"),
        (504, "UNAVAILABLE"),
        (500, "UNKNOWN"),
    ] {
        let service = service_fn(move |_| async move {
            Ok::<_, Infallible>(
                Response::builder()
                    .status(status)
                    .body(Body::empty())
                    .unwrap(),
            )
        });
        let response = test_client_layer()
            .layer(service)
            .oneshot(unknown_request())
            .await
            .unwrap();
        assert_eq!(response.status(), status);
        assert!(!response.headers().contains_key("grpc-status"));
        let spans = traces.get_finished_spans().unwrap();
        assert_eq!(
            attr(spans.last().unwrap(), "rpc.status_code").as_deref(),
            Some(expected)
        );
    }

    for (header, trailer, expected) in [
        (Some("5"), "7", "NOT_FOUND"),
        (None, "7", "PERMISSION_DENIED"),
        (None, "0", "OK"),
    ] {
        traces.reset();
        let service = service_fn(move |_| async move {
            let mut response = Response::builder().status(503);
            if let Some(code) = header {
                response = response.header("grpc-status", code);
            }
            let mut trailers = http::HeaderMap::new();
            trailers.insert("grpc-status", trailer.parse().unwrap());
            let frame = Frame::<&[u8]>::trailers(trailers);
            let frames = tokio_stream::once(Ok::<_, Infallible>(frame));
            Ok::<_, Infallible>(response.body(StreamBody::new(frames)).unwrap())
        });
        let response = test_client_layer()
            .layer(service)
            .oneshot(unknown_request())
            .await
            .unwrap();
        // A status in the initial headers finishes the span before any body poll.
        assert_eq!(
            traces.get_finished_spans().unwrap().len(),
            usize::from(header.is_some())
        );
        let body = response.into_body().collect().await.unwrap();
        assert_eq!(body.trailers().unwrap()["grpc-status"], trailer);
        let spans = traces.get_finished_spans().unwrap();
        assert_eq!(spans.len(), 1);
        assert_eq!(
            attr(&spans[0], "rpc.status_code").as_deref(),
            Some(expected)
        );
        assert_eq!(
            attr(&spans[0], "error.type").as_deref(),
            (expected != "OK").then_some(expected)
        );
    }
}

fn backoff_status() -> RpcStatus {
    let mut status =
        RpcStatus::with_details(Code::Unavailable, "private backoff", "details".into());
    status
        .metadata_mut()
        .insert("retry-after", "3".parse().unwrap());
    status.set_source(std::sync::Arc::new(tower::timeout::error::Elapsed::new()));
    status
}

fn assert_backoff(status: &RpcStatus) {
    assert_eq!(status.code(), Code::Unavailable);
    assert_eq!(status.message(), "private backoff");
    assert_eq!(status.details(), b"details");
    assert_eq!(status.metadata().get("retry-after").unwrap(), "3");
    assert!(
        std::error::Error::source(status)
            .unwrap()
            .is::<tower::timeout::error::Elapsed>()
    );
}

#[tokio::test]
async fn explicit_status_survives_nested_timeout_causes() {
    let (traces, _guard) = capture();
    let service = service_fn(|_| async { Err::<Response<Body>, _>(backoff_status()) });
    for traced in [
        test_client_layer().layer(service),
        ServerLayer::new().layer(service),
    ] {
        let error = traced.oneshot(unknown_request()).await.unwrap_err();
        assert_backoff(error.downcast_ref().unwrap());
    }

    let service = service_fn(|_| async {
        let frames = tokio_stream::once(Err::<Frame<&[u8]>, _>(backoff_status()));
        Ok::<_, Infallible>(Response::new(StreamBody::new(frames)))
    });
    for traced in [
        test_client_layer().layer(service),
        ServerLayer::new().layer(service),
    ] {
        let mut body = traced.oneshot(unknown_request()).await.unwrap().into_body();
        let error = body.frame().await.unwrap().unwrap_err();
        assert_backoff(error.downcast_ref().unwrap());
    }
    let spans = traces.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 4);
    for span in spans {
        assert_eq!(
            attr(&span, "rpc.status_code").as_deref(),
            Some("UNAVAILABLE")
        );
        assert_eq!(attr(&span, "error.type").as_deref(), Some("UNAVAILABLE"));
        assert!(!format!("{span:?}").contains("private backoff"));
    }
}

#[tokio::test]
async fn helper_preserves_status_details_and_retry_metadata() {
    let err = tonic_otel::with_timeout(Duration::from_secs(1), RpcRequest::new(()), |_| async {
        Err::<(), _>(backoff_status())
    })
    .await
    .unwrap_err();
    assert_backoff(&err);
}

#[tokio::test]
async fn typed_errors_use_the_same_status_rules_as_wire_responses() {
    let (traces, _guard) = capture();
    let metrics = Metrics::default();
    let service =
        service_fn(|_| async { Err::<Response<Body>, _>(RpcStatus::not_found("absent")) });
    let error = ServerLayer::new()
        .with_meter(&metrics.meter)
        .layer(service)
        .oneshot(unknown_request())
        .await
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<RpcStatus>().unwrap().code(),
        Code::NotFound
    );

    let service = service_fn(|_| async {
        let frames = tokio_stream::once(Err::<Frame<&[u8]>, _>(RpcStatus::cancelled("stopped")));
        Ok::<_, Infallible>(Response::new(StreamBody::new(frames)))
    });
    let mut body = test_client_layer()
        .with_meter(&metrics.meter)
        .layer(service)
        .oneshot(unknown_request())
        .await
        .unwrap()
        .into_body();
    let error = body.frame().await.unwrap().unwrap_err();
    assert_eq!(
        error.downcast_ref::<RpcStatus>().unwrap().code(),
        Code::Cancelled
    );
    let spans = traces.get_finished_spans().unwrap();
    let histograms = metrics.histograms();
    for (span, name, code, error) in [
        (&spans[0], "rpc.server.call.duration", "NOT_FOUND", None),
        (
            &spans[1],
            "rpc.client.call.duration",
            "CANCELLED",
            Some("CANCELLED"),
        ),
    ] {
        assert_eq!(attr(span, "rpc.status_code").as_deref(), Some(code));
        assert_eq!(attr(span, "error.type").as_deref(), error);
        assert_eq!(
            span.status,
            if error.is_some() {
                Status::error("")
            } else {
                Status::Unset
            }
        );
        let point = histograms[name].data_points().next().unwrap();
        assert_eq!(metric_attr(point, "rpc.status_code").as_deref(), Some(code));
        assert_eq!(metric_attr(point, "error.type").as_deref(), error);
    }
}

#[tokio::test(start_paused = true)]
async fn detached_rpc_finishes_once_after_the_caller_times_out() {
    let (traces, _guard) = capture();
    let metrics = Metrics::default();
    let layer = test_client_layer().with_meter(&metrics.meter);
    let outcomes = [
        (Code::Ok, "OK"),
        (Code::NotFound, "NOT_FOUND"),
        (Code::Unavailable, "UNAVAILABLE"),
    ];
    for (code, _) in outcomes {
        let service = service_fn(move |_: Request<Body>| async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            match code {
                Code::Ok => Ok(RpcStatus::ok("").into_http::<Body>()),
                Code::NotFound => Err(RpcStatus::not_found("absent")),
                Code::Unavailable => {
                    Ok(Response::builder().status(503).body(Body::empty()).unwrap())
                }
                _ => unreachable!(),
            }
        });
        let mut client = Grpc::new(layer.layer(service));
        let mut task = None;
        let result = tonic_otel::with_timeout(
            Duration::from_secs(1),
            request("Download", String::new()),
            |req| {
                let handle = task.insert(tokio::spawn(async move {
                    client.ready().await.unwrap();
                    let response = client
                        .server_streaming(req, path("Download"), Codec::default())
                        .await?;
                    response.into_inner().message().await
                }));
                async move { handle.await.unwrap() }
            },
        )
        .await;
        assert_eq!(result.unwrap_err().code(), Code::DeadlineExceeded);
        let completed = task.unwrap().await.unwrap();
        assert_eq!(completed.map_or_else(|err| err.code(), |_| Code::Ok), code);
    }
    let spans = traces.get_finished_spans().unwrap();
    assert_eq!(spans.len(), outcomes.len());
    for (span, (_, expected)) in spans.iter().zip(outcomes) {
        assert_eq!(
            span.attributes
                .iter()
                .filter(|kv| kv.key.as_str() == "rpc.status_code")
                .count(),
            1
        );
        assert_eq!(attr(span, "rpc.status_code").as_deref(), Some(expected));
        assert_eq!(
            attr(span, "error.type").as_deref(),
            (expected != "OK").then_some(expected)
        );
    }
    let histograms = metrics.histograms();
    let histogram = &histograms["rpc.client.call.duration"];
    assert_eq!(histogram.data_points().count(), outcomes.len());
    for point in histogram.data_points() {
        assert_eq!(point.count(), 1);
        assert!(matches!(
            (
                metric_attr(point, "rpc.status_code").as_deref(),
                metric_attr(point, "error.type").as_deref()
            ),
            (Some("OK"), None)
                | (Some("NOT_FOUND"), Some("NOT_FOUND"))
                | (Some("UNAVAILABLE"), Some("UNAVAILABLE"))
        ));
    }
}

#[tokio::test]
async fn unknown_methods_and_missing_or_invalid_status() {
    let (exporter, _guard) = capture();
    for status in [None, Some("99"), Some("bad")] {
        let service = service_fn(move |_| async move {
            let mut response = Response::builder();
            if let Some(status) = status {
                response = response.header("grpc-status", status);
            }
            Ok::<_, Infallible>(response.body(Empty::<&[u8]>::new()).unwrap())
        });
        let response = ServerLayer::new()
            .layer(service)
            .oneshot(unknown_request())
            .await
            .unwrap();
        let spans = exporter.get_finished_spans().unwrap();
        let span = spans.last().unwrap();
        assert_eq!(span.name, "grpc");
        assert_eq!(attr(span, "rpc.method").as_deref(), Some("_OTHER"));
        assert!(!format!("{span:?}").contains("secret"));
        assert_eq!(span.status, Status::error(""));
        assert_eq!(
            attr(span, "rpc.status_code"),
            status.map(|_| "UNKNOWN".to_owned())
        );
        assert_eq!(
            attr(span, "error.type").as_deref(),
            Some(if status.is_some() {
                "UNKNOWN"
            } else {
                "missing_grpc_status"
            })
        );
        drop(response);
    }
    assert_eq!(exporter.get_finished_spans().unwrap().len(), 3);
}

#[tokio::test]
async fn service_and_body_errors_are_forwarded_without_recording_messages() {
    let (exporter, _guard) = capture();
    let service = service_fn(|_| async {
        Err::<Response<Empty<&[u8]>>, _>(std::io::Error::other("secret service failure"))
    });
    let error = test_client_layer()
        .layer(service)
        .oneshot(unknown_request())
        .await
        .unwrap_err();
    assert!(error.is::<std::io::Error>());
    assert_eq!(error.to_string(), "secret service failure");

    let service = service_fn(|_| async {
        let frames = tokio_stream::once(Err::<Frame<&[u8]>, _>("secret body failure"));
        Ok::<_, Infallible>(Response::new(StreamBody::new(frames)))
    });
    let mut body = test_client_layer()
        .layer(service)
        .oneshot(unknown_request())
        .await
        .unwrap()
        .into_body();
    assert_eq!(
        body.frame().await.unwrap().unwrap_err().to_string(),
        "secret body failure"
    );
    let spans = exporter.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 2);
    for (span, kind) in spans.iter().zip(["service_error", "body_error"]) {
        assert_eq!(span.status, Status::error(""));
        assert_eq!(attr(span, "error.type").as_deref(), Some(kind));
        assert_eq!(attr(span, "rpc.status_code"), None);
        assert!(!format!("{span:?}").contains("secret"));
    }
}
