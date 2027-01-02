# tonic-otel

Trace unary, client-streaming, server-streaming and bidirectional gRPC calls
with Tonic 0.14 and Tower 0.5. Install a `tracing-opentelemetry` layer and
a W3C Trace Context propagator once per process. `otel_logger::Logger::init`
sets up both. Keep its guard alive until the server and clients have stopped.

To try the first alpha, pin the exact version in your application's `Cargo.toml`.

```toml
[dependencies]
tonic-otel = "=0.34.2-alpha.1"
```

## Server

Add `ServerLayer` before registering your services.

```rust
use tonic::transport::Server;
use tonic_otel::ServerLayer;

let server = Server::builder().layer(ServerLayer::new());
// server.add_service(CatalogServer::new(catalog)).serve(addr).await?;
```

By default, all RPCs share the span name `grpc` and `rpc.method=_OTHER`.
For per-method spans and metrics, register the full RPC names from your
protobuf definitions. A leading slash is optional.

```rust
use tonic::transport::Server;
use tonic_otel::ServerLayer;

const METHODS: &[&str] = &["shop.v1.Catalog/GetItem", "shop.v1.Catalog/WatchItems"];
let server = Server::builder().layer(ServerLayer::new().with_methods(METHODS));
```

Tonic dispatches methods after this layer runs. Unlisted paths stay under `_OTHER`.
This keeps arbitrary incoming paths and query strings out of telemetry.
The layer extracts the remote parent from request headers and enters the
server span while running the handler and polling the response stream.
If a filter disables the server span, the layer keeps the incoming trace
context active during each call and poll so downstream RPCs can continue it.

The server span uses the HTTP/2 authority for `server.address` and an explicit
`server.port`. Both layers record IPv6 addresses without brackets. For example,
`[::1]:50051` yields `server.address=::1` and `server.port=50051`.
With `[::1]` or `http://[::1]`, the address is still `::1` and the port is unset.

The default `peer` feature reads Tonic connection information
for `network.peer.address` and `network.peer.port`. These identify the immediate
TCP peer, which may be a proxy. Forwarding headers are ignored. A named Unix
peer supplies only its socket path. An unnamed Unix peer or missing
connection information leaves both fields unset. Peer addresses and ports
never become metric labels.

### Server timeouts with Tower

Place tracing first so it sees the errors from the timeout layers. Enable
the `timeout` feature on `tower` and, for streaming idle limits, on `tower-http`.

```rust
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

Tower limits the wait for initial response headers to four seconds. The
optional body layer allows up to 30 seconds to produce each requested frame.
An expired timeout produces `DEADLINE_EXCEEDED` in the initial headers or,
once streaming has begun, in the final trailers. Both peers can then record
the same outcome. Adjust or omit the idle limit for quiet streams.

Tonic's built-in `Server::timeout` and incoming `grpc-timeout` run outside
the application layers. If either fires first, tracing sees an early drop.
Use the Tower layer for the server limit and leave enough time in the
client budget to receive the status.

## Client

Use Tower's `ServiceBuilder` to add `ClientLayer` to a channel before passing
it to the generated client. Reuse the wrapped channel for repeated calls.

```rust,no_run
use tonic::transport::Endpoint;
use tonic_otel::ClientLayer;
use tower::ServiceBuilder;

async fn connect() -> Result<(), Box<dyn std::error::Error>> {
    let target = "http://127.0.0.1:50051";
    let channel = Endpoint::from_static(target).connect().await?;
    let channel = ServiceBuilder::new()
        .layer(ClientLayer::new(target)?)
        .service(channel);
    // let mut client = CatalogClient::new(channel);
    let _client = tonic::client::Grpc::new(channel);
    Ok(())
}
```

Use `TraceService::get_ref`, `get_mut` or `into_inner` to access the underlying
service. Tracing forwards readiness to the same instance that handles the call.

Generated clients send a relative request URI and identify the
method with `tonic::GrpcMethod`. Hand-written clients can register known
methods with `ClientLayer::with_methods`.

The client span and duration histogram use the same `server.address` and
explicit `server.port`, even when a request overrides the authority. HTTP(S)
targets contribute only the host and optional port. A bare host with an
optional port and `dns:///host:port` are also accepted. A relative HTTP path
or an invalid target returns `InvalidTarget` before a call starts.

