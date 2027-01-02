#![deny(unsafe_code)]
#![warn(
    missing_docs,
    missing_debug_implementations,
    missing_copy_implementations,
    trivial_casts,
    trivial_numeric_casts,
    unused_import_braces,
    unused_qualifications
)]
#![doc = include_str!("../README.md")]

mod classifier;
mod layer;
mod metrics;
mod request;
mod response;
mod span;
mod timeout;
mod trace;

pub use layer::{ClientLayer, InvalidTarget, ServerLayer};
pub use response::{ResponseBody, ResponseFuture};
pub use timeout::with_timeout;
pub use trace::TraceService;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpanKind {
    Client,
    Server,
}
