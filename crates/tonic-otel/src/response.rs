use std::{
    ops::ControlFlow,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, ready},
};

use http::{HeaderMap, Response};
use http_body::{Body, Frame, SizeHint};
use opentelemetry::Context as OtelContext;
use pin_project_lite::pin_project;
use tonic::Status;
use tower::BoxError;
use tracing::Span;

use crate::{
    classifier::{Classifier, ErrorAction, Outcome},
    metrics::Timer,
    span,
    timeout::deadline_status,
};

fn record(span: &Span, timer: Option<Timer>, outcome: Outcome) {
    span::record_outcome(span, outcome);
    // Finish the histogram before a subscriber can block in on_close.
    if let Some(timer) = timer {
        timer.finish(outcome);
    }
}

// A completed future or body has already handed off or consumed its classifier.
fn finish_on_drop(
    span: &mut Option<Arc<Span>>,
    classifier: &mut Option<Classifier>,
    timer: &mut Option<Timer>,
) {
    if let Some((span, classifier)) = span.take().zip(classifier.take()) {
        record(&span, timer.take(), classifier.on_drop());
    }
}

fn finish_on_error(
    span: &Span,
    classifier: Classifier,
    timer: Option<Timer>,
    error: BoxError,
    fallback: &'static str,
) -> Result<Status, BoxError> {
    let (outcome, action) = classifier.on_error(error.as_ref(), fallback);
    record(span, timer, outcome);
    // Only the server can recover a timeout into a wire response. Forward
    // other errors intact, including Status details, metadata and sources.
    match action {
        ErrorAction::Forward => Err(error),
        ErrorAction::ClientTimeout => Err(deadline_status(Some(error)).into()),
        ErrorAction::ServerTimeout => Ok(deadline_status(None)),
    }
}

pin_project! {
    /// Transfers the span, classifier and timer to the response body when the
    /// final gRPC status is still pending, including on unary calls.
    #[derive(Debug)]
    pub struct ResponseFuture<F> {
        #[pin]
        inner: F,
        span: Option<Arc<Span>>,
        fallback_context: Option<OtelContext>,
        classifier: Option<Classifier>,
        timer: Option<Timer>,
    }

    impl<F> PinnedDrop for ResponseFuture<F> {
        fn drop(this: Pin<&mut Self>) {
            let this = this.project();
            finish_on_drop(this.span, this.classifier, this.timer);
        }
    }
}

impl<F> ResponseFuture<F> {
    pub(crate) fn new(
        inner: F,
        span: Arc<Span>,
        fallback_context: Option<OtelContext>,
        classifier: Classifier,
        timer: Option<Timer>,
    ) -> Self {
        Self {
            inner,
            span: Some(span),
            fallback_context,
            classifier: Some(classifier),
            timer,
        }
    }
}

impl<F, B, E> Future for ResponseFuture<F>
where
    F: Future<Output = Result<Response<B>, E>>,
    E: Into<BoxError>,
    B: Body,
{
    type Output = Result<Response<ResponseBody<B>>, BoxError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.project();
        let result = {
            // The context guard is thread-local. Never retain it across Pending.
            let _context = this.fallback_context.clone().map(OtelContext::attach);
            let _guard = this.span.as_deref().map(Span::enter);
            ready!(this.inner.poll(cx))
        };

        // Move the span so retaining a completed future cannot delay its close.
        let (span, classifier) = this
            .span
            .take()
            .zip(this.classifier.take())
            .expect("ResponseFuture polled after completion");
        let fallback_context = this.fallback_context.take();
        let timer = this.timer.take();
        let response = match result {
            Ok(response) => response,
            Err(error) => {
                let status =
                    finish_on_error(&span, classifier, timer, error.into(), "service_error")?;
                return Poll::Ready(Ok(status.into_http()));
            }
        };
        let (span, fallback_context, classifier, timer) = match classifier.on_response(&response) {
            ControlFlow::Break(outcome) => {
                record(&span, timer, outcome);
                (None, None, None, None)
            }
            ControlFlow::Continue(classifier) => {
                (Some(span), fallback_context, Some(classifier), timer)
            }
        };
        Poll::Ready(Ok(response.map(|inner| ResponseBody {
            inner: Some(inner),
            span,
            fallback_context,
            classifier,
            timer,
        })))
    }
}

pin_project! {
    /// Forwards frames, converting a server timeout after headers into final
    /// gRPC trailers. Early drops do not invent a status.
    ///
    /// The default body is empty and immediately reports end of stream.
    /// [`tonic::Status::into_http`] uses it for trailers-only responses.
    #[derive(Debug)]
    pub struct ResponseBody<B> {
        #[pin]
        inner: Option<B>,
        span: Option<Arc<Span>>,
        fallback_context: Option<OtelContext>,
        classifier: Option<Classifier>,
        timer: Option<Timer>,
    }

    impl<B> PinnedDrop for ResponseBody<B> {
        fn drop(this: Pin<&mut Self>) {
            let this = this.project();
            finish_on_drop(this.span, this.classifier, this.timer);
        }
    }
}

impl<B> Default for ResponseBody<B> {
    fn default() -> Self {
        Self {
            inner: None,
            span: None,
            fallback_context: None,
            classifier: None,
            timer: None,
        }
    }
}

impl<B: Body> Body for ResponseBody<B>
where
    B::Error: Into<BoxError>,
{
    type Data = B::Data;
    type Error = BoxError;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        let mut this = self.project();
        let Some(mut inner) = this.inner.as_mut().as_pin_mut() else {
            return Poll::Ready(None);
        };
        let frame = {
            let _context = this.fallback_context.clone().map(OtelContext::attach);
            let _guard = this.span.as_deref().map(Span::enter);
            ready!(inner.as_mut().poll_frame(cx)).map(|frame| frame.map_err(Into::into))
        };
        if matches!(&frame, Some(Ok(data)) if data.is_data() && !inner.is_end_stream()) {
            return Poll::Ready(frame);
        }
        let Some((span, classifier)) = this.span.take().zip(this.classifier.take()) else {
            return Poll::Ready(frame);
        };
        *this.fallback_context = None;
        let timer = this.timer.take();
        match frame {
            Some(Ok(ref frame)) => record(&span, timer, classifier.on_eos(frame.trailers_ref())),
            Some(Err(error)) => {
                let status = finish_on_error(&span, classifier, timer, error, "body_error")?;
                // Headers are already on the wire. Stop polling the timed-out
                // stream and send exactly one terminal status.
                this.inner.set(None);
                let mut trailers = HeaderMap::new();
                status.add_header(&mut trailers)?;
                return Poll::Ready(Some(Ok(Frame::trailers(trailers))));
            }
            None => record(&span, timer, classifier.on_eos(None)),
        }
        Poll::Ready(frame)
    }

    fn is_end_stream(&self) -> bool {
        self.inner.as_ref().is_none_or(Body::is_end_stream)
    }

    fn size_hint(&self) -> SizeHint {
        self.inner
            .as_ref()
            .map_or_else(|| SizeHint::with_exact(0), Body::size_hint)
    }
}
