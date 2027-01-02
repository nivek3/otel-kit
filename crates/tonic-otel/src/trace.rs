use std::{
    sync::Arc,
    task::{Context, Poll},
};

use http::{Request, Response};
use http_body::Body;
use opentelemetry::{Context as OtelContext, metrics::Histogram};
use tower::{BoxError, Service};

use crate::{
    ResponseBody, ResponseFuture, SpanKind, classifier::Classifier, layer::ClientTarget,
    metrics::Timer, request, span,
};

/// A Tower service that traces one RPC per call, including the response stream.
/// Service and body errors use [`tower::BoxError`] so fallible layers compose.
#[derive(Clone, Debug)]
pub struct TraceService<S> {
    pub(crate) inner: S,
    pub(crate) target: Option<ClientTarget>,
    pub(crate) methods: &'static [&'static str],
    pub(crate) duration_histogram: Option<Histogram<f64>>,
}

impl<S> TraceService<S> {
    /// Borrow the wrapped service.
    pub fn get_ref(&self) -> &S {
        &self.inner
    }

    /// Mutably borrow the wrapped service.
    pub fn get_mut(&mut self) -> &mut S {
        &mut self.inner
    }

    /// Remove the tracing middleware and return the wrapped service.
    pub fn into_inner(self) -> S {
        self.inner
    }
}

impl<S, B: 'static, R> Service<Request<B>> for TraceService<S>
where
    S: Service<Request<B>, Response = Response<R>>,
    S::Error: Into<BoxError>,
    R: Body,
    R::Error: Into<BoxError>,
{
    type Response = Response<ResponseBody<R>>;
    type Error = BoxError;
    type Future = ResponseFuture<S::Future>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx).map_err(Into::into)
    }

    fn call(&mut self, mut request: Request<B>) -> Self::Future {
        let target = self.target.as_ref();
        let kind = match target {
            Some(_) => SpanKind::Client,
            None => SpanKind::Server,
        };
        let method = request::method_name(kind, self.methods, &request);
        // Include span creation in the duration, then move the method into metrics.
        let mut timer = self.duration_histogram.as_ref().map(Timer::start);
        let (span, fallback_context) = span::start_span(kind, target, &mut request, &method);
        let span = Arc::new(span);
        if let Some(timer) = &mut timer {
            timer.record_request(method, target);
        }
        let deadline = target.and_then(|_| request::prepare_client(&mut request, &span));
        let classifier = Classifier::new(kind, deadline);
        let _context = fallback_context.clone().map(OtelContext::attach);
        let future = span.in_scope(|| self.inner.call(request));
        ResponseFuture::new(future, span, fallback_context, classifier, timer)
    }
}
