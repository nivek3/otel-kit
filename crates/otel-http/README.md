# otel-http

Framework-independent HTTP server spans and trace context propagation.
For Axum applications, [`axum-otel`](../axum-otel/README.md) supplies the
Tower middleware and route templates.

## Features

Enable only the features you use. There are no defaults.

| Feature | API | Includes |
| --- | --- | --- |
| `fields` | Request and header helpers | |
| `macros` | `dyn_span!` and `dyn_event!` with runtime levels | |
| `http` | `propagation` helpers for HTTP headers, requests and responses | `fields` |
| `context` | Trace and span IDs, remote parent attachment | `http` |
| `span` | `span::make_request_span` | `context`, `macros` |

## Request spans

```toml
[dependencies]
otel-http = { version = "0.34", features = ["span"] }
http = "1"
tracing = "0.1"
```

```rust
use http::Request;
use otel_http::span::make_request_span;
use tracing::Level;

let request = Request::builder().uri("/items").body(()).unwrap();
let _span = make_request_span(Level::INFO, &request, |span| {
    span.record("otel.name", "GET /items");
    span.record("http.route", "/items");
});
```

The callback runs once before the remote parent is applied. Set the route,
span name and span kind here when building a framework adapter.

Configure a `tracing-opentelemetry` layer and a global propagator in your
application. [W3C setup](../otel-init/README.md#w3c-trace-context) is automatic
with `otel_init::init_tracer_provider()` or `otel_logger::Logger::init()`.

See the [API reference](https://docs.rs/otel-http),
[HTTP span attributes](../../docs/http-spans.md) and
[migration from `tracing-otel`](../../docs/migration.md#splitting-tracing-otel).

## License

[MIT](../../LICENSE-MIT) or [Apache-2.0](../../LICENSE-APACHE).