For an existing HTTP(S) endpoint, use `ClientLayer::from_uri(endpoint.uri())?`.

For Unix sockets, pass the original target to both `ClientLayer::new` and Tonic.
For example, `ClientLayer::new("unix:///run/catalog.sock")?` records
`/run/catalog.sock` without a port on the client span and duration histogram.
Tonic's `Endpoint::uri()` returns `http://tonic` for Unix sockets, so
`ClientLayer::from_uri` cannot recover the path. Unless you set a custom
origin, the server span records `tonic` from the HTTP/2 authority.

Client-only applications can disable default features to avoid pulling in
Tonic's server transport. Both layers still work without `peer`.

The client span is a child of the current tracing span. Its context is
injected into outgoing metadata, so the receiving server span is a child
of the client span.
The layer also enters the client span when the channel polls a Tonic request
body. This covers message production in client-streaming and bidirectional
RPCs. Retaining the request body after an early response does not keep
the client span open.

## Client deadlines

Use `with_timeout` for both the outgoing `grpc-timeout` metadata and a
local Tokio timeout. It covers the future returned by the closure. To time
an entire response stream, read it inside the closure.

```rust,no_run
struct CatalogClient;

impl CatalogClient {
    async fn get_item(&mut self, _: tonic::Request<u64>) -> tonic::Result<String> {
        todo!()
    }
}

async fn lookup(mut client: CatalogClient, item: u64) -> tonic::Result<String> {
    let reply = tonic_otel::with_timeout(
        std::time::Duration::from_secs(5),
        tonic::Request::new(item),
        |request| client.get_item(request),
    )
    .await?;
    Ok(reply)
}
```

Budgets that cannot fit the gRPC wire format, including `Duration::MAX`,
return `INVALID_ARGUMENT` before the closure runs. For an unlimited call,
omit the helper.

The client layer maps typed timeouts from Tonic, Tower and tower-http to
`DEADLINE_EXCEEDED` and retains their cause as the status source. Place
tracing outside any Tower timeout or buffer. The service and response body
accept errors convertible to `tower::BoxError` and expose that type to callers.
An explicit peer `CANCELLED` stays `CANCELLED`. An unrelated outer timeout
that drops the call looks like any other early drop to the layer.

Only the client layer observes the local `with_timeout` timer. Even for
in-process RPCs, the server receives `grpc-timeout` and records a timeout
only if it observes one itself. A dropped server future alone has no status.
If the closure spawns a detached RPC, the helper can time out while the RPC
continues. The layer records the RPC's own result once when it finishes.

## Span lifetime and status

Each side creates an INFO span per Tower call. Known methods use the fully
qualified `package.Service/Method` as the span name. Attributes include
`rpc.system.name=grpc`, `rpc.method`, `trace_id`, and, when available,
`server.address` and `server.port`.

Both unary and streaming calls can carry `grpc-status` in the final trailers.
If the headers have no status and the stream is still open, `ResponseFuture`
transfers the span, classifier and timer to `ResponseBody`. A trailers-only response
already carries the status in its headers, so the call finishes immediately.
`tonic::Status::into_http` uses the default, empty `ResponseBody` for these responses.

