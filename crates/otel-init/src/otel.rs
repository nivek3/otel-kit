//! OpenTelemetry integration for tracing.
//!
//! This module provides utilities for initializing and configuring OpenTelemetry
//! tracing and metrics in your application. It includes functions for:
//!
//! - Configuring resource attributes
//! - Initializing tracer and meter providers
use anyhow::{Context, Result};
use opentelemetry::global;
use opentelemetry_otlp::{
    OTEL_EXPORTER_OTLP_ENDPOINT, OTEL_EXPORTER_OTLP_LOGS_ENDPOINT,
    OTEL_EXPORTER_OTLP_METRICS_ENDPOINT, OTEL_EXPORTER_OTLP_TRACES_ENDPOINT,
};
use opentelemetry_sdk::{
    Resource, logs::SdkLoggerProvider, metrics::SdkMeterProvider,
    propagation::TraceContextPropagator, trace::SdkTracerProvider,
};
use std::env::var;

/// Check whether an OTLP exporter should be enabled for a signal.
///
/// A signal-specific endpoint enables only that signal, while
/// `OTEL_EXPORTER_OTLP_ENDPOINT` enables all signals. Empty or whitespace-only
/// endpoint values are treated as unset.
///
/// # Arguments
///
/// * `endpoint_env` - The signal-specific endpoint environment variable to
///   check.
///
/// # Returns
///
/// `true` if either the signal-specific endpoint or the global OTLP endpoint is
/// configured with a non-empty value.
fn exporter_enabled(endpoint_env: &str) -> bool {
    exporter_enabled_with(endpoint_env, |key| var(key).ok())
}

fn exporter_enabled_with(signal: &str, lookup: impl Fn(&str) -> Option<String>) -> bool {
    [signal, OTEL_EXPORTER_OTLP_ENDPOINT]
        .into_iter()
        .any(|key| lookup(key).is_some_and(|value| !value.trim().is_empty()))
}

/// Initialize a tracer provider for OpenTelemetry tracing.
///
/// # Arguments
///
/// * `resource` - The OpenTelemetry resource to use.
///
/// Sampling is configured by the SDK using `OTEL_TRACES_SAMPLER` and
/// `OTEL_TRACES_SAMPLER_ARG`. Without configuration, its default is
/// `parentbased_always_on`.
///
/// # Errors
///
/// Returns an error if the span exporter cannot be built. When no OTLP endpoint
/// is configured, or the endpoint env var is empty, the provider is still
/// initialized without an exporter.
///
/// # Examples
///
/// ```rust
/// use otel_init::{get_resource, init_tracer_provider};
/// use opentelemetry::KeyValue;
///
/// #[tokio::main]
/// async fn main() -> anyhow::Result<()> {
///     let resource = get_resource(&[]);
///     let tracer_provider = init_tracer_provider(&resource)?;
///     Ok(())
/// }
/// ```
pub fn init_tracer_provider(resource: &Resource) -> Result<SdkTracerProvider> {
    let builder = SdkTracerProvider::builder().with_resource(resource.clone());

    let tracer_provider = if exporter_enabled(OTEL_EXPORTER_OTLP_TRACES_ENDPOINT) {
        let exporter = opentelemetry_otlp::SpanExporter::builder()
            .build()
            .context("Failed to build OTLP span exporter")?;
        builder.with_batch_exporter(exporter).build()
    } else {
        builder.build()
    };

    global::set_text_map_propagator(TraceContextPropagator::new());
    global::set_tracer_provider(tracer_provider.clone());

    Ok(tracer_provider)
}

