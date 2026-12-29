# otel-init

**Reference:** This crate is mainly organized based on the [official tracing-opentelemetry OTLP example](https://github.com/tokio-rs/tracing-opentelemetry/blob/v0.1.x/examples/opentelemetry-otlp.rs).

This crate provides enhanced OpenTelemetry integration for tracing applications. It's based on the [tracing-opentelemetry examples](https://github.com/tokio-rs/tracing-opentelemetry/blob/v0.1.x/examples/opentelemetry-otlp.rs) and provides a clean, easy-to-use API for setting up OpenTelemetry tracing and metrics.

`otel-init` is the successor to `tracing-opentelemetry-extra`. It is a separate crates.io package, so applications must update both the Cargo dependency name and Rust imports; Cargo cannot migrate the package automatically. See the [changelog](CHANGELOG.md) for the migration steps.

## Features

- Easy OpenTelemetry initialization with OTLP exporter
- Configurable sampling and resource attributes
- Automatic cleanup with guard pattern
- Support for tracing, metrics, and logs
- Clean separation of concerns from other tracing libraries

## OTLP Protocol Configuration

This crate delegates protocol selection to the native OpenTelemetry exporter builders:

```bash
# No OTLP endpoint configured, or configured as an empty string:
# providers are initialized locally, trace IDs are still created, and nothing is exported.
#
# Enable OTLP export for all signals:
export OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:4317

# Or enable one signal only:
export OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=http://localhost:4318/v1/traces

# Default protocol for all signals
export OTEL_EXPORTER_OTLP_PROTOCOL=grpc

# Specify Protocol for Traces, Metrics, and Logs:
export OTEL_EXPORTER_OTLP_TRACES_PROTOCOL=http/protobuf
export OTEL_EXPORTER_OTLP_METRICS_PROTOCOL=http/json
export OTEL_EXPORTER_OTLP_LOGS_PROTOCOL=grpc
```

Supported values: `grpc`, `http/protobuf`, `http/json` (ASCII case-insensitive, without surrounding whitespace).

Default behavior: when no endpoint env vars are set, or endpoint env vars are empty, traces, metrics, and logs are local-only and do not attempt to connect to `localhost:4317`. When an endpoint is configured, protocol selection uses the signal-specific variable, then the global variable, then the SDK feature default. Invalid values fall through to the next source. With this crate's enabled features, the default is `http/json`; set `OTEL_EXPORTER_OTLP_PROTOCOL=grpc` explicitly for a gRPC receiver.

## Quick Start

For application logging, use `otel_logger::Logger::init` or
`otel_logger::setup_tracing` for custom layers. Both handle cleanup if a
later provider fails to initialize.

### Provider setup

```toml
[dependencies]
otel-init = "0.34"
anyhow = "1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Attach each provider to the guard before starting the next fallible step.
If a later initializer returns an error, `?` drops the guard and shuts down
the providers already attached. Waiting until all three initializers succeed
can leave globally registered providers running after an error.

```rust,no_run
use otel_init::{
    OtelGuard, get_resource, init_logger_provider, init_meter_provider, init_tracer_provider,
    opentelemetry::KeyValue,
};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let resource = get_resource(&[KeyValue::new("service.name", "my-service")]);
    let _guard = OtelGuard::new(None, None, None)
        .with_tracer_provider(init_tracer_provider(&resource)?)
        .with_meter_provider(init_meter_provider(&resource)?)
        .with_logger_provider(init_logger_provider(&resource)?);

    // Run the application while _guard is in scope.
    Ok(())
}
```

Omit the last call to skip OpenTelemetry logs. This example sets up providers
only. It does not install a `tracing` subscriber. Shutdown does not restore
previous global registrations.

### With a tracing subscriber

Enable the `subscriber` feature on `otel-init` and add `tracing = "0.1"` and
`tracing-subscriber = "0.3"` to the dependencies above. If subscriber
installation fails, `init_tracing_subscriber` shuts down the supplied providers.

If you already have SDK providers, move them into `init_tracing_subscriber` once.
Until that call, you are responsible for cleanup if provider construction
fails. Do not keep a second guard for the same providers. On success, keep
the returned guard alive until application shutdown.

```rust,no_run
use otel_init::{
    OtelGuard, init_env_filter, init_tracing_subscriber,
    opentelemetry_sdk::{logs::SdkLoggerProvider, metrics::SdkMeterProvider, trace::SdkTracerProvider},
};
use tracing::Level;

fn install(
    tracer: SdkTracerProvider,
    meter: SdkMeterProvider,
    logger: Option<SdkLoggerProvider>,
) -> anyhow::Result<OtelGuard> {
    init_tracing_subscriber(
        "my-service",
        init_env_filter(&Level::INFO),
        vec![Box::new(tracing_subscriber::fmt::layer())],
        tracer,
        meter,
        logger,
    )
}
```

## Configuration

### Sampling

Set `OTEL_TRACES_SAMPLER=parentbased_traceidratio` and
`OTEL_TRACES_SAMPLER_ARG=0.1` to sample 10% of root traces while honoring the
parent's sampling decision. The SDK handles these variables directly.
When `OTEL_TRACES_SAMPLER` is unset, the SDK uses `parentbased_always_on`:
root spans are sampled, and child spans honor their parent's sampling decision.

```rust
// Sampling comes from SDK environment settings or SDK defaults.
let tracer_provider = init_tracer_provider(&resource)?;
```

### Metrics Collection

Set `OTEL_METRIC_EXPORT_INTERVAL` in milliseconds (for example, `30000` for
30 seconds). When unset or invalid, the SDK uses its 60-second default:

```rust
// Collection uses SDK environment settings or SDK defaults.
let meter_provider = init_meter_provider(&resource)?;
```

### Resource Attributes

Add custom attributes to your service:

Resources use `Resource::builder()` defaults, including SDK metadata and
environment detection. Set `OTEL_SERVICE_NAME=my-service` to name the service.
Without a configured service name, the SDK uses `unknown_service:<executable>`.
Explicit attributes override detected attributes, including `service.name`.
See [SDK resource behavior](../../docs/otlp.md#environment-variable-precedence).

```rust
let resource = get_resource(&[
    KeyValue::new("environment", "production"),
    KeyValue::new("version", "1.0.0"),
    KeyValue::new("region", "us-west-2"),
]);
```

## Features

- `subscriber` (opt-in): Enables tracing-subscriber integration

## Examples

See the [examples directory](../../examples/) for more detailed usage examples.

## Contributing

Contributions are welcome! Please feel free to submit a Pull Request.

## License

This project is licensed under either of

* Apache License, Version 2.0, ([LICENSE-APACHE](../../LICENSE-APACHE) or https://www.apache.org/licenses/LICENSE-2.0)
* MIT license ([LICENSE-MIT](../../LICENSE-MIT) or https://opensource.org/licenses/MIT)

at your option.

## Related Crates

- [otel-http](../otel-http/) - Shared HTTP server spans and context propagation
- [otel-logger](../otel-logger/) - Application logging and provider bootstrap
- [axum-otel](../axum-otel/) - Axum web framework integration 
