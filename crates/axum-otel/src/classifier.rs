use std::fmt::Display;

use axum::http::{HeaderMap, Response};
use tower_http::classify::{
    ClassifiedResponse, ClassifyEos, ClassifyResponse, ServerErrorsFailureClass,
};

/// Classifies HTTP 5xx responses, service errors, and response body errors.
///
/// [`crate::trace_layer`] pairs this classifier with the Axum tracing callbacks.
/// A 5xx response fails immediately. For all other statuses, only an error
/// observed while polling the body counts as a failure. Dropping the body
/// early does not imply an error.
#[derive(Clone, Copy, Debug, Default)]
pub struct AxumOtelClassifier;

impl ClassifyResponse for AxumOtelClassifier {
    type FailureClass = ServerErrorsFailureClass;
    type ClassifyEos = Self;

    fn classify_response<B>(
        self,
        response: &Response<B>,
    ) -> ClassifiedResponse<Self::FailureClass, Self::ClassifyEos> {
        let status = response.status();
        if status.is_server_error() {
            // Report the status once, even if reading the body also fails.
            ClassifiedResponse::Ready(Err(ServerErrorsFailureClass::StatusCode(status)))
        } else {
            // Ready(Ok(())) would discard the classifier before the first body frame.
            ClassifiedResponse::RequiresEos(self)
        }
    }

    fn classify_error<E: Display + 'static>(self, error: &E) -> Self::FailureClass {
        ServerErrorsFailureClass::Error(error.to_string())
    }
}

impl ClassifyEos for AxumOtelClassifier {
    type FailureClass = ServerErrorsFailureClass;

    fn classify_eos(self, _trailers: Option<&HeaderMap>) -> Result<(), Self::FailureClass> {
        Ok(())
    }

    fn classify_error<E: Display + 'static>(self, error: &E) -> Self::FailureClass {
        ServerErrorsFailureClass::Error(error.to_string())
    }
}
