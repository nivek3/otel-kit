//! Span ownership, cancellation and duration recording across futures and bodies.
use std::convert::Infallible;

use http::{Request, Response};
use http_body::Frame;
use http_body_util::{BodyExt, StreamBody};
use tokio_stream::StreamExt;
use tonic::{Code, Status as RpcStatus, body::Body};
use tonic_otel::{ResponseBody, ServerLayer};
use tower::{Layer, Service, ServiceExt, service_fn};
use tracing_subscriber::layer::SubscriberExt;

pub mod common;
use common::{
    Metrics, assert_dropped_server_call, attr, capture, metric_attr, stalled_response,
    test_client_layer, unknown_request,
};

#[tokio::test]
async fn default_body_is_empty_for_trailers_only_errors() {
    use http_body::Body as _;

    let response = RpcStatus::deadline_exceeded("expired").into_http::<ResponseBody<Body>>();
    assert_eq!(response.headers()["grpc-status"], "4");
    let mut body = response.into_body();
    assert!(body.is_end_stream());
    assert_eq!(body.size_hint().exact(), Some(0));
    assert!(body.frame().await.is_none());
}

#[tokio::test]
async fn response_future_reenters_the_span_and_releases_it_on_completion() {
    let (exporter, _guard) = capture();
    let mut service = test_client_layer().layer(service_fn(|_| async {
        let id = tracing::Span::current().id().unwrap();
        tokio::task::yield_now().await;
        assert_eq!(tracing::Span::current().id(), Some(id));
        Ok::<_, Infallible>(RpcStatus::ok("").into_http::<Body>())
    }));
    let mut future = Box::pin(service.ready().await.unwrap().call(unknown_request()));
    let response = future.as_mut().await.unwrap();

    // A trailers-only response must close the span even if the future is retained.
    let spans = exporter.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 1);
    assert_eq!(attr(&spans[0], "rpc.status_code").as_deref(), Some("OK"));
    drop((future, response));
}

#[tokio::test]
async fn response_body_finishes_the_same_span_once_while_the_future_is_retained() {
    let (exporter, _guard) = capture();
    let metrics = Metrics::default();
    let mut service = test_client_layer()
        .with_meter(&metrics.meter)
        .layer(service_fn(|_: Request<Body>| async {
            let id = tracing::Span::current().id().unwrap();
            let mut trailers = http::HeaderMap::new();
            trailers.insert("grpc-status", "0".parse().unwrap());
            let frames = tokio_stream::iter([
                Ok::<_, Infallible>(Frame::data(b"hello".as_slice())),
                Ok(Frame::trailers(trailers)),
            ])
            .map(move |frame| {
                assert_eq!(tracing::Span::current().id().as_ref(), Some(&id));
                frame
            });
            Ok::<_, Infallible>(Response::new(StreamBody::new(frames)))
        }));
    let request = Request::new(Body::new("request".to_owned()));
    let mut future = Box::pin(service.ready().await.unwrap().call(request));
    let mut body = future.as_mut().await.unwrap().into_body();
    assert!(body.frame().await.unwrap().unwrap().is_data());
    assert!(exporter.get_finished_spans().unwrap().is_empty());
    assert!(metrics.histograms().is_empty());

    assert!(body.frame().await.unwrap().unwrap().is_trailers());
    let spans = exporter.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 1);
    assert_eq!(attr(&spans[0], "rpc.status_code").as_deref(), Some("OK"));
    metrics.single_point("rpc.client.call.duration", 1);
    assert!(body.frame().await.is_none());
    drop((body, future));
    metrics.single_point("rpc.client.call.duration", 1);
}

#[tokio::test]
async fn final_data_without_trailers_records_missing_status_once() {
    let (traces, _guard) = capture();
    let metrics = Metrics::default();
    let mut service = test_client_layer()
        .with_meter(&metrics.meter)
        .layer(service_fn(|_| async {
            Ok::<_, Infallible>(Response::new(String::from("last")))
        }));
    let mut future = Box::pin(service.ready().await.unwrap().call(unknown_request()));
    let mut body = future.as_mut().await.unwrap().into_body();
    assert!(traces.get_finished_spans().unwrap().is_empty());

    // The last data frame signals EOS. The decoder may never poll for None.
    let frame = body.frame().await.unwrap().unwrap();
    assert_eq!(frame.into_data().unwrap(), "last");
    let spans = traces.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 1);
    assert_eq!(
        attr(&spans[0], "error.type").as_deref(),
        Some("missing_grpc_status")
    );
    drop((body, future));
    let point = metrics.single_point("rpc.client.call.duration", 1);
    assert_eq!(
        metric_attr(&point, "error.type").as_deref(),
        Some("missing_grpc_status")
    );
    assert_eq!(metric_attr(&point, "rpc.status_code"), None);
}

