# otel-logger

Configure console and file logging, a global `tracing` subscriber and
OpenTelemetry providers for one process. OTLP export is optional.

## Quick start

```toml
[dependencies]
anyhow = "1"
otel-logger = "0.34"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
tracing = "0.1"
```

```rust
use otel_logger::{LogFormat, Logger};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _guard = Logger::new("inventory")
        .with_format(LogFormat::Json)
        .init()?;

    tracing::info!(items = 42, "inventory loaded");
    Ok(())
}
```

Initialize once per process. Keep the `LoggerGuard` alive until shutdown.
Dropping it shuts down providers before releasing the file writer.

`Logger::new("inventory")` names the tracer's instrumentation scope.
Set `OTEL_SERVICE_NAME=inventory` to name the service. Initialization also
registers the [W3C Trace Context propagator](../otel-init/README.md#w3c-trace-context).

## Environment configuration

To read `LOG_*` variables, enable `env` and replace the builder above with
`let _guard = Logger::from_env(None)?.init()?;`.

```toml
otel-logger = { version = "0.34", features = ["env"] }
```

| Setting | Default | Options |
| --- | --- | --- |
| `LOG_FORMAT` | `compact` | `compact`, `pretty`, `json` |
| `LOG_LEVEL` | `info` | A valid `RUST_LOG` filter takes precedence |
| `LOG_ANSI` | `false` from the environment | Builders default to `true`. JSON disables colors. |
| `LOG_CONSOLE_ENABLED` | `true` | Set to `false` for file-only output |
| `LOG_FILE_ENABLE` | `false` | Set to `true` for hourly files in `./logs` |
| `LOG_OTEL_LOGS_ENABLED` | `false` | Enable the OpenTelemetry log provider |

Set `LOG_SPAN_EVENTS='FMT::NEW|FMT::CLOSE'` to log span creation and closure,
or `LOG_SPAN_EVENTS='FMT::NONE'` to omit both.

## OTLP export

Without an endpoint, tracing and metrics work locally. To export to a gRPC
collector, set these variables before startup. Standard `OTEL_*` settings
work with or without the `env` feature.

```sh
export OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:4317
export OTEL_EXPORTER_OTLP_PROTOCOL=grpc
```

## Guides

- [Axum request tracing](../axum-otel/README.md#quick-start)
- [Logger configuration and file rotation](../../docs/logger.md#environment-mapping)
- [OTLP settings and shutdown](../../docs/otlp.md)
- [API reference](https://docs.rs/otel-logger) and [migration from `tracing-otel`](../../docs/migration.md#splitting-tracing-otel)

## License

[MIT](../../LICENSE-MIT) or [Apache-2.0](../../LICENSE-APACHE).