The layer forwards frames without buffering or inspecting message contents. It
records `rpc.status_code` as a symbolic name and follows the
[OpenTelemetry gRPC conventions](https://opentelemetry.io/docs/specs/semconv/rpc/grpc/)
for `error.type` and span status.

- Clients mark every non-OK code as an error.
- Servers mark `UNKNOWN`, `DEADLINE_EXCEEDED`, `UNIMPLEMENTED`, `INTERNAL`,
  `UNAVAILABLE` and `DATA_LOSS` as errors.
- A `tonic::Status` returned as a service or body error follows the same rules.
  The layer preserves its details, metadata and source, even when a previous
  attempt timed out. Tonic's local `TimeoutExpired` wrapped as `CANCELLED`
  is classified as `DEADLINE_EXCEEDED`.
- When a client sees a non-200 HTTP response without a gRPC status, it uses
  the [gRPC HTTP fallback](https://github.com/grpc/grpc/blob/master/doc/http-grpc-status-mapping.md)
  for telemetry. HTTP 503 counts as `UNAVAILABLE` even if the decoder rejects
  an invalid payload with `INTERNAL`. If the body stalls and `with_timeout`
  drops the pending call, the client records `DEADLINE_EXCEEDED` instead.
  Explicit gRPC headers or trailers take precedence over the HTTP fallback.
- Other service errors, body errors and completed responses without a status set
  `error.type` to `service_error`, `body_error` or `missing_grpc_status`.
  Invalid status values map to `UNKNOWN`.
- Dropping a future or response stream early releases the span without
  assuming success or cancellation. Errors before Tower's `call`, or during
  client decoding after a frame has passed through the layer, are outside
  its scope.

The layer does not record payloads, arbitrary metadata or error messages.
It traces business RPCs independently of the protocol used for OTLP export.

## Call metrics

Opt in after installing the global meter provider. For a custom provider,
use `with_meter(&meter)` instead of `with_metrics()`.

```rust
use tonic::transport::{Channel, Server};
use tonic_otel::{ClientLayer, ServerLayer};
use tower::ServiceBuilder;

fn layers(channel: Channel) -> Result<(), tonic_otel::InvalidTarget> {
    const METHODS: &[&str] = &["shop.v1.Catalog/GetItem"];
    let server = Server::builder()
        .layer(ServerLayer::new().with_methods(METHODS).with_metrics());
    let channel = ServiceBuilder::new()
        .layer(ClientLayer::new("http://catalog.test:50051")?.with_metrics())
        .service(channel);
    let _ = (server, channel);
    Ok(())
}
```

Each layer records one histogram observation per call in seconds, even if
tracing is disabled or unsampled. Use the count of `rpc.client.call.duration`
or `rpc.server.call.duration` for traffic, the histogram buckets for latency,
and the fraction with `error.type` for failures. Choose one side when counting
requests. Each side applies its own error classification.

Labels include `rpc.system.name`, `rpc.method`, and the final `rpc.status_code`
when available. Client metrics always include `server.address` and include
`server.port` only when the target specifies one. A call dropped without a known
outcome contributes its elapsed duration without a status or error label. The
histogram is recorded before the span closes, excluding synchronous subscriber
close time. The layer excludes raw request paths, incoming authorities and
trace IDs from metrics.

## Performance checks

Run from the workspace root.

```sh
cargo test --locked -p tonic-otel concurrent_calls_keep_context_and_metrics_separate
cargo bench --locked -p tonic-otel --bench trace_layer
```

The concurrency test multiplexes 128 calls over a shared channel and checks
trace isolation, counts and client/server error classification. The release
benchmark measures each of the following with a plain service, tracing alone,
and tracing plus metrics.

- The Tonic client case attaches `GrpcMethod` and polls a non-empty
  `tonic::body::Body`. This includes method formatting and request body wrapping.
- The Tower client and server cases use a static method list and an empty
  request to measure the middleware without the Tonic request body.

Each sample includes request construction, service readiness, one response
data frame and final trailers. Compare each case with its own plain baseline.
The benchmark reports the median and range over 11 batches of 10,000 calls
after warm-up. It excludes network, protobuf and OTLP export. Run on an idle
machine and treat small differences within the reported ranges as noise.
