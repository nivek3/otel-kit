# Trace Tonic gRPC calls

Use `tonic-otel` on both sides of a Tonic 0.14 call. Its `ClientLayer` and
`ServerLayer` both wrap services in `TraceService`. Add them with
`ServiceBuilder::layer` on the client and `Server::builder().layer(...)` on
the server. Initialize [logging and tracing](getting-started.md) once in each
process and keep the guard alive until all streams finish.

## Wire up a generated service

The [Directory example](https://github.com/nivek3/otel-kit/tree/main/examples/microservices/grpc) generates
the client and server at build time with `tonic-prost-build` and a bundled
`protoc`. These build dependencies belong to the example. Applications with
existing Tonic bindings can use them directly with `tonic-otel`.

For a generated `shop.v1.Catalog` service, start the server with its known
method names. Substitute your own service implementation and address.

```rust,ignore
use tonic::transport::Server;
use tonic_otel::ServerLayer;

const METHODS: &[&str] = &["shop.v1.Catalog/GetItem", "shop.v1.Catalog/WatchItems"];
Server::builder()
    .layer(ServerLayer::new().with_methods(METHODS))
    .add_service(CatalogServer::new(catalog))
    .serve(addr)
    .await?;
```

Tonic routes the request after the layer runs. Methods outside the list
share the span name `grpc` and `rpc.method=_OTHER`. The layer never exports
the raw request path. A leading slash is optional. Use `.layer(ServerLayer::new())`
to group every RPC under `_OTHER`.

The server span records `server.address` and the explicit `server.port` from
the request authority. Both layers strip IPv6 brackets. For example,
`http://[::1]` records `::1` with no port.
The default [`peer` feature](features.md#tonic-otel)
also records `network.peer.address` and `network.peer.port` from the immediate
TCP connection, including Tonic's built-in TLS transport. A named Unix peer
supplies its path without a port. No peer fields are inferred from headers
or added to metrics. Missing connection information leaves these fields unset.

Wrap the client channel before constructing the generated stub. An existing
Axum handler can reuse the client and its current span will parent the RPC.

```rust,ignore
use tonic::transport::Endpoint;
use tonic_otel::ClientLayer;
use tower::ServiceBuilder;

let target = "http://127.0.0.1:50051";
let channel = Endpoint::from_static(target).connect().await?;
let channel = ServiceBuilder::new()
    .layer(ClientLayer::new(target)?)
    .service(channel);
let mut client = CatalogClient::new(channel);
let item = client.get_item(request).await?;
```

Generated clients supply method names automatically. The client injects the
trace context into metadata. The server extracts it and continues the trace.
If the server span is filtered out, the handler and response stream still
run with the incoming trace context. Downstream calls can use that parent.

Pass the target at construction time so the client span and duration
histogram both include `server.address` and any explicit `server.port`,
even for relative request URIs. An invalid target returns `InvalidTarget`.
With an existing HTTP(S) endpoint, use `ClientLayer::from_uri(endpoint.uri())?`.
For a manual client, register paths with `ClientLayer::with_methods`.

For Unix sockets, use the same original target for the layer and channel.
`ClientLayer::new("unix:///run/catalog.sock")?` records the socket path without
a port on the client span and histogram. Tonic's `Endpoint::uri()` returns
`http://tonic` for Unix sockets. With the default origin, the server span
records `server.address=tonic`. An unnamed Unix client leaves both
`network.peer.*` fields unset.

Choose the [OTLP export protocol](otlp.md) independently.

The client span also covers polling the outgoing Tonic message stream.

## Client deadlines

To propagate a timeout and record local expiry on spans and metrics, wrap
the call with `tonic_otel::with_timeout`.

```rust,ignore
let item = tonic_otel::with_timeout(
    std::time::Duration::from_secs(5),
    tonic::Request::new(request),
    |req| client.get_item(req),
).await?;
```

Read streaming responses inside the closure if the deadline should include
all messages. A local timeout yields `DEADLINE_EXCEEDED`. A cancellation
returned by the peer keeps its `CANCELLED` code. Even for in-process calls,
only the client layer observes the local timer. The server receives the
`grpc-timeout` header and records its own outcome.

## Set a server timeout

Set a server limit shorter than the client's budget so the client has time
to receive the result. With Tower's `timeout` feature, add the timeout inside
the tracing layer. For streaming services, optionally enable the `timeout`
feature on `tower-http` to limit the wait for each response frame.

```rust,ignore
use std::time::Duration;
use tonic::transport::Server;
use tonic_otel::ServerLayer;
use tower::timeout::TimeoutLayer;
use tower_http::timeout::ResponseBodyTimeoutLayer;

let server = Server::builder()
    .layer(ServerLayer::new().with_methods(&["shop.v1.Catalog/WatchItems"]))
    .layer(TimeoutLayer::new(Duration::from_secs(4)))
    .layer(ResponseBodyTimeoutLayer::new(Duration::from_secs(30)));
```

The first limit covers initial headers. The second is an idle timeout.
The tracing layer sends `DEADLINE_EXCEEDED` in headers or trailers and
records it on the span and histogram. Tonic's own `Server::timeout` runs
outside tracing. If it wins, the inner layer only observes a drop.

## Verify the trace

Run the following tests from the workspace root. They need no collector or
protobuf compiler. Use `--test propagation` for context propagation and
`--test response` for span lifetime and cancellation.

```sh
cargo test --locked -p tonic-otel --test trace_layer
cargo test --locked -p tonic-otel --test timeout tower_deadlines_reach_both_peers
cargo test --locked -p tonic-otel --test timeout buffered_client
```

The loopback test checks the caller → client → server → handler span hierarchy
and all four RPC shapes. The same suite checks IPv6 addresses with and without
ports and, on Unix, a real socket round trip. The timeout tests cover server
timeouts before and after headers, buffered client calls and errors from the
buffer worker.

Both unary and streaming RPCs can return their final status in trailers.
A response stream can yield data before returning an error. Inspect
`rpc.status_code` on the completed span, even when the HTTP
response was 200. A stream dropped without a known outcome has no final status.
For proxy responses without a gRPC status, client telemetry falls back to
the HTTP status. For example, HTTP 503 records `UNAVAILABLE` even if Tonic
stops decoding an invalid response body. The middleware leaves that body intact.
If the body stalls until `with_timeout` drops the call, the client records
`DEADLINE_EXCEEDED` instead. An explicit `grpc-status` always takes precedence.
If a Tower service or body returns a `tonic::Status`, the layer records its
code and preserves the metadata, including retry hints.

## Enable metrics

Call `.with_metrics()` on each layer after initializing the global provider,
or pass a meter with `.with_meter(&meter)`. Each call records its duration
in seconds once, including streaming time. Metrics still work with tracing
disabled. In Prometheus, query the client and server separately.

```promql
sum(rate(rpc_client_call_duration_seconds_count[1m]))
```

```promql
histogram_quantile(0.95, sum by (le) (rate(rpc_server_call_duration_seconds_bucket[1m])))
```

```promql
(sum(rate(rpc_server_call_duration_seconds_count{error_type!=""}[1m])) or vector(0))
  / clamp_min(sum(rate(rpc_server_call_duration_seconds_count[1m])), 1e-9)
```

The [three-service example](examples.md#http--grpc--http) includes a provisioned
Grafana dashboard and a k6 scenario.
