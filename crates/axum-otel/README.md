# axum-otel

A structured logging middleware for Axum web framework that integrates with OpenTelemetry.

## Features

- Structured logging middleware for Axum
- OpenTelemetry integration
- Request tracing
- Metrics collection
- Customizable span attributes
- [OpenTelemetry HTTP semantic conventions](https://opentelemetry.io/docs/specs/semconv/http/http-spans/) for span attributes (see [crate docs](https://docs.rs/axum-otel) for migration from older field names)

## Installation

The upcoming split release uses the following dependencies:

```toml
[dependencies]
axum-otel = "0.34"
axum = { version = "0.8", features = ["macros"] }
otel-logger = "0.34"
tracing = "0.1"
tokio = { version = "1", features = ["full"] }
anyhow = "1"
```

## Quick Start

```rust
use axum::{
    routing::get,
    Router,
};
use std::net::SocketAddr;
use otel_logger::Logger;

async fn handler() -> &'static str {
    "Hello, world!"
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _guard = Logger::new("my-service").init()?;

    // Build our application with a route
    let app = Router::new()
        .route("/", get(handler))
        .layer(axum_otel::trace_layer());

    // Run it
    let addr = SocketAddr::from(([127, 0, 0, 1], 3000));
    tracing::debug!("listening on {}", addr);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app.into_make_service()).await?;
    Ok(())
}
```

To enable OTLP export, set `OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:4317`
and `OTEL_EXPORTER_OTLP_PROTOCOL=grpc` before starting the application.
Set `OTEL_SERVICE_NAME=my-service` to name the resource; the `Logger::new(...)`
argument only names the tracer's instrumentation scope.

## Failure handling

`axum_otel::trace_layer()` uses INFO for request spans and response events,
and ERROR for failures. To migrate from `TraceLayer::new_for_http()`, replace
the manual callback chain with this factory and reapply custom overrides.

A 5xx response fails immediately. For other statuses, a body read error marks
the span as failed while preserving the HTTP status. Dropping an unread body
alone does not mark it as failed.

## Examples

Check out the [examples](https://github.com/nivek3/otel-kit/tree/main/examples) directory for more usage examples:

- [Basic OpenTelemetry integration](https://github.com/nivek3/otel-kit/tree/main/examples/otel)

## Documentation

For more detailed documentation, visit [docs.rs](https://docs.rs/axum-otel/).

## Contributing

Contributions are welcome! Please feel free to submit a Pull Request.

## License

This project is licensed under either of

 * Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or http://www.apache.org/licenses/LICENSE-2.0)
 * MIT license ([LICENSE-MIT](LICENSE-MIT) or http://opensource.org/licenses/MIT)

at your option.
