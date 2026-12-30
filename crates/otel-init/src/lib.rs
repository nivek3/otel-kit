//! OpenTelemetry providers, optional OTLP export and shutdown with [`OtelGuard`].
//!
//! Use [`get_resource`] and the provider initializers for direct SDK access.
//! For console and file logging, see [`otel-logger`](https://docs.rs/otel-logger).
//!
//! ## Provider setup
//!
//! Attach each provider to the guard before the next fallible step. If a later
//! initializer fails, `?` drops the guard and shuts down the providers it owns.
//!
//! ```rust,no_run
//! use otel_init::{
//!     OtelGuard, get_resource, init_logger_provider, init_meter_provider, init_tracer_provider,
//!     opentelemetry::KeyValue,
//! };
//!
//! #[tokio::main]
//! async fn main() -> anyhow::Result<()> {
//!     let resource = get_resource(&[KeyValue::new("service.name", "my-service")]);
//!     let _guard = OtelGuard::new(None, None, None)
//!         .with_tracer_provider(init_tracer_provider(&resource)?)
//!         .with_meter_provider(init_meter_provider(&resource)?)
//!         .with_logger_provider(init_logger_provider(&resource)?);
//!
//!     // Run the application while _guard is in scope.
//!     Ok(())
//! }
//! ```
//!
//! Omit the last call to skip the log provider. Without an OTLP endpoint,
//! providers stay local. Set `OTEL_EXPORTER_OTLP_ENDPOINT` for all signals or
//! `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT` for traces alone.
//!
//! ## W3C Trace Context
//!
//! [`init_tracer_provider`] registers the global tracer provider and W3C
//! `TraceContextPropagator` even without export. Register a custom propagator
//! **after** initialization. Dropping the guard does not restore previous globals.
//!
//! ## Subscriber setup
//!
//! Enable `subscriber` to pass your providers to `init_tracing_subscriber`.
//! It installs the global `tracing` subscriber and returns its own guard.
//! Keep only one guard per provider. If you build providers yourself, configure
//! propagation separately.
//!
//! The subscriber's first argument names the instrumentation scope.
//! Set `OTEL_SERVICE_NAME` or pass `service.name` to [`get_resource`] to name
//! the service.

mod guard;
mod otel;
mod resource;
#[cfg(feature = "subscriber")]
mod subscriber;

// Re-exports
pub use guard::OtelGuard;
pub use otel::{init_logger_provider, init_meter_provider, init_tracer_provider};
pub use resource::get_resource;
#[cfg(feature = "subscriber")]
pub use subscriber::{BoxLayer, init_env_filter, init_tracing_subscriber};

// Re-exports opentelemetry crates
pub use opentelemetry;
pub use opentelemetry_sdk;
pub use tracing_opentelemetry;
