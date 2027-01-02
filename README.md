# otel-kit

Distributed tracing for Axum and Tonic, with OpenTelemetry setup for Rust applications.

[![Crates.io](https://img.shields.io/crates/v/axum-otel.svg)](https://crates.io/crates/axum-otel)
[![Documentation](https://docs.rs/axum-otel/badge.svg)](https://docs.rs/axum-otel)
[![License](https://img.shields.io/badge/license-MIT%2FApache--2.0-blue.svg)](LICENSE-MIT)

## Choose a crate

| Crate | Use it for |
| --- | --- |
| [`axum-otel`](crates/axum-otel/README.md) | Axum request spans, route templates, response logs and failure handling |
| [`tonic-otel`](crates/tonic-otel/README.md) | Tonic gRPC client and server spans and call metrics for unary and streaming calls |
| [`axum-shutdown`](crates/axum-shutdown/README.md) | Graceful shutdown on Ctrl+C and Unix SIGTERM, independent of OpenTelemetry |
| [`otel-http`](crates/otel-http/README.md) | HTTP fields, context propagation and server spans for any framework |
| [`otel-logger`](crates/otel-logger/README.md) | Console and file logging, a global subscriber and OpenTelemetry providers |
| [`otel-init`](crates/otel-init/README.md) | Building providers and managing their lifetime yourself |

Use `axum-otel` or `tonic-otel` with an existing OpenTelemetry subscriber, or pair it with
`otel-logger` to configure tracing, metrics and logs in one place.

## Quick start

From the repository root, start the [Axum example](examples/otel/README.md)
with Rust 1.96.0 or newer.

```sh
cargo run -p axum-otel-demo
```

In another terminal, send a request and look for `trace_id` in the server log.

```sh
curl http://127.0.0.1:8080/hello
```

**W3C Trace Context.** `Logger::init()` registers the global
`TraceContextPropagator` through `otel-init`. This lets `axum-otel` continue
incoming traces from `traceparent` and `tracestate` even when OTLP export is off.

To add tracing to an existing service, see the
[`axum-otel` quick start](crates/axum-otel/README.md#quick-start).

## See it in action

[Run the Grafana demo with k6](examples/microservices/README.md#grafana-demo)
to follow an author lookup from Articles to Users. In Grafana Explore,
the same trace ID connects both response logs in Loki (left) to the
request waterfall in Tempo (right).

![Loki shows two HTTP 200 responses alongside the Tempo trace from Articles to Users](images/loki-tempo.png)

To run the observability components separately and monitor Docker hosts
and containers, see [DockOTLP](https://github.com/nivek3/dockotlp).

## Guides

- [Run the HTTP → gRPC → HTTP demo with Grafana and k6](examples/microservices/grpc/README.md)
- [Trace Tonic gRPC calls](crates/tonic-otel/README.md)
- [Trace a request across two services](examples/microservices/README.md)
- [Configure logging](crates/otel-logger/README.md) and [OTLP export](docs/otlp.md)
- [Compare Axum middleware](docs/comparison.md)
- [Migrate from `tracing-otel`](docs/migration.md#splitting-tracing-otel) to `otel-http` and `otel-logger`
- [Browse the repository guide](docs/README.md)

## Testing

CI runs the test suite and documentation examples separately.

```sh
cargo nextest run --profile ci --workspace --all-features --locked
cargo test --workspace --doc --all-features --locked
```

Without [Nextest](https://nexte.st/docs/installation/), run
`cargo test --workspace --all-features --locked`.

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
