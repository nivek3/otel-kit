//! Layer configuration, connection attributes and real Tonic round trips.
use std::{collections::HashMap, convert::Infallible, time::Duration};

use http::{Request, Response};
use opentelemetry::trace::{SpanKind, Status};
use opentelemetry_sdk::trace::SpanData;
use tokio::net::TcpListener;
use tokio_stream::{StreamExt, wrappers::TcpListenerStream};
use tonic::{
    Code, Request as RpcRequest, Response as RpcResponse, Status as RpcStatus, Streaming,
    body::Body,
    client::Grpc,
    transport::{Endpoint, Server},
};
use tonic_otel::{ClientLayer, ServerLayer};
use tower::{Layer, ServiceBuilder, ServiceExt, service_fn};
use tracing::Instrument;

pub mod common;
use common::{Codec, Metrics, attr, capture, metric_attr, path, request, span_pair};

async fn echo(request: Request<Body>) -> Result<Response<Body>, Infallible> {
    let mut grpc = tonic::server::Grpc::new(Codec::default());
    let response = match request.uri().path() {
        "/test.Echo/Unary" => {
            grpc.unary(
                service_fn(|req: RpcRequest<String>| async move {
                    let _handler = tracing::info_span!("handler").entered();
                    if req.get_ref() == "missing" {
                        return Err(RpcStatus::not_found("private error text"));
                    }
                    Ok(RpcResponse::new(req.into_inner()))
                }),
                request,
            )
            .await
        }
        "/test.Echo/Upload" => {
            grpc.client_streaming(
                service_fn(|req: RpcRequest<Streaming<String>>| async move {
                    let mut messages = req.into_inner();
                    let mut result = String::new();
                    while let Some(message) = messages.message().await? {
                        result.push_str(&message);
                    }
                    Ok(RpcResponse::new(result))
                }),
                request,
            )
            .await
        }
        "/test.Echo/Download" => {
            grpc.server_streaming(
                service_fn(|req: RpcRequest<String>| async move {
                    Ok(RpcResponse::new(tokio_stream::iter([
                        Ok(req.into_inner()),
                        Err(RpcStatus::internal("private error text")),
                    ])))
                }),
                request,
            )
            .await
        }
        "/test.Echo/Chat" => {
            grpc.streaming(
                service_fn(|req: RpcRequest<Streaming<String>>| async move {
                    Ok(RpcResponse::new(req.into_inner().map(|message| {
                        let _item = tracing::info_span!("response_item").entered();
                        message
                    })))
                }),
                request,
            )
            .await
        }
        _ => RpcStatus::unimplemented("unknown method").into_http(),
    };
    Ok(response)
}

#[tokio::test]
async fn tonic_round_trip() {
    tokio::time::timeout(Duration::from_secs(10), round_trip())
        .await
        .unwrap();
}

