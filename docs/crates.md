# Crates

Choose the crates your application needs.

| Crate | Responsibility | Use it when |
| --- | --- | --- |
| `otel-init` | Resources, OTLP providers, subscriber setup, and provider shutdown | You own the subscriber or need provider-level initialization |
| `otel-http` | Shared inbound HTTP server spans, fields, context propagation, and dynamic macros | You need framework-independent HTTP helpers |
| `otel-logger` | Application logging and bootstrap for one process | You want the opinionated `Logger` facade |
| `axum-otel` | Axum request tracing and failure classification | You need inbound Axum request spans |
| [`tonic-otel`](grpc.md) | Tonic client and server tracing | You need unary or streaming gRPC spans |
| `axum-shutdown` | Ctrl+C and Unix SIGTERM | You want Axum to finish active requests before exiting |

The dependency direction is:

```text
axum-otel -> otel-http
tonic-otel -> otel-http
axum-shutdown -> tokio
applications -> otel-logger -> otel-init
```

`otel-http` depends on neither `otel-init` nor `otel-logger`. Logger depends on
`otel-init` with `subscriber`, and does not depend on `otel-http`. Applications
can combine the crates or supply their own subscriber.

## Public entry points

### `axum-shutdown`

- [`signal()`](axum.md#graceful-shutdown) registers shutdown handlers and returns a future for Axum.

### `otel-init`

- `get_resource`
- `init_tracer_provider`, `init_meter_provider`, `init_logger_provider`
- `OtelGuard`
- `BoxLayer`, `init_env_filter`, `init_tracing_subscriber` with `subscriber`
- Existing `opentelemetry`, `opentelemetry_sdk`, `tracing_opentelemetry` re-exports

### `otel-http`

- `fields`, `propagation`, `context`, `span` modules at the crate root
- Root `dyn_span!` and `dyn_event!` macros, with the `macros` feature
- No nested `http` module or `extract` aliases

### `otel-logger`

- `Logger`, `LoggerGuard`, `LoggerFileAppender`, `LogFormat`, `LogRollingRotation`
- `FmtSpan`, `default`
- `init_logging`, `init_tracing_from_logger`, `setup_tracing`, `init_layer`
- Explicit `OtelGuard`, `BoxLayer`, `init_env_filter` re-exports from `otel-init`
- `Logger::from_env`, `init_logger_from_env`, `init_logging_from_env` with `env`

These entries are at the crate root. There is no nested `logger` or `otel`
module and no blanket forwarding of `otel-init` or SDK crates.

### `tonic-otel`

- [`ServerLayer::new()` and `ClientLayer::new(target)?`](grpc.md) plug into `.layer(...)` and wrap a Tower service in `TraceService`.
- `ServerLayer::with_methods` registers known RPC names. All other methods are grouped under `_OTHER`.
- `with_metrics` enables histograms using the global provider. `with_meter` accepts an application meter.
- `ClientLayer::from_uri` accepts an HTTP(S) endpoint URI. `ClientLayer::with_methods` registers paths for hand-written clients.
- The client target supplies `server.address` on spans and metrics. Server spans report the immediate peer with the default `peer` feature.
- [`with_timeout`](grpc.md#client-deadlines) sets `grpc-timeout` and enforces the same budget locally, including stream reads inside the closure.

### `axum-otel`

- `trace_layer()`, `AxumOtelTraceLayer` and `AxumOtelClassifier`
- `AxumOtelSpanCreator`
- `AxumOtelOnResponse`
- `AxumOtelOnFailure`
- `Level` re-export from `tracing`

See [features](features.md) for dependency choices and
[migration](migration.md#splitting-tracing-otel) for the split from `tracing-otel`.
