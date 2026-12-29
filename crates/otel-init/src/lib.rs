//! # otel-init
//!
//! Build OpenTelemetry providers with OTLP export and manage their lifetime
//! with [`OtelGuard`]. Enable the `subscriber` feature to install a global
//! `tracing` subscriber with `init_tracing_subscriber`.
//!
//! For application logging, use `otel_logger::Logger::init` or
//! `otel_logger::setup_tracing` for custom layers. Both handle cleanup if a
//! later provider fails to initialize.
//!
//! ## Provider setup
//!
//! Attach each provider to the guard before starting the next fallible step.
//! If a later initializer returns an error, `?` drops the guard and shuts down
//! the providers already attached. Waiting until all three initializers succeed
//! can leave globally registered providers running after an error.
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
//! Omit the last call to skip OpenTelemetry logs. This example sets up providers
//! only. It does not install a `tracing` subscriber. Shutdown does not restore
//! previous global registrations.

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
