# otel-init

Build OpenTelemetry trace, metric and log providers with optional OTLP export.
`OtelGuard` shuts them down when it goes out of scope. For application logging
with console or file output, see [`otel-logger`](../otel-logger/README.md).

## Provider setup

```toml
[dependencies]
otel-init = "0.34"
anyhow = "1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Attach each provider as it is built. If the next step fails, `?` drops
the guard and shuts down the providers it already owns.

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

## W3C Trace Context

`init_tracer_provider()` registers the SDK's `TraceContextPropagator` globally,
even without an OTLP endpoint. `otel_logger::Logger::init()` calls this initializer,
so `axum-otel` can extract `traceparent` and `tracestate` without extra setup.

Register custom or composite propagators **after** `init_tracer_provider()`
or `Logger::init()` to avoid overwriting them.

If you build your own tracer provider, `init_tracing_subscriber()` leaves the
global propagator unchanged. To enable W3C propagation, register it once at
startup unless your application already has a compatible propagator.

```rust
use otel_init::{
    opentelemetry::global,
    opentelemetry_sdk::propagation::TraceContextPropagator,
};

global::set_text_map_propagator(TraceContextPropagator::new());
```

## With a tracing subscriber

Enable `otel-init`'s `subscriber` feature and add `tracing = "0.1"` and
`tracing-subscriber = "0.3"`. If you already have providers, pass them
directly to `init_tracing_subscriber` and keep the returned guard alive.
Only one guard should own each provider.

With a log provider, exported logs inherit `http.request.method`, `url.path`,
`http.route` and `request_id` from active tracing spans when present.
The bridge uses the appender's experimental `with_tracing_span_attributes`
API with a fixed allowlist. Console and file formatting are unchanged.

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

The first argument names the tracer's instrumentation scope. Set
`OTEL_SERVICE_NAME` or an explicit `service.name` resource attribute to name
the service.

## OTLP export

Without an endpoint, providers stay local. To export traces to a gRPC receiver,
set these variables before starting the application.

```sh
export OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=http://localhost:4317
export OTEL_EXPORTER_OTLP_TRACES_PROTOCOL=grpc
```

Use `OTEL_EXPORTER_OTLP_ENDPOINT` and `OTEL_EXPORTER_OTLP_PROTOCOL` for all
configured signals. Supported protocols are `grpc`, `http/protobuf` and `http/json`.

See [export, sampling and resource settings](../../docs/otlp.md),
the [API reference](https://docs.rs/otel-init) and the
[migration from `tracing-opentelemetry-extra`](CHANGELOG.md).

## License

[MIT](../../LICENSE-MIT) or [Apache-2.0](../../LICENSE-APACHE).