/// Initialize a meter provider for OpenTelemetry metrics.
///
/// # Arguments
///
/// * `resource` - The OpenTelemetry resource to use.
///
/// The SDK reads `OTEL_METRIC_EXPORT_INTERVAL` in milliseconds, defaulting to
/// 60 seconds when the variable is unset or invalid.
///
/// # Errors
///
/// Returns an error if the metric exporter cannot be built. When no OTLP
/// endpoint is configured, or the endpoint env var is empty, the provider is
/// still initialized without a periodic exporter.
///
/// # Examples
///
/// ```rust
/// use otel_init::{get_resource, init_meter_provider};
/// use opentelemetry::KeyValue;
///
/// #[tokio::main]
/// async fn main() -> anyhow::Result<()> {
///     let resource = get_resource(&[]);
///     let meter_provider = init_meter_provider(&resource)?;
///     Ok(())
/// }
/// ```
pub fn init_meter_provider(resource: &Resource) -> Result<SdkMeterProvider> {
    let builder = SdkMeterProvider::builder().with_resource(resource.clone());

    let meter_provider = if exporter_enabled(OTEL_EXPORTER_OTLP_METRICS_ENDPOINT) {
        let exporter = opentelemetry_otlp::MetricExporter::builder()
            .build()
            .context("Failed to build OTLP metric exporter")?;
        builder.with_periodic_exporter(exporter).build()
    } else {
        builder.build()
    };

    global::set_meter_provider(meter_provider.clone());

    Ok(meter_provider)
}

/// Initialize a logger provider for OpenTelemetry logs.
///
/// # Arguments
///
/// * `resource` - The OpenTelemetry resource to use.
///
/// # Errors
///
/// Returns an error if the log exporter cannot be built. When no OTLP endpoint
/// is configured, or the endpoint env var is empty, the provider is still
/// initialized without an exporter.
///
/// # Examples
///
/// ```rust
/// use otel_init::{get_resource, init_logger_provider};
/// use opentelemetry::KeyValue;
///
/// #[tokio::main]
/// async fn main() -> anyhow::Result<()> {
///     let resource = get_resource(&[]);
///     let logger_provider = init_logger_provider(&resource)?;
///     Ok(())
/// }
/// ```
pub fn init_logger_provider(resource: &Resource) -> Result<SdkLoggerProvider> {
    let builder = SdkLoggerProvider::builder().with_resource(resource.clone());

    let logger_provider = if exporter_enabled(OTEL_EXPORTER_OTLP_LOGS_ENDPOINT) {
        let exporter = opentelemetry_otlp::LogExporter::builder()
            .build()
            .context("Failed to build OTLP log exporter")?;
        builder.with_batch_exporter(exporter).build()
    } else {
        builder.build()
    };

    Ok(logger_provider)
}

#[cfg(test)]
mod tests {
    use super::{
        OTEL_EXPORTER_OTLP_ENDPOINT as GLOBAL, OTEL_EXPORTER_OTLP_LOGS_ENDPOINT as LOGS,
        OTEL_EXPORTER_OTLP_METRICS_ENDPOINT as METRICS,
        OTEL_EXPORTER_OTLP_TRACES_ENDPOINT as TRACES, exporter_enabled_with,
    };

    const SIGNALS: [&str; 3] = [TRACES, METRICS, LOGS];

    #[test]
    fn missing_and_blank_endpoints_disable_exporters() {
        for signal in SIGNALS {
            assert!(!exporter_enabled_with(signal, |_| None));
            assert!(!exporter_enabled_with(signal, |key| {
                Some(if key == GLOBAL { "  " } else { "" }.to_owned())
            }));
        }
    }

    #[test]
    fn global_endpoint_enables_missing_or_blank_signals() {
        for signal in SIGNALS {
            for local in [None, Some("  ")] {
                assert!(exporter_enabled_with(signal, |key| {
                    if key == GLOBAL {
                        Some("http://localhost:4317".to_owned())
                    } else {
                        local.map(str::to_owned)
                    }
                }));
            }
        }
    }

    #[test]
    fn signal_endpoint_enables_only_its_own_exporter() {
        for configured in SIGNALS {
            for signal in SIGNALS {
                let enabled = exporter_enabled_with(signal, |key| {
                    (key == configured).then(|| "http://localhost:4318".to_owned())
                });
                assert_eq!(enabled, signal == configured);
            }
        }
    }

    #[test]
    fn configured_signal_skips_global_lookup() {
        assert!(exporter_enabled_with(TRACES, |key| {
            assert_eq!(key, TRACES);
            Some("http://localhost:4318".to_owned())
        }));
    }
}
