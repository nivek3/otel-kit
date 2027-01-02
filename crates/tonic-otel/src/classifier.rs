use std::{error::Error, ops::ControlFlow};

use http::{HeaderMap, Response, StatusCode};
use http_body::Body;
use tonic::{Code, Status, TimeoutExpired};

use crate::{
    SpanKind,
    timeout::{Deadline, is_local_timeout},
};

/// The final attributes shared by the span and duration histogram.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub(crate) status: Option<&'static str>,
    pub(crate) error_type: Option<&'static str>,
}

impl Outcome {
    fn failure(kind: &'static str) -> Self {
        Self {
            status: None,
            error_type: Some(kind),
        }
    }
}

/// A peer's DEADLINE_EXCEEDED status and a local timeout have identical
/// telemetry, but only a local timeout needs transport-level handling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ErrorAction {
    Forward,
    ClientTimeout,
    ServerTimeout,
}

/// Classifies one RPC, retaining only what can affect its final status.
#[derive(Debug)]
pub(crate) struct Classifier {
    kind: SpanKind,
    deadline: Option<Deadline>,
    http_fallback: Option<Code>,
}

impl Classifier {
    pub(crate) fn new(kind: SpanKind, deadline: Option<Deadline>) -> Self {
        Self {
            kind,
            deadline,
            http_fallback: None,
        }
    }

    /// Only a response that still needs trailers hands its classifier to the body.
    pub(crate) fn on_response<B: Body>(
        mut self,
        response: &Response<B>,
    ) -> ControlFlow<Outcome, Self> {
        // A decoder may drop a proxy error body before reaching EOF.
        // Keep the fallback provisional until the response completes.
        if self.kind == SpanKind::Client && response.status() != StatusCode::OK {
            self.http_fallback = Some(http_fallback(response.status()));
        }
        if response.headers().contains_key("grpc-status") || response.body().is_end_stream() {
            ControlFlow::Break(self.on_eos(Some(response.headers())))
        } else {
            ControlFlow::Continue(self)
        }
    }

    pub(crate) fn on_eos(self, headers: Option<&HeaderMap>) -> Outcome {
        let code = headers
            .and_then(|headers| headers.get("grpc-status"))
            .map(|value| Code::from_bytes(value.as_bytes()))
            .or(self.http_fallback);
        match code {
            Some(code) => self.classify_code(code),
            None => Outcome::failure("missing_grpc_status"),
        }
    }

    pub(crate) fn on_drop(self) -> Outcome {
        // Only an unfinished call can inherit the caller's local timeout.
        if self.deadline.as_ref().is_some_and(Deadline::expired) {
            self.classify_code(Code::DeadlineExceeded)
        } else {
            self.http_fallback
                .map(|code| self.classify_code(code))
                .unwrap_or_default()
        }
    }

    pub(crate) fn on_error(
        self,
        error: &(dyn Error + 'static),
        fallback: &'static str,
    ) -> (Outcome, ErrorAction) {
        // The first status wins over the cause of a previous attempt.
        for cause in std::iter::successors(Some(error), |&err| err.source()) {
            if let Some(status) = cause.downcast_ref::<Status>() {
                if is_local_timeout(status) {
                    return self.timeout();
                }
                return (self.classify_code(status.code()), ErrorAction::Forward);
            }
            if cause.is::<TimeoutExpired>()
                || cause.is::<tower::timeout::error::Elapsed>()
                || cause.is::<tower_http::timeout::TimeoutError>()
            {
                return self.timeout();
            }
        }
        (Outcome::failure(fallback), ErrorAction::Forward)
    }

    fn timeout(&self) -> (Outcome, ErrorAction) {
        let action = match self.kind {
            SpanKind::Client => ErrorAction::ClientTimeout,
            SpanKind::Server => ErrorAction::ServerTimeout,
        };
        (self.classify_code(Code::DeadlineExceeded), action)
    }

    fn classify_code(&self, code: Code) -> Outcome {
        let name = code_name(code);
        // OpenTelemetry distinguishes client errors from server failures.
        let failed = match self.kind {
            SpanKind::Client => code != Code::Ok,
            SpanKind::Server => matches!(
                code,
                Code::Unknown
                    | Code::DeadlineExceeded
                    | Code::Unimplemented
                    | Code::Internal
                    | Code::Unavailable
                    | Code::DataLoss
            ),
        };
        Outcome {
            status: Some(name),
            error_type: failed.then_some(name),
        }
    }
}

// Same client-side fallback as Tonic when grpc-status is absent.
// https://github.com/grpc/grpc/blob/master/doc/http-grpc-status-mapping.md
fn http_fallback(status: StatusCode) -> Code {
    match status {
        StatusCode::BAD_REQUEST => Code::Internal,
        StatusCode::UNAUTHORIZED => Code::Unauthenticated,
        StatusCode::FORBIDDEN => Code::PermissionDenied,
        StatusCode::NOT_FOUND => Code::Unimplemented,
        StatusCode::TOO_MANY_REQUESTS
        | StatusCode::BAD_GATEWAY
        | StatusCode::SERVICE_UNAVAILABLE
        | StatusCode::GATEWAY_TIMEOUT => Code::Unavailable,
        _ => Code::Unknown,
    }
}

fn code_name(code: Code) -> &'static str {
    match code {
        Code::Ok => "OK",
        Code::Cancelled => "CANCELLED",
        Code::Unknown => "UNKNOWN",
        Code::InvalidArgument => "INVALID_ARGUMENT",
        Code::DeadlineExceeded => "DEADLINE_EXCEEDED",
        Code::NotFound => "NOT_FOUND",
        Code::AlreadyExists => "ALREADY_EXISTS",
        Code::PermissionDenied => "PERMISSION_DENIED",
        Code::ResourceExhausted => "RESOURCE_EXHAUSTED",
        Code::FailedPrecondition => "FAILED_PRECONDITION",
        Code::Aborted => "ABORTED",
        Code::OutOfRange => "OUT_OF_RANGE",
        Code::Unimplemented => "UNIMPLEMENTED",
        Code::Internal => "INTERNAL",
        Code::Unavailable => "UNAVAILABLE",
        Code::DataLoss => "DATA_LOSS",
        Code::Unauthenticated => "UNAUTHENTICATED",
    }
}

#[cfg(test)]
mod tests {
    use tonic::Status;
    use tower::timeout::error::Elapsed;

    use super::{Classifier, ErrorAction, SpanKind};

    #[test]
    fn only_local_timeouts_require_transport_handling() {
        for (kind, action) in [
            (SpanKind::Client, ErrorAction::ClientTimeout),
            (SpanKind::Server, ErrorAction::ServerTimeout),
        ] {
            let peer = Status::deadline_exceeded("peer deadline");
            let (outcome, peer_action) =
                Classifier::new(kind, None).on_error(&peer, "service_error");
            assert_eq!(peer_action, ErrorAction::Forward);
            assert_eq!(outcome.status, Some("DEADLINE_EXCEEDED"));
            assert_eq!(outcome.error_type, outcome.status);
            assert_eq!(
                Classifier::new(kind, None).on_error(&Elapsed::new(), "body_error"),
                (outcome, action)
            );
        }
    }
}
