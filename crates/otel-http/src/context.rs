//! OpenTelemetry trace context management.

use opentelemetry::{SpanId, TraceId};
use tracing::warn;

use crate::propagation::extract_context_from_headers;

/// The key for the trace id in the span attributes.
pub const TRACE_ID: &str = "trace_id";

/// Returns the `trace_id` of the current span according to the global tracing subscriber.
pub fn current_trace_id() -> TraceId {
    use opentelemetry::trace::TraceContextExt as _;
    use tracing_opentelemetry::OpenTelemetrySpanExt as _;
    tracing::Span::current()
        .context()
        .span()
        .span_context()
        .trace_id()
}

/// Returns the `span_id` of the current span according to the global tracing subscriber.
pub fn current_span_id() -> SpanId {
    use opentelemetry::trace::TraceContextExt as _;
    use tracing_opentelemetry::OpenTelemetrySpanExt as _;
    tracing::Span::current()
        .context()
        .span()
        .span_context()
        .span_id()
}

/// Set the parent span for the current span and record the trace id.
pub fn set_otel_parent(headers: &http::HeaderMap, span: &tracing::Span) {
    use opentelemetry::trace::TraceContextExt as _;
    use tracing_opentelemetry::{OpenTelemetrySpanExt as _, SetParentError};
    if span.is_disabled() {
        return;
    }
    let remote_context = extract_context_from_headers(headers);
    match span.set_parent(remote_context) {
        Ok(()) => {}
        Err(SetParentError::LayerNotFound | SetParentError::SpanDisabled) => return,
        Err(e) => warn!("Failed to set parent on span: {:?}", e),
    }

    let trace_id = span.context().span().span_context().trace_id();
    span.record(TRACE_ID, tracing::field::display(trace_id));
}

#[cfg(test)]
mod tests {
    use super::*;
    use opentelemetry::global;
    use opentelemetry::trace::TraceContextExt as _;
    use opentelemetry::trace::TracerProvider as _;
    use opentelemetry_sdk::propagation::TraceContextPropagator;
    use opentelemetry_sdk::trace::{InMemorySpanExporter, Sampler, SdkTracerProvider};
    use tracing::{Level, Span};
    use tracing_opentelemetry::OpenTelemetrySpanExt as _;
    use tracing_subscriber::layer::SubscriberExt;

    fn with_tracing(test: impl FnOnce()) {
        global::set_text_map_propagator(TraceContextPropagator::new());
        let provider = SdkTracerProvider::builder()
            .with_sampler(Sampler::AlwaysOn)
            .with_simple_exporter(InMemorySpanExporter::default())
            .build();
        let tracer = provider.tracer(env!("CARGO_CRATE_NAME"));
        let subscriber =
            tracing_subscriber::registry().with(tracing_opentelemetry::layer().with_tracer(tracer));
        tracing::subscriber::with_default(subscriber, test);
        provider.shutdown().unwrap();
    }

    fn create_span() -> Span {
        tracing::span!(Level::INFO, "test_span")
    }

    #[test]
    fn disabled_spans_and_missing_otel_layer_are_silent() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        use tracing_subscriber::{Layer, filter::LevelFilter, layer::Context};

        struct CountUpdates(Arc<AtomicUsize>);
        impl<S: tracing::Subscriber> Layer<S> for CountUpdates {
            fn on_event(&self, _: &tracing::Event<'_>, _: Context<'_, S>) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }

            fn on_record(
                &self,
                _: &tracing::span::Id,
                _: &tracing::span::Record<'_>,
                _: Context<'_, S>,
            ) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }

        let updates = Arc::new(AtomicUsize::new(0));
        let subscriber = tracing_subscriber::registry()
            .with(CountUpdates(updates.clone()))
            .with(LevelFilter::WARN);
        tracing::subscriber::with_default(subscriber, || {
            let disabled = tracing::info_span!("disabled", trace_id = tracing::field::Empty);
            assert!(disabled.is_disabled());
            set_otel_parent(&http::HeaderMap::new(), &disabled);

            let without_otel =
                tracing::warn_span!("without_otel", trace_id = tracing::field::Empty);
            assert!(!without_otel.is_disabled());
            set_otel_parent(&http::HeaderMap::new(), &without_otel);
        });
        assert_eq!(updates.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn test_set_otel_parent_without_headers() {
        with_tracing(|| {
            let span = create_span();
            set_otel_parent(&http::HeaderMap::new(), &span);
            assert!(span.context().span().span_context().is_valid());
        });
    }

    #[test]
    fn test_set_otel_parent_with_valid_traceparent() {
        with_tracing(|| {
            let mut headers = http::HeaderMap::new();
            let expected_trace_id = "4bf92f3577b34da6a3ce929d0e0e4736";
            let traceparent = format!("00-{expected_trace_id}-00f067aa0ba902b7-01");
            headers.insert("traceparent", traceparent.parse().unwrap());
            let span = create_span();
            set_otel_parent(&headers, &span);
            let context = span.context();
            assert!(context.span().span_context().is_valid());
            assert_eq!(
                context.span().span_context().trace_id().to_string(),
                expected_trace_id
            );
        });
    }

    #[test]
    fn current_ids_match_the_entered_span() {
        with_tracing(|| {
            let span = create_span();
            let _entered = span.enter();
            let context = span.context();
            let active = context.span();
            let expected = active.span_context();
            assert!(expected.is_valid());
            assert_eq!(current_trace_id(), expected.trace_id());
            assert_eq!(current_span_id(), expected.span_id());
        });
    }
}
