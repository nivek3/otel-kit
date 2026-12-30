#![deny(unsafe_code)]
#![warn(
    missing_docs,
    missing_debug_implementations,
    missing_copy_implementations,
    trivial_casts,
    trivial_numeric_casts,
    unused_import_braces,
    unused_qualifications
)]
//! Console and file logging with OpenTelemetry tracing, metrics and optional log export.
//!
//! [`Logger`] installs a global subscriber and the W3C Trace Context propagator.
//! Initialize once per process and keep the [`LoggerGuard`] alive until shutdown.
//! No collector is required for local logs or trace IDs.
//!
//! ## Quick start
//!
//! ```rust
//! use otel_logger::{LogFormat, Logger};
//!
//! #[tokio::main]
//! async fn main() -> anyhow::Result<()> {
//!     let _guard = Logger::new("inventory")
//!         .with_format(LogFormat::Json)
//!         .init()?;
//!
//!     tracing::info!(items = 42, "inventory loaded");
//!     Ok(())
//! }
//! ```
//!
//! Dropping the guard shuts down the providers automatically.
//!
//! ## Configuration
//!
//! - [`Logger::new`] names the instrumentation scope. Set `OTEL_SERVICE_NAME`
//!   to name the service in your tracing backend.
//! - [`Logger::default`] uses compact console output at INFO. A valid `RUST_LOG`
//!   filter takes precedence over [`Logger::with_level`].
//! - Enable `env` for `Logger::from_env(None)` and `LOG_*` settings.
//!   Environment configuration defaults to ANSI off. Builders default to ANSI on.
//! - Configure file rotation with [`LoggerFileAppender`]. Use
//!   [`Logger::with_span_events`] to opt into span creation and closure logs.
//!
//! ## Export
//!
//! Set `OTEL_EXPORTER_OTLP_ENDPOINT` and `OTEL_EXPORTER_OTLP_PROTOCOL` for a
//! collector. [`Logger::with_otel_logs_enabled`] enables the log provider.
//! These settings are independent of console and file output.
//!
//! See the [environment variable reference](https://github.com/nivek3/otel-kit/blob/main/docs/logger.md#environment-mapping)
//! and [Axum example](https://github.com/nivek3/otel-kit/tree/main/examples/otel).

mod config;
mod deserialize;
#[cfg(feature = "env")]
mod env;
mod guard;
mod init;
mod subscriber;

// Re-exports
pub use config::{LogFormat, LogRollingRotation, Logger, LoggerFileAppender};
pub use deserialize::default;
#[cfg(feature = "env")]
pub use env::{init_logger_from_env, init_logging_from_env};
pub use guard::LoggerGuard;
pub use init::{init_logging, init_tracing_from_logger};
pub use otel_init::{BoxLayer, OtelGuard, init_env_filter};
pub use subscriber::{init_layer, setup_tracing};

// Re-export FmtSpan
pub use tracing_subscriber::fmt::format::FmtSpan;

#[cfg(test)]
mod tests;
