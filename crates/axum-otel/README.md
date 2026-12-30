# axum-otel

Distributed tracing for Axum with [`tower_http::trace::TraceLayer`](https://docs.rs/tower-http/0.6/tower_http/trace/struct.TraceLayer.html).

- **W3C Trace Context.** Incoming `traceparent` and `tracestate` headers connect
  the request span to its upstream parent.
- **Route templates.** Axum's `MatchedPath` gives `/users/42` and `/users/99`
  the same span name, `GET /users/{id}`.
- **Structured logging with `request_id` and `trace_id`.** The server span
  records the trace ID and, when available, the incoming request ID.

## Quick start

This example uses [`otel-logger`](https://docs.rs/otel-logger), which
installs the OpenTelemetry tracing layer and registers the global W3C
`TraceContextPropagator` automatically.

**Custom subscribers.** Install a `tracing-opentelemetry` layer and register a
global W3C propagator at startup. [`otel_init::init_tracer_provider()`](../otel-init/README.md#w3c-trace-context)
handles registration for you.

```toml
[dependencies]
anyhow = "1"
axum = "0.8"
axum-otel = "0.34"
otel-logger = "0.34"
tokio = { version = "1", features = ["macros", "rt-multi-thread", "net"] }
```

```rust
use axum::{Router, routing::get};
use otel_logger::Logger;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _guard = Logger::new("users").init()?;

    let app = Router::new()
        .route("/users/{id}", get(|| async { "OK" }))
        .layer(axum_otel::trace_layer())
        .route("/health", get(|| async { "OK" }));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    axum::serve(listener, app).await?;
    Ok(())
}
```

Apply the layer **after** registering the routes you want to trace. Axum
provides the matched template inside the router. Routes added after the layer,
such as `/health` above, bypass it.

### Verify propagation locally

Start the service with `RUST_LOG=info cargo run`. In another terminal, run

```sh
curl -H 'traceparent: 00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01' \
  http://127.0.0.1:3000/users/42
```

Check the `response` event for `trace_id=4bf92f3577b34da6a3ce929d0e0e4736`,
`http.route="/users/{id}"` and `url.path="/users/42"`. Omit the header to
start a new trace. No collector is required.

## Tracing across services

Instrument the outgoing HTTP client to inject the current trace context.
The [microservices example](https://github.com/nivek3/otel-kit/tree/main/examples/microservices)
uses `reqwest-tracing` for calls from Articles to Users.

Response headers are optional. To return trace context to a caller, use
`otel_http::propagation::inject_context_into_response` (`http` feature) with
`tracing::Span::current().context()` from `tracing_opentelemetry::OpenTelemetrySpanExt`.

## OpenTelemetry version compatibility

If you configure tracing yourself, use compatible versions of the crates you
depend on directly. The middleware alone requires no additional OpenTelemetry
dependencies in your `Cargo.toml`.

| `axum-otel` | `opentelemetry` | `opentelemetry_sdk` | `tracing-opentelemetry` |
| --- | --- | --- | --- |
| 0.34 | 0.33 | 0.33 | 0.34 |

If you already use `otel-init` 0.34, you can import all three crates through
`otel_init::{opentelemetry, opentelemetry_sdk, tracing_opentelemetry}`.

If requests start new traces despite a valid `traceparent` header, run
`cargo tree -d --depth 0` in your application to check for duplicate versions.
Different versions of `opentelemetry` have separate global propagators.
Mismatched versions of `tracing-opentelemetry` can prevent the middleware
from finding your tracing layer and attaching the remote parent.

## Failure handling

`trace_layer()` reports 5xx responses and service errors immediately.
For other statuses, it marks body read errors as failures while preserving
the HTTP status.
Dropping an unread body alone leaves the span status unchanged.

See the [Axum example](https://github.com/nivek3/otel-kit/tree/main/examples/otel),
[API reference](https://docs.rs/axum-otel) and
[HTTP attribute migration guide](https://docs.rs/axum-otel/latest/axum_otel/#http-span-attributes).

## License

[MIT](../../LICENSE-MIT) or [Apache-2.0](../../LICENSE-APACHE).
