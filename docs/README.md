# otel-kit

Start with [Axum request tracing](axum.md) if you already have a subscriber.
For a new service, [set up logging](getting-started.md) first.

## Choose a crate

| Crate | Responsibility |
| --- | --- |
| [`axum-otel`](https://docs.rs/axum-otel) | Axum middleware built on `tower-http` |
| [`tonic-otel`](grpc.md) | Tonic gRPC client and server tracing |
| [`axum-shutdown`](axum.md#graceful-shutdown) | Shutdown signals for Axum servers on Tokio |
| [`otel-http`](https://docs.rs/otel-http) | Framework-independent HTTP spans and propagation |
| [`otel-logger`](https://docs.rs/otel-logger) | Application logging and OpenTelemetry initialization |
| [`otel-init`](https://docs.rs/otel-init) | Provider configuration and shutdown |

The workspace requires Rust 1.96.0 or newer.

## Guides

- [Crate boundaries](crates.md) and [Cargo features](features.md)
- [Logger configuration](logger.md) and [OTLP export](otlp.md)
- [HTTP span attributes](http-spans.md) and [runnable examples](examples.md)
- [Comparison with `axum-tracing-opentelemetry`](comparison.md)
- [Migration from `tracing-otel`](migration.md#splitting-tracing-otel)