async fn round_trip() {
    let (exporter, _guard) = capture();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = Server::builder().layer(ServerLayer::new().with_methods(&[
        "test.Echo/Unary",
        "/test.Echo/Upload",
        "test.Echo/Download",
        "test.Echo/Chat",
    ]));
    let task = tokio::spawn(
        server.serve_with_incoming(service_fn(echo), TcpListenerStream::new(listener)),
    );
    let endpoint = Endpoint::from_shared(format!("http://{addr}")).unwrap();
    let channel = ServiceBuilder::new()
        .layer(ClientLayer::from_uri(endpoint.uri()).unwrap())
        .service(endpoint.connect().await.unwrap());
    let mut client = Grpc::new(channel);
    client.ready().await.unwrap();
    let reply = client
        .unary(
            request("Unary", "hello".to_owned()),
            path("Unary"),
            Codec::default(),
        )
        .instrument(tracing::info_span!("caller"))
        .await
        .unwrap();
    assert_eq!(reply.into_inner(), "hello");
    let spans = exporter.get_finished_spans().unwrap();
    let find = |name| spans.iter().find(|s| s.name == name).unwrap();
    let (outbound, inbound) = span_pair(&spans, "Unary", "OK");
    assert_eq!(
        outbound.parent_span_id,
        find("caller").span_context.span_id()
    );
    assert_eq!(
        find("handler").parent_span_id,
        inbound.span_context.span_id()
    );
    assert_eq!(
        attr(outbound, "server.address").as_deref(),
        Some("127.0.0.1")
    );
    assert_eq!(attr(outbound, "server.port"), Some(addr.port().to_string()));
    #[cfg(feature = "peer")]
    {
        assert_eq!(
            attr(inbound, "network.peer.address").as_deref(),
            Some("127.0.0.1")
        );
        let port = attr(inbound, "network.peer.port")
            .unwrap()
            .parse::<u16>()
            .unwrap();
        assert_ne!(port, 0);
        assert_ne!(port, addr.port());
    }
    assert_eq!(outbound.status, Status::Unset);
    assert_eq!(inbound.status, Status::Unset);

    client.ready().await.unwrap();
    let error = client
        .unary(
            request("Unary", "missing".to_owned()),
            path("Unary"),
            Codec::default(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), Code::NotFound);
    assert_eq!(error.message(), "private error text");
    let spans = exporter.get_finished_spans().unwrap();
    let (outbound, inbound) = span_pair(&spans, "Unary", "NOT_FOUND");
    assert_eq!(outbound.status, Status::error(""));
    assert_eq!(attr(outbound, "error.type").as_deref(), Some("NOT_FOUND"));
    assert_eq!(inbound.status, Status::Unset);
    assert_eq!(attr(inbound, "error.type"), None);
    assert!(!format!("{spans:?}").contains("private error text"));

    client.ready().await.unwrap();
    let messages = || {
        tokio_stream::iter(["one".to_owned(), "two".to_owned()]).map(|message| {
            let _item = tracing::info_span!("request_item").entered();
            message
        })
    };
    let reply = client
        .client_streaming(
            request("Upload", messages()),
            path("Upload"),
            Codec::default(),
        )
        .await
        .unwrap();
    assert_eq!(reply.into_inner(), "onetwo");
    let spans = exporter.get_finished_spans().unwrap();
    let (outbound, _) = span_pair(&spans, "Upload", "OK");
    assert_items(&spans, "request_item", outbound);
    exporter.reset();

    client.ready().await.unwrap();
    let mut stream = client
        .server_streaming(
            request("Download", "one".to_owned()),
            path("Download"),
            Codec::default(),
        )
        .await
        .unwrap()
        .into_inner();
    assert_eq!(stream.message().await.unwrap().unwrap(), "one");
    assert!(
        !exporter
            .get_finished_spans()
            .unwrap()
            .iter()
            .any(|s| s.name == "test.Echo/Download" && s.span_kind == SpanKind::Client)
    );
    assert_eq!(stream.message().await.unwrap_err().code(), Code::Internal);
    let spans = exporter.get_finished_spans().unwrap();
    let (outbound, inbound) = span_pair(&spans, "Download", "INTERNAL");
    for span in [outbound, inbound] {
        assert_eq!(span.status, Status::error(""));
        assert_eq!(attr(span, "error.type").as_deref(), Some("INTERNAL"));
    }

    client.ready().await.unwrap();
    let mut stream = client
        .streaming(request("Chat", messages()), path("Chat"), Codec::default())
        .await
        .unwrap()
        .into_inner();
    assert_eq!(stream.message().await.unwrap().unwrap(), "one");
    assert_eq!(stream.message().await.unwrap().unwrap(), "two");
    assert!(stream.message().await.unwrap().is_none());
    let spans = exporter.get_finished_spans().unwrap();
    let (outbound, inbound) = span_pair(&spans, "Chat", "OK");
    assert_items(&spans, "request_item", outbound);
    assert_items(&spans, "response_item", inbound);
    task.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn unix_socket_round_trip() {
    use tokio::net::UnixListener;
    use tokio_stream::wrappers::UnixListenerStream;

    let (traces, _guard) = capture();
    let metrics = Metrics::default();
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("echo.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = Server::builder().layer(ServerLayer::new().with_methods(&["test.Echo/Unary"]));
    let task = tokio::spawn(
        server.serve_with_incoming(service_fn(echo), UnixListenerStream::new(listener)),
    );

    let address = socket.to_str().unwrap();
    let target = format!("unix://{address}");
    let layer = ClientLayer::new(&target)
        .unwrap()
        .with_meter(&metrics.meter);
    let endpoint = Endpoint::from_shared(target).unwrap();
    let reply = tokio::time::timeout(Duration::from_secs(10), async {
        let channel = ServiceBuilder::new()
            .layer(layer)
            .service(endpoint.connect().await.unwrap());
        let mut client = Grpc::new(channel);
        client.ready().await.unwrap();
        client
            .unary(
                request("Unary", "hello".to_owned()),
                path("Unary"),
                Codec::default(),
            )
            .await
            .unwrap()
    })
    .await
    .unwrap();
    task.abort();
    assert_eq!(reply.into_inner(), "hello");

    let spans = traces.get_finished_spans().unwrap();
    let (client, server) = span_pair(&spans, "Unary", "OK");
    assert_eq!(attr(client, "server.address").as_deref(), Some(address));
    assert_eq!(attr(client, "server.port"), None);
    // The server sees Tonic's default authority and an unnamed Unix peer.
    assert_eq!(attr(server, "server.address").as_deref(), Some("tonic"));
    assert_eq!(attr(server, "server.port"), None);
    assert_eq!(attr(server, "network.peer.address"), None);
    assert_eq!(attr(server, "network.peer.port"), None);

    let point = metrics.single_point("rpc.client.call.duration", 1);
    assert_eq!(
        metric_attr(&point, "server.address").as_deref(),
        Some(address)
    );
    assert_eq!(metric_attr(&point, "server.port"), None);
}

fn assert_items(spans: &[SpanData], name: &str, parent: &SpanData) {
    let items: Vec<_> = spans.iter().filter(|s| s.name == name).collect();
    assert_eq!(items.len(), 2);
    for span in items {
        assert_eq!(span.parent_span_id, parent.span_context.span_id());
        assert_eq!(span.span_context.trace_id(), parent.span_context.trace_id());
    }
}

#[tokio::test]
async fn concurrent_calls_keep_context_and_metrics_separate() {
    let (traces, _guard) = capture();
    let metrics = Metrics::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint =
        Endpoint::from_shared(format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let server = Server::builder().layer(
        ServerLayer::new()
            .with_methods(&["test.Echo/Unary"])
            .with_meter(&metrics.meter),
    );
    let task = tokio::spawn(
        server.serve_with_incoming(service_fn(echo), TcpListenerStream::new(listener)),
    );
    let channel = ServiceBuilder::new()
        .layer(
            ClientLayer::from_uri(endpoint.uri())
                .unwrap()
                .with_meter(&metrics.meter),
        )
        .service(endpoint.connect().await.unwrap());

    let mut calls = tokio::task::JoinSet::new();
    for id in 0..128 {
        let mut client = Grpc::new(channel.clone());
        calls.spawn(async move {
            let missing = id % 4 == 0;
            let value = if missing {
                "missing".into()
            } else {
                id.to_string()
            };
            client.ready().await.unwrap();
            let response = client
                .unary(
                    request("Unary", value.clone()),
                    path("Unary"),
                    Codec::default(),
                )
                .await;
            if missing {
                assert_eq!(response.unwrap_err().code(), Code::NotFound);
            } else {
                assert_eq!(response.unwrap().into_inner(), value);
            }
        });
    }
    tokio::time::timeout(Duration::from_secs(15), calls.join_all())
        .await
        .unwrap();
    task.abort();

    let mut by_trace = HashMap::new();
    for span in traces.get_finished_spans().unwrap() {
        if span.name == "test.Echo/Unary" {
            by_trace
                .entry(span.span_context.trace_id())
                .or_insert_with(Vec::new)
                .push(span);
        }
    }
    assert_eq!(by_trace.len(), 128);
    for spans in by_trace.values() {
        let code = attr(&spans[0], "rpc.status_code").unwrap();
        span_pair(spans, "Unary", &code);
    }

    let histograms = metrics.histograms();
    let mut counts = HashMap::new();
    for (name, histogram) in &histograms {
        for point in histogram.data_points() {
            let attrs: HashMap<_, _> = point
                .attributes()
                .map(|kv| (kv.key.as_str(), kv.value.to_string()))
                .collect();
            assert_eq!(attrs["rpc.method"], "test.Echo/Unary");
            assert_eq!(attrs["rpc.system.name"], "grpc");
            assert!(!attrs.contains_key("trace_id"));
            assert!(!attrs.contains_key("network.peer.address"));
            assert!(!attrs.contains_key("network.peer.port"));
            if name == "rpc.client.call.duration" {
                assert_eq!(attrs["server.address"], "127.0.0.1");
                assert_eq!(
                    attrs["server.port"],
                    endpoint.uri().port_u16().unwrap().to_string()
                );
            }
            assert!(point.sum() > 0.0);
            assert_eq!(point.bucket_counts().sum::<u64>(), point.count());
            let code = &attrs["rpc.status_code"];
            let failed = name == "rpc.client.call.duration" && code == "NOT_FOUND";
            assert_eq!(
                attrs.get("error.type").map(String::as_str),
                failed.then_some("NOT_FOUND")
            );
            counts.insert((name.as_str(), code.clone()), point.count());
        }
    }
    assert_eq!(counts.len(), 4);
    for name in ["rpc.client.call.duration", "rpc.server.call.duration"] {
        assert_eq!(counts[&(name, "OK".into())], 96);
        assert_eq!(counts[&(name, "NOT_FOUND".into())], 32);
    }
}

async fn ok_response<B>(_: Request<B>) -> Result<Response<Body>, Infallible> {
    Ok(RpcStatus::ok("").into_http())
}

#[tokio::test]
async fn server_only_names_explicitly_registered_methods() {
    let (traces, _guard) = capture();
    for (layer, name, method) in [
        (ServerLayer::new(), "grpc", "_OTHER"),
        (
            ServerLayer::new().with_methods(&["test.Echo/Unary"]),
            "test.Echo/Unary",
            "test.Echo/Unary",
        ),
        (
            ServerLayer::new().with_methods(&["test.Echo/Chat"]),
            "grpc",
            "_OTHER",
        ),
    ] {
        let metrics = Metrics::default();
        let server = ServiceBuilder::new()
            .layer(layer.with_meter(&metrics.meter))
            .service(service_fn(ok_response));
        let request = Request::post("/test.Echo/Unary")
            .extension(tonic::GrpcMethod::new("test.Echo", "Unary"))
            .body(())
            .unwrap();
        server.oneshot(request).await.unwrap();

        let spans = traces.get_finished_spans().unwrap();
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].name, name);
        assert_eq!(attr(&spans[0], "rpc.method").as_deref(), Some(method));
        let point = metrics.single_point("rpc.server.call.duration", 1);
        assert_eq!(metric_attr(&point, "rpc.method").as_deref(), Some(method));
        traces.reset();
    }
}

#[tokio::test]
async fn client_target_is_consistent_across_spans_and_metrics() {
    let (traces, _guard) = capture();
    for (target, address, port) in [
        ("catalog.test", "catalog.test", None),
        ("catalog.test:50051", "catalog.test", Some("50051")),
        ("http://catalog.test:50051", "catalog.test", Some("50051")),
        (
            "https://user:secret@catalog.test/private?token=secret",
            "catalog.test",
            None,
        ),
        ("[::1]", "::1", None),
        ("[::1]:8443", "::1", Some("8443")),
        ("http://[::1]", "::1", None),
        ("http://[2001:db8::1]:50051", "2001:db8::1", Some("50051")),
        ("dns:///catalog.test:443", "catalog.test", Some("443")),
        ("unix:///run/catalog.sock", "/run/catalog.sock", None),
        ("unix:/run/catalog.sock", "/run/catalog.sock", None),
    ] {
        let metrics = Metrics::default();
        let layer = ClientLayer::new(target)
            .unwrap()
            .with_methods(&["test.Echo/Unary"])
            .with_meter(&metrics.meter);
        for uri in [
            "/test.Echo/Unary",
            "http://override.test:123/test.Echo/Unary",
        ] {
            layer
                .layer(service_fn(ok_response))
                .oneshot(Request::post(uri).body(()).unwrap())
                .await
                .unwrap();
        }
        let spans = traces.get_finished_spans().unwrap();
        assert_eq!(spans.len(), 2);
        let point = metrics.single_point("rpc.client.call.duration", 2);
        for (key, expected) in [
            ("server.address", Some(address)),
            ("server.port", port),
            ("rpc.method", Some("test.Echo/Unary")),
            ("network.peer.address", None),
            ("network.peer.port", None),
        ] {
            for span in &spans {
                assert_eq!(attr(span, key).as_deref(), expected, "{target} {key}");
            }
            assert_eq!(
                metric_attr(&point, key).as_deref(),
                expected,
                "{target} {key}"
            );
        }
        assert!(!format!("{spans:?} {point:?}").contains("secret"));
        traces.reset();
    }
}

#[test]
fn missing_client_target_fails_at_configuration_time() {
    for target in [
        "",
        "/relative",
        "http://",
        "http://:80",
        "unix:",
        "dns:///",
        "host:99999",
        "[::1]:",
        "http://[]",
    ] {
        assert!(ClientLayer::new(target).is_err(), "{target}");
    }
    assert!(ClientLayer::from_uri(&http::Uri::from_static("/relative")).is_err());
}

#[tokio::test]
async fn ipv6_authority_matches_the_client_target_on_both_spans() {
    for (target, port) in [
        ("http://[2001:db8::1]", None),
        ("http://[2001:db8::1]:50051", Some("50051")),
    ] {
        let (traces, _guard) = capture();
        let server = ServerLayer::new()
            .with_methods(&["test.Echo/Unary"])
            .layer(service_fn(ok_response));
        let client = ClientLayer::new(target).unwrap().layer(server);
        let request = Request::post(format!("{target}/test.Echo/Unary"))
            .extension(tonic::GrpcMethod::new("test.Echo", "Unary"))
            .body(Body::new(String::from("hello")))
            .unwrap();
        client.oneshot(request).await.unwrap();

        let spans = traces.get_finished_spans().unwrap();
        let (client, server) = span_pair(&spans, "Unary", "OK");
        for span in [client, server] {
            assert_eq!(attr(span, "server.address").as_deref(), Some("2001:db8::1"));
            assert_eq!(attr(span, "server.port").as_deref(), port);
        }
    }
}

#[tokio::test]
async fn server_peer_comes_from_the_transport_and_never_labels_metrics() {
    use tonic::transport::server::TcpConnectInfo;
    let (traces, _guard) = capture();
    let metrics = Metrics::default();
    let layer = ServerLayer::new().with_meter(&metrics.meter);
    let remote = "[2001:db8::1]:45678".parse().unwrap();
    for peer in [Some(remote), None] {
        let mut request = Request::post("http://catalog.test:50051/unknown")
            .header("x-forwarded-for", "192.0.2.1")
            .body(())
            .unwrap();
        if peer.is_some() {
            request.extensions_mut().insert(TcpConnectInfo {
                local_addr: None,
                remote_addr: peer,
            });
        }
        let service = service_fn(move |req: Request<()>| async move {
            assert_eq!(
                req.extensions()
                    .get::<TcpConnectInfo>()
                    .and_then(TcpConnectInfo::remote_addr),
                peer
            );
            Ok::<_, Infallible>(RpcStatus::ok("").into_http::<Body>())
        });
        layer.layer(service).oneshot(request).await.unwrap();
        let spans = traces.get_finished_spans().unwrap();
        let span = spans.last().unwrap();
        assert_eq!(
            attr(span, "server.address").as_deref(),
            Some("catalog.test")
        );
        assert_eq!(attr(span, "server.port").as_deref(), Some("50051"));
        let expected = peer.filter(|_| cfg!(feature = "peer"));
        assert_eq!(
            attr(span, "network.peer.address"),
            expected.map(|addr| addr.ip().to_string())
        );
        assert_eq!(
            attr(span, "network.peer.port"),
            expected.map(|addr| addr.port().to_string())
        );
    }
    let point = metrics.single_point("rpc.server.call.duration", 2);
    for key in [
        "network.peer.address",
        "network.peer.port",
        "server.address",
        "server.port",
    ] {
        assert_eq!(metric_attr(&point, key), None);
    }
}

#[cfg(all(unix, feature = "peer"))]
#[tokio::test]
async fn named_unix_peer_has_an_address_without_a_port() {
    use std::os::unix::net::SocketAddr;
    use tonic::transport::server::UdsConnectInfo;

    let (traces, _guard) = capture();
    let mut request = common::unknown_request();
    let peer = SocketAddr::from_pathname("/tmp/client.sock").unwrap();
    request.extensions_mut().insert(UdsConnectInfo {
        peer_addr: Some(std::sync::Arc::new(peer.into())),
        peer_cred: None,
    });
    let service = service_fn(ok_response);
    ServerLayer::new()
        .layer(service)
        .oneshot(request)
        .await
        .unwrap();
    let spans = traces.get_finished_spans().unwrap();
    assert_eq!(
        attr(&spans[0], "network.peer.address").as_deref(),
        Some("/tmp/client.sock")
    );
    assert_eq!(attr(&spans[0], "network.peer.port"), None);
}
