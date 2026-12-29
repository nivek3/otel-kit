use tower_http::{
    classify::SharedClassifier,
    trace::{DefaultOnBodyChunk, DefaultOnEos, DefaultOnRequest, TraceLayer},
};
use tracing::Level;

use crate::{AxumOtelClassifier, AxumOtelOnFailure, AxumOtelOnResponse, AxumOtelSpanCreator};

/// The native Tower HTTP layer returned by [`trace_layer`] before customization.
pub type AxumOtelTraceLayer = TraceLayer<
    SharedClassifier<AxumOtelClassifier>,
    AxumOtelSpanCreator,
    DefaultOnRequest,
    AxumOtelOnResponse,
    DefaultOnBodyChunk,
    DefaultOnEos,
    AxumOtelOnFailure,
>;

/// Builds an Axum request tracing layer with INFO spans, INFO response events,
/// and ERROR failure events.
///
/// The layer marks 5xx responses and service errors as failures immediately.
/// For other responses, a body read error marks the span as failed while
/// preserving the original HTTP status. Dropping a body alone does not mark
/// the span as failed.
///
/// The returned [`TraceLayer`] supports Tower's usual callback overrides.
/// Replacing a callback also replaces the fields or status it records.
///
/// ```rust
/// use axum_otel::{AxumOtelOnFailure, Level, trace_layer};
///
/// let layer = trace_layer()
///     .on_request(())
///     .on_failure(AxumOtelOnFailure::new().level(Level::WARN));
/// ```
pub fn trace_layer() -> AxumOtelTraceLayer {
    TraceLayer::new(SharedClassifier::new(AxumOtelClassifier))
        .make_span_with(AxumOtelSpanCreator::new().level(Level::INFO))
        .on_response(AxumOtelOnResponse::new().level(Level::INFO))
        .on_failure(AxumOtelOnFailure::new())
}