#[tokio::test]
async fn failed_service_closes_the_span_before_the_future_is_dropped() {
    let (exporter, _guard) = capture();
    let mut service = ServerLayer::new().layer(service_fn(|_| async {
        Err::<Response<Body>, _>(RpcStatus::internal("failed"))
    }));
    let mut future = Box::pin(service.ready().await.unwrap().call(unknown_request()));
    let error = future.as_mut().await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<RpcStatus>().unwrap().code(),
        Code::Internal
    );
    let spans = exporter.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 1);
    assert_eq!(attr(&spans[0], "error.type").as_deref(), Some("INTERNAL"));
    drop(future);
}

#[tokio::test]
async fn dropping_before_headers_or_trailers_records_one_unclassified_call() {
    for send_headers in [false, true] {
        let (exporter, _guard) = capture();
        let metrics = Metrics::default();
        let mut service = ServerLayer::new()
            .with_meter(&metrics.meter)
            .layer(service_fn(move |_| stalled_response(send_headers)));
        let mut future = Box::pin(service.ready().await.unwrap().call(unknown_request()));
        assert!(exporter.get_finished_spans().unwrap().is_empty());
        if send_headers {
            let response = future.as_mut().await.unwrap();
            assert!(exporter.get_finished_spans().unwrap().is_empty());
            drop(response);
            assert_dropped_server_call(&exporter.get_finished_spans().unwrap(), &metrics);
        }
        drop(future);
        assert_dropped_server_call(&exporter.get_finished_spans().unwrap(), &metrics);
    }
}

#[tokio::test]
async fn metrics_follow_stream_lifetime_without_a_subscriber() {
    let metrics = Metrics::default();
    let layer = ServerLayer::new().with_meter(&metrics.meter);
    let service = layer.layer(service_fn(|_| async {
        let mut trailers = http::HeaderMap::new();
        trailers.insert("grpc-status", "13".parse().unwrap());
        let frames = tokio_stream::iter([
            Ok::<_, Infallible>(Frame::data(b"one".as_slice())),
            Ok(Frame::trailers(trailers)),
        ]);
        Ok::<_, Infallible>(Response::new(StreamBody::new(frames)))
    }));
    let mut body = service
        .clone()
        .oneshot(unknown_request())
        .await
        .unwrap()
        .into_body();
    body.frame().await.unwrap().unwrap();
    assert!(metrics.histograms().is_empty());
    let trailers = body
        .frame()
        .await
        .unwrap()
        .unwrap()
        .into_trailers()
        .unwrap();
    assert_eq!(trailers["grpc-status"], "13");
    assert!(body.frame().await.is_none());
    drop(body);
    drop(service.oneshot(unknown_request()).await.unwrap());
    let histograms = metrics.histograms();
    let histogram = &histograms["rpc.server.call.duration"];
    assert_eq!(histogram.data_points().count(), 2);
    for point in histogram.data_points() {
        assert_eq!(point.count(), 1);
        let attr = |name| metric_attr(point, name);
        assert_eq!(attr("rpc.method").as_deref(), Some("_OTHER"));
        match attr("rpc.status_code").as_deref() {
            Some("INTERNAL") => assert_eq!(attr("error.type").as_deref(), Some("INTERNAL")),
            None => assert_eq!(attr("error.type"), None),
            other => panic!("unexpected status: {other:?}"),
        }
    }
}

#[tokio::test]
async fn duration_is_recorded_before_span_close() {
    struct CheckClose(Metrics);
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for CheckClose {
        fn on_close(&self, _: tracing::span::Id, _: tracing_subscriber::layer::Context<S>) {
            // A synchronous exporter can block here. The observation must already exist.
            assert!(self.0.histograms().contains_key("rpc.server.call.duration"));
        }
    }
    let metrics = Metrics::default();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::registry().with(CheckClose(metrics.clone())),
    );
    let service = service_fn(|_| async {
        Ok::<_, Infallible>(RpcStatus::internal("failed").into_http::<Body>())
    });
    ServerLayer::new()
        .with_meter(&metrics.meter)
        .layer(service)
        .oneshot(unknown_request())
        .await
        .unwrap();
}

#[tokio::test]
async fn request_body_enters_the_client_span_only_until_response_trailers() {
    let (exporter, _guard) = capture();
    let (tx, rx) = std::sync::mpsc::channel();
    let frames = tokio_stream::iter(0..3).map(move |_| {
        tx.send(tracing::Span::current().id()).unwrap();
        Ok::<_, RpcStatus>(Frame::data("item".into()))
    });
    let mut retained = None;
    let mut service = test_client_layer().layer(service_fn(|request: Request<Body>| {
        retained = Some((request.into_body(), tracing::Span::current().id().unwrap()));
        let mut trailers = http::HeaderMap::new();
        trailers.insert("grpc-status", "0".parse().unwrap());
        let frames = tokio_stream::once(Ok::<_, Infallible>(Frame::<&[u8]>::trailers(trailers)));
        std::future::ready(Ok::<_, Infallible>(Response::new(StreamBody::new(frames))))
    }));
    let request = Request::new(Body::new(StreamBody::new(frames)));
    let mut future = Box::pin(service.ready().await.unwrap().call(request));
    let (mut request, id) = retained.unwrap();

    // Poll outside the service so only the request body can enter the span.
    request.frame().await.unwrap().unwrap();
    assert_eq!(rx.try_recv().unwrap(), Some(id.clone()));
    let mut response = future.as_mut().await.unwrap().into_body();
    request.frame().await.unwrap().unwrap();
    assert_eq!(rx.try_recv().unwrap(), Some(id));
    assert!(exporter.get_finished_spans().unwrap().is_empty());

    assert!(response.frame().await.unwrap().unwrap().is_trailers());
    assert_eq!(exporter.get_finished_spans().unwrap().len(), 1);
    request.frame().await.unwrap().unwrap();
    assert_eq!(rx.try_recv().unwrap(), None);
    drop((request, response, future));
    assert_eq!(exporter.get_finished_spans().unwrap().len(), 1);
}

