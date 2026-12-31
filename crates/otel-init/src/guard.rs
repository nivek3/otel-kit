use anyhow::Result;
use opentelemetry_sdk::{
    error::OTelSdkError, logs::SdkLoggerProvider, metrics::SdkMeterProvider,
    trace::SdkTracerProvider,
};
use tracing::warn;

/// Owns shutdown for the providers attached to this guard.
///
/// Attach each provider as soon as it is built. If a later step returns early
/// with `?`, the guard shuts down the providers it already holds. Keep the
/// guard alive for as long as the application uses those providers.
/// Bind it to a name such as `_guard`. Using `let _ = ...` drops it immediately
/// without triggering `unused_must_use`.
///
/// Set each provider only once. Replacing one drops the previous handle
/// without explicitly shutting it down. Other handles can keep it alive.
///
/// Dropping the guard attempts shutdown in tracer, meter, logger order and
/// logs failures. Use [`Self::shutdown`] to receive errors. Neither path
/// restores previous global registrations.
///
/// The guard cannot be cloned.
///
/// ```compile_fail
/// use otel_init::OtelGuard;
///
/// let guard = OtelGuard::new(None, None, None);
/// let _duplicate = guard.clone();
/// ```
#[must_use = "keep this guard alive to prevent early provider shutdown"]
#[derive(Debug)]
pub struct OtelGuard {
    tracer_provider: Option<SdkTracerProvider>,
    meter_provider: Option<SdkMeterProvider>,
    logger_provider: Option<SdkLoggerProvider>,
}

impl OtelGuard {
    /// Take responsibility for shutting down the supplied providers.
    /// Pass three `None` values to start with an empty guard.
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

    /// Transfer tracer shutdown to this guard. Call only if no tracer is attached.
    pub fn with_tracer_provider(mut self, tracer_provider: SdkTracerProvider) -> Self {
        self.tracer_provider = Some(tracer_provider);
        self
    }

    /// Transfer meter shutdown to this guard. Call only if no meter is attached.
    pub fn with_meter_provider(mut self, meter_provider: SdkMeterProvider) -> Self {
        self.meter_provider = Some(meter_provider);
        self
    }

    /// Transfer logger shutdown to this guard. Call only if no logger is attached.
    pub fn with_logger_provider(mut self, logger_provider: SdkLoggerProvider) -> Self {
        self.logger_provider = Some(logger_provider);
        self
    }

    /// Shuts down each attached provider, continuing after individual failures.
    ///
    /// # Errors
    ///
    /// Returns one error listing each failed provider and its shutdown error.
    pub fn shutdown(mut self) -> Result<()> {
        let mut errors = Vec::new();
        self.shutdown_providers(|provider, err| {
            errors.push(format!("{provider} ({err:?})"));
        });

        anyhow::ensure!(
            errors.is_empty(),
            "Failed to shut down {}",
            errors.join("; ")
        );
        Ok(())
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
            warn!("Failed to shut down {provider} provider: {err:?}");
        });
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Context;
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::meter_fails(None, "meter failed")]
    #[case::logger_fails(Some(SdkMeterProvider::builder().build()), "logger failed")]
    fn failed_init_shuts_down_attached_providers(
        #[case] meter: Option<SdkMeterProvider>,
        #[case] expected: &str,
    ) {
        let tracer = SdkTracerProvider::builder().build();
        let init = |logger: Result<SdkLoggerProvider>| -> Result<OtelGuard> {
            Ok(OtelGuard::new(None, None, None)
                .with_tracer_provider(tracer.clone())
                .with_meter_provider(meter.clone().context("meter failed")?)
                .with_logger_provider(logger?))
        };

        let error = init(Err(anyhow::anyhow!("logger failed"))).unwrap_err();
        assert_eq!(error.to_string(), expected);
        assert!(matches!(
            tracer.shutdown(),
            Err(OTelSdkError::AlreadyShutdown)
        ));
        if let Some(meter) = meter {
            assert!(matches!(
                meter.shutdown(),
                Err(OTelSdkError::AlreadyShutdown)
            ));
        }
    }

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
            "Failed to shut down tracer (AlreadyShutdown); meter (AlreadyShutdown)"
        );
        assert!(matches!(
            logger.shutdown(),
            Err(OTelSdkError::AlreadyShutdown)
        ));
    }

    #[rstest]
    fn drop_shuts_down_each_live_provider(#[values(true, false)] logs: bool) {
        let tracer = SdkTracerProvider::builder().build();
        let meter = SdkMeterProvider::builder().build();
        let logger = logs.then(|| SdkLoggerProvider::builder().build());
        drop(OtelGuard::new(
            Some(tracer.clone()),
            Some(meter.clone()),
            logger.clone(),
        ));
        assert!(matches!(
            tracer.shutdown(),
            Err(OTelSdkError::AlreadyShutdown)
        ));
        assert!(matches!(
            meter.shutdown(),
            Err(OTelSdkError::AlreadyShutdown)
        ));
        if let Some(logger) = logger {
            assert!(matches!(
                logger.shutdown(),
                Err(OTelSdkError::AlreadyShutdown)
            ));
        }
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
                .map(|name| format!("Failed to shut down {name} provider: AlreadyShutdown"))
        );
    }
}
