use std::{
    borrow::Cow,
    pin::Pin,
    sync::{Arc, Weak},
    task::{Context, Poll},
};

use http::Request;
use http_body::{Body, Frame, SizeHint};
use tonic::{GrpcMethod, body::Body as TonicBody};
use tracing::Span;

use crate::{SpanKind, timeout::Deadline};

// A Tonic router receives arbitrary paths before dispatch. Never use those
// paths directly as span names or attributes.
pub(crate) fn method_name<B>(
    kind: SpanKind,
    methods: &'static [&'static str],
    request: &Request<B>,
) -> Cow<'static, str> {
    if kind == SpanKind::Client
        && let Some(method) = request.extensions().get::<GrpcMethod<'static>>()
    {
        return format!("{}/{}", method.service(), method.method()).into();
    }
    let Some(path) = request.uri().path().strip_prefix('/') else {
        return Cow::Borrowed("_OTHER");
    };
    Cow::Borrowed(
        methods
            .iter()
            .map(|m| m.strip_prefix('/').unwrap_or(m))
            .find(|&m| m == path)
            .unwrap_or("_OTHER"),
    )
}

// Tonic's channel can poll the request body on another task after an early
// response. A weak reference lets the client span close with the response.
struct RequestBody {
    inner: TonicBody,
    span: Weak<Span>,
}

pub(crate) fn prepare_client<B: 'static>(
    request: &mut Request<B>,
    span: &Arc<Span>,
) -> Option<Deadline> {
    // Tonic requires the same erased body type at the Channel boundary.
    let body: &mut dyn std::any::Any = request.body_mut();
    if !span.is_disabled()
        && let Some(body) = body.downcast_mut::<TonicBody>()
        && !body.is_end_stream()
    {
        *body = TonicBody::new(RequestBody {
            inner: std::mem::take(body),
            span: Arc::downgrade(span),
        });
    }
    // In-process transports can pass extensions through to the server.
    request.extensions_mut().remove::<Deadline>()
}

impl Body for RequestBody {
    type Data = <TonicBody as Body>::Data;
    type Error = tonic::Status;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        let span = self.span.upgrade();
        let _guard = span.as_deref().map(Span::enter);
        Pin::new(&mut self.inner).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}