fn late_request_body() -> Body {
    let frames = tokio_stream::once(()).map(|()| {
        assert!(tracing::Span::current().id().is_none());
        Ok::<_, RpcStatus>(Frame::data("late".into()))
    });
    Body::new(StreamBody::new(frames))
}

#[tokio::test]
async fn cancelling_before_or_after_headers_detaches_the_retained_request_body() {
    let (exporter, _guard) = capture();
    for send_headers in [false, true] {
        let mut retained = None;
        let mut service = test_client_layer().layer(service_fn(|request: Request<Body>| {
            retained = Some(request.into_body());
            stalled_response(send_headers)
        }));
        let request = Request::new(late_request_body());
        let mut future = Box::pin(service.ready().await.unwrap().call(request));
        let mut request = retained.unwrap();
        if send_headers {
            drop(future.as_mut().await.unwrap());
        } else {
            drop(future);
        }
        let spans = exporter.get_finished_spans().unwrap();
        assert_eq!(spans.len(), 1);
        assert_eq!(attr(&spans[0], "rpc.status_code"), None);
        let frame = request.frame().await.unwrap().unwrap();
        assert_eq!(frame.into_data().unwrap(), "late");
        exporter.reset();
    }
}

#[tokio::test]
async fn service_and_body_errors_release_the_span_with_both_sides_retained() {
    let (exporter, _guard) = capture();
    for after_headers in [false, true] {
        let metrics = Metrics::default();
        let mut retained = None;
        let mut service = test_client_layer()
            .with_meter(&metrics.meter)
            .layer(service_fn(|request: Request<Body>| {
                retained = Some(request.into_body());
                async move {
                    let error = RpcStatus::unavailable("offline");
                    if !after_headers {
                        return Err(error);
                    }
                    let frames = tokio_stream::once(Err::<Frame<&[u8]>, _>(error));
                    Ok(Response::new(StreamBody::new(frames)))
                }
            }));
        let request = Request::new(late_request_body());
        let mut future = Box::pin(service.ready().await.unwrap().call(request));
        let (body, error) = match future.as_mut().await {
            Ok(response) => {
                let mut body = response.into_body();
                let error = body.frame().await.unwrap().unwrap_err();
                (Some(body), error)
            }
            Err(error) => (None, error),
        };
        assert_eq!(body.is_some(), after_headers);
        assert_eq!(
            error.downcast_ref::<RpcStatus>().unwrap().code(),
            Code::Unavailable
        );
        let spans = exporter.get_finished_spans().unwrap();
        assert_eq!(spans.len(), 1);
        assert_eq!(
            attr(&spans[0], "rpc.status_code").as_deref(),
            Some("UNAVAILABLE")
        );
        let mut request = retained.unwrap();
        assert!(request.frame().await.unwrap().unwrap().is_data());
        drop((request, body, future));
        assert_eq!(exporter.get_finished_spans().unwrap().len(), 1);
        let point = metrics.single_point("rpc.client.call.duration", 1);
        assert_eq!(
            metric_attr(&point, "error.type").as_deref(),
            Some("UNAVAILABLE")
        );
        exporter.reset();
    }
}

#[tokio::test]
async fn retained_request_body_does_not_keep_the_client_span_open() {
    use http_body::Body as _;
    let (exporter, _guard) = capture();
    let mut retained = None;
    let response = test_client_layer()
        .layer(service_fn(|request: Request<Body>| {
            retained = Some(request.into_body());
            std::future::ready(Ok::<_, Infallible>(
                RpcStatus::cancelled("stop").into_http::<Body>(),
            ))
        }))
        .oneshot(Request::new(Body::new("abc".to_owned())))
        .await
        .unwrap();
    assert_eq!(response.headers()["grpc-status"], "1");
    let mut request_body = retained.unwrap();
    assert_eq!(request_body.size_hint().exact(), Some(3));
    let spans = exporter.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 1);
    assert_eq!(
        attr(&spans[0], "rpc.status_code").as_deref(),
        Some("CANCELLED")
    );
    assert_eq!(attr(&spans[0], "error.type").as_deref(), Some("CANCELLED"));
    let frame = request_body.frame().await.unwrap().unwrap();
    assert_eq!(frame.into_data().unwrap(), "abc");
    assert!(request_body.is_end_stream());
}
