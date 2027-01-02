use std::{
    error::Error,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use tonic::{Code, Request, Status, TimeoutExpired};
use tower::BoxError;

#[derive(Clone, Debug, Default)]
pub(crate) struct Deadline(Arc<AtomicBool>);

impl Deadline {
    pub(crate) fn expired(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

// Tonic maps a local TimeoutExpired to CANCELLED. Peer cancellations do
// not carry this transport cause. Stop at any nested application status.
pub(crate) fn is_local_timeout(status: &Status) -> bool {
    status.code() == Code::Cancelled
        && std::iter::successors(status.source(), |&err| err.source())
            .take_while(|cause| !cause.is::<Status>())
            .any(|cause| cause.is::<TimeoutExpired>())
}

pub(crate) fn deadline_status(cause: Option<BoxError>) -> Status {
    let mut status = Status::deadline_exceeded("RPC timed out");
    if let Some(error) = cause {
        status.set_source(Arc::from(error));
    }
    status
}

/// Send a Tonic request with a `grpc-timeout` and enforce the same budget
/// locally, including time spent reading the response inside `call`.
/// For streaming calls, consume the stream inside the closure to cover it.
/// Requires a Tokio runtime with time enabled.
/// Returns [`tonic::Code::InvalidArgument`] without calling the service when
/// the duration cannot fit in the eight-digit gRPC timeout field.
///
/// ```rust,no_run
/// # async fn example() -> Result<(), tonic::Status> {
/// # async fn lookup(_: tonic::Request<u64>) -> Result<String, tonic::Status> { todo!() }
/// use std::time::Duration;
/// let request = tonic::Request::new(42);
/// let reply = tonic_otel::with_timeout(Duration::from_secs(5), request, lookup).await?;
/// # Ok(())
/// # }
/// ```
pub async fn with_timeout<T, R, F>(
    timeout: Duration,
    mut request: Request<T>,
    call: impl FnOnce(Request<T>) -> F,
) -> Result<R, Status>
where
    F: Future<Output = Result<R, Status>>,
{
    // Hours are the largest unit supported by grpc-timeout. Tonic panics
    // when even the whole hours no longer fit into eight decimal digits.
    if timeout > Duration::from_secs(99_999_999 * 3600) {
        return Err(Status::invalid_argument(
            "timeout exceeds the gRPC wire limit",
        ));
    }
    let deadline = Deadline::default();
    request.set_timeout(timeout);
    request.extensions_mut().insert(deadline.clone());
    // Borrow the future so the layer sees the timeout flag before it is dropped.
    let mut call = std::pin::pin!(call(request));
    match tokio::time::timeout(timeout, &mut call).await {
        Ok(Err(error)) if is_local_timeout(&error) => Err(deadline_status(Some(error.into()))),
        Ok(result) => result,
        Err(_) => {
            deadline.0.store(true, Ordering::Release);
            Err(deadline_status(None))
        }
    }
}
