use anyhow::Result;
use opentelemetry_sdk::{
    error::OTelSdkError, logs::SdkLoggerProvider, metrics::SdkMeterProvider,
    trace::SdkTracerProvider,
};
use tracing::warn;

/// A guard that holds the tracer provider, meter provider, and logger provider and ensures proper cleanup.
///
/// The guard has unique ownership of provider shutdown and cannot be cloned.
///
/// ```compile_fail
/// use otel_init::OtelGuard;
///
/// let guard = OtelGuard::new(None, None, None);
/// let _duplicate = guard.clone();
/// ```
#[derive(Debug)]
pub struct OtelGuard {
    tracer_provider: Option<SdkTracerProvider>,
    meter_provider: Option<SdkMeterProvider>,
    logger_provider: Option<SdkLoggerProvider>,
}

impl OtelGuard {
    /// Create a new guard with the given providers
    pub fn new(
        tracer_provider: Option<SdkTracerProvider>,
        meter_provider: Option<SdkMeterProvider>,
        logger_provider: Option<SdkLoggerProvider>,
    ) -> Self {
        Self {
            tracer_provider,
            meter_provider,
            logger_provider,
        }
    }

    // Set the tracer provider
    pub fn with_tracer_provider(mut self, tracer_provider: SdkTracerProvider) -> Self {
        self.tracer_provider = Some(tracer_provider);
        self
    }

    // Set the meter provider
    pub fn with_meter_provider(mut self, meter_provider: SdkMeterProvider) -> Self {
        self.meter_provider = Some(meter_provider);
        self
    }

    // Set the logger provider
    pub fn with_logger_provider(mut self, logger_provider: SdkLoggerProvider) -> Self {
        self.logger_provider = Some(logger_provider);
        self
    }

    /// Manually shutdown all providers
    ///
    /// This method attempts to shut down all providers, even if some fail.
    pub fn shutdown(mut self) -> Result<()> {
        let mut errors = Vec::new();
        self.shutdown_providers(|_, err| errors.push(err));

        match errors.is_empty() {
            true => Ok(()),
            false => Err(anyhow::anyhow!(
                "Failed to shutdown some providers: {errors:?}"
            )),
        }
    }

    fn shutdown_providers(&mut self, mut on_error: impl FnMut(&'static str, OTelSdkError)) {
        if let Some(tracer) = self.tracer_provider.take()
            && let Err(err) = tracer.shutdown()
        {
            on_error("tracer", err);
        }
        if let Some(meter) = self.meter_provider.take()
            && let Err(err) = meter.shutdown()
        {
            on_error("meter", err);
        }
        if let Some(logger) = self.logger_provider.take()
            && let Err(err) = logger.shutdown()
        {
            on_error("logger", err);
        }
    }
}

impl Drop for OtelGuard {
    fn drop(&mut self) {
        self.shutdown_providers(|provider, err| {
            warn!("Failed to shutdown {provider} provider: {err:?}");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed_guard() -> OtelGuard {
        let tracer = SdkTracerProvider::builder().build();
        let meter = SdkMeterProvider::builder().build();
        let logger = SdkLoggerProvider::builder().build();
        tracer.shutdown().unwrap();
        meter.shutdown().unwrap();
        logger.shutdown().unwrap();
        OtelGuard::new(Some(tracer), Some(meter), Some(logger))
    }

    #[test]
    fn provider_errors_are_reported_once_in_order() {
        let mut guard = closed_guard();
        let mut names = Vec::new();
        guard.shutdown_providers(|name, _| names.push(name));
        assert_eq!(names, ["tracer", "meter", "logger"]);
        guard.shutdown_providers(|_, _| panic!("provider was shut down twice"));
    }

    #[test]
    fn shutdown_collects_errors_and_still_closes_the_logger() {
        OtelGuard::new(None, None, None).shutdown().unwrap();
        let logger = SdkLoggerProvider::builder().build();
        let guard = closed_guard().with_logger_provider(logger.clone());
        assert_eq!(
            guard.shutdown().unwrap_err().to_string(),
            "Failed to shutdown some providers: [AlreadyShutdown, AlreadyShutdown]"
        );
        assert!(matches!(
            logger.shutdown(),
            Err(OTelSdkError::AlreadyShutdown)
        ));
    }

    #[test]
    fn drop_shuts_down_each_live_provider() {
        let tracer = SdkTracerProvider::builder().build();
        let meter = SdkMeterProvider::builder().build();
        let logger = SdkLoggerProvider::builder().build();
        drop(OtelGuard::new(
            Some(tracer.clone()),
            Some(meter.clone()),
            Some(logger.clone()),
        ));
        assert!(matches!(
            tracer.shutdown(),
            Err(OTelSdkError::AlreadyShutdown)
        ));
        assert!(matches!(
            meter.shutdown(),
            Err(OTelSdkError::AlreadyShutdown)
        ));
        assert!(matches!(
            logger.shutdown(),
            Err(OTelSdkError::AlreadyShutdown)
        ));
    }

    #[cfg(feature = "subscriber")]
    #[test]
    fn drop_warns_for_each_failure_in_provider_order() {
        use std::sync::{Arc, Mutex};
        use tracing_subscriber::prelude::*;

        #[derive(Clone, Default)]
        struct Warnings(Arc<Mutex<Vec<String>>>);

        impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Warnings {
            fn on_event(
                &self,
                event: &tracing::Event<'_>,
                _: tracing_subscriber::layer::Context<'_, S>,
            ) {
                if *event.metadata().level() == tracing::Level::WARN
                    && event.metadata().target() == module_path!().trim_end_matches("::tests")
                {
                    event.record(
                        &mut |field: &tracing::field::Field, value: &dyn std::fmt::Debug| {
                            if field.name() == "message" {
                                self.0.lock().unwrap().push(format!("{value:?}"));
                            }
                        },
                    );
                }
            }
        }

        let guard = closed_guard();
        let warnings = Warnings::default();
        tracing::subscriber::with_default(
            tracing_subscriber::registry().with(warnings.clone()),
            || drop(guard),
        );
        assert_eq!(
            *warnings.0.lock().unwrap(),
            ["tracer", "meter", "logger"]
                .map(|name| format!("Failed to shutdown {name} provider: AlreadyShutdown"))
        );
    }
}
