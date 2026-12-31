use crate::guard::OtelGuard;
use anyhow::{Context, Result};
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_appender_tracing::layer::{OpenTelemetryTracingBridge, TracingSpanAttributes};
use opentelemetry_sdk::{
    logs::SdkLoggerProvider, metrics::SdkMeterProvider, trace::SdkTracerProvider,
};
use tracing::Level;
use tracing_subscriber::{
    EnvFilter, Layer, Registry, layer::SubscriberExt, util::SubscriberInitExt,
};

pub type BoxLayer = Box<dyn Layer<Registry> + Sync + Send>;

const ALLOWED_LOG_FIELDS: [&str; 4] = [
    "http.request.method",
    "url.path",
    "http.route",
    "request_id",
];

/// Creates the OpenTelemetry metrics layer.
fn init_metrics_layer(provider: &SdkMeterProvider) -> BoxLayer {
    tracing_opentelemetry::MetricsLayer::new(provider.clone()).boxed()
}

/// Creates the OpenTelemetry trace layer for the named instrumentation scope.
fn init_trace_layer(provider: &SdkTracerProvider, name: &str) -> BoxLayer {
    let tracer = provider.tracer(name.to_string());
    tracing_opentelemetry::OpenTelemetryLayer::new(tracer).boxed()
}

/// Creates the OpenTelemetry log layer with selected fields from active spans.
fn init_log_layer(provider: &SdkLoggerProvider) -> BoxLayer {
    OpenTelemetryTracingBridge::builder(provider)
        .with_tracing_span_attributes(TracingSpanAttributes::allowlist(ALLOWED_LOG_FIELDS))
        .build()
        .boxed()
}

/// Creates an environment filter for tracing based on the given level.
///
/// This function attempts to create a filter from environment variables first,
/// falling back to the provided level if no environment configuration is found.
///
/// # Arguments
///
/// * `level` - The default tracing level to use if no environment configuration is found
///
/// # Examples
///
/// ```rust
/// use otel_init::init_env_filter;
/// use tracing::Level;
///
/// let filter = init_env_filter(&Level::INFO);
/// ```
pub fn init_env_filter(level: &Level) -> EnvFilter {
    EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(level.to_string()))
}

/// Install the global tracing subscriber and take ownership of provider shutdown.
///
/// With a logger provider, exported logs inherit `http.request.method`, `url.path`,
/// `http.route` and `request_id` when present on active tracing spans.
///
/// Returns an error if installation fails, including when a global subscriber
/// already exists. The supplied providers are shut down on failure. Global
/// registrations are not rolled back; installation is not transactional.
///
/// # Example
///
/// If you already have SDK providers, move them into this function once.
/// Until that call, you are responsible for cleanup if provider construction
/// fails. Do not keep a second guard for the same providers. On success, keep
/// the returned guard alive until application shutdown.
///
/// ```rust,no_run
/// use otel_init::{
///     OtelGuard, init_env_filter, init_tracing_subscriber,
///     opentelemetry_sdk::{logs::SdkLoggerProvider, metrics::SdkMeterProvider, trace::SdkTracerProvider},
/// };
/// use tracing::Level;
///
/// fn install(
///     tracer: SdkTracerProvider,
///     meter: SdkMeterProvider,
///     logger: Option<SdkLoggerProvider>,
/// ) -> anyhow::Result<OtelGuard> {
///     init_tracing_subscriber(
///         "my-service",
///         init_env_filter(&Level::INFO),
///         vec![Box::new(tracing_subscriber::fmt::layer())],
///         tracer,
///         meter,
///         logger,
///     )
/// }
/// ```
pub fn init_tracing_subscriber(
    name: &str,
    env_filter: EnvFilter,
    mut layers: Vec<BoxLayer>,
    tracer_provider: SdkTracerProvider,
    meter_provider: SdkMeterProvider,
    logger_provider: Option<SdkLoggerProvider>,
) -> Result<OtelGuard> {
    layers.push(init_metrics_layer(&meter_provider));
    layers.push(init_trace_layer(&tracer_provider, name));
    if let Some(provider) = &logger_provider {
        layers.push(init_log_layer(provider));
    }

    let guard = OtelGuard::new(Some(tracer_provider), Some(meter_provider), logger_provider);
    tracing_subscriber::registry()
        .with(layers)
        .with(env_filter)
        .try_init()
        .context("Failed to install global tracing subscriber")?;
    Ok(guard)
}
