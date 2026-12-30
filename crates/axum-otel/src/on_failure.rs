use otel_http::dyn_event;
use tower_http::{classify::ServerErrorsFailureClass, trace::OnFailure};
use tracing::Level;

/// An implementor of [`OnFailure`] which records the failure status code.
///
/// Original implementation from [tower-http](https://github.com/tower-rs/tower-http/blob/main/tower-http/src/trace/on_failure.rs).
///
/// Marks the span as an error before emitting the failure event, even if the
/// event is filtered out. For 5xx responses, `error.type` is the status code
/// as a string. Service and response-body errors use `_OTHER` and record the
/// error message as `otel.status_description`.
///
/// Use [`crate::trace_layer`] to classify body read errors.
/// `TraceLayer::new_for_http()` finishes classification at the headers.
///
/// # Example
///
/// ```rust
/// use axum_otel::{AxumOtelOnFailure, Level};
///
/// let layer = axum_otel::trace_layer()
///     .on_failure(AxumOtelOnFailure::new().level(Level::WARN));
/// ```
#[derive(Clone, Copy, Debug)]
pub struct AxumOtelOnFailure {
    level: Level,
}

impl Default for AxumOtelOnFailure {
    fn default() -> Self {
        Self {
            level: Level::ERROR,
        }
    }
}

impl AxumOtelOnFailure {
    /// Create a new `DefaultOnFailure`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the [`Level`] used for [tracing events].
    ///
    /// Defaults to [`Level::ERROR`].
    ///
    /// [tracing events]: https://docs.rs/tracing/latest/tracing/#events
    pub fn level(mut self, level: Level) -> Self {
        self.level = level;
        self
    }
}

impl OnFailure<ServerErrorsFailureClass> for AxumOtelOnFailure {
    fn on_failure(
        &mut self,
        failure_classification: ServerErrorsFailureClass,
        latency: std::time::Duration,
        span: &tracing::Span,
    ) {
        match &failure_classification {
            ServerErrorsFailureClass::StatusCode(status) if status.is_server_error() => {
                tracing::record_all!(
                    span,
                    otel.status_code = "ERROR",
                    error.type = status.as_str()
                );
            }
            ServerErrorsFailureClass::Error(error) => {
                // tracing-opentelemetry applies the last status field in the batch.
                tracing::record_all!(
                    span,
                    otel.status_code = "ERROR",
                    otel.status_description = error.as_str(),
                    error.type = "_OTHER"
                );
            }
            _ => {}
        }

        dyn_event!(
            self.level,
            classification = %failure_classification,
            latency = i64::try_from(latency.as_millis()).unwrap_or(i64::MAX),
            "response failed"
        );
    }
}
