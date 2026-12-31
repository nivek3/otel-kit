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
//! HTTP server spans and trace context propagation for Rust web frameworks.
//!
//! There are **no default features**. Enable the feature for the APIs you use.
//! For Axum middleware, see [`axum-otel`](https://docs.rs/axum-otel).
//!
//! | Feature | Entry points |
//! | --- | --- |
//! | `fields` | `fields` helpers for request and header values |
//! | `macros` | `dyn_span!` and `dyn_event!` for runtime log levels |
//! | `http` | `propagation` helpers to extract and inject trace context |
//! | `context` | `context::current_trace_id`, `current_span_id` and `set_otel_parent` |
//! | `span` | `span::make_request_span` and all the features above |
//!
//! ## Server spans
//!
//! ```toml
//! [dependencies]
//! otel-http = { version = "0.34", features = ["span"] }
//! http = "1"
//! tracing = "0.1"
//! ```
//!
//! ```rust
//! # #[cfg(feature = "span")]
//! # {
//! use http::Request;
//! use otel_http::span::make_request_span;
//! use tracing::Level;
//!
//! let request = Request::builder().uri("/items").body(()).unwrap();
//! let _span = make_request_span(Level::INFO, &request, |span| {
//!     span.record("otel.name", "GET /items");
//!     span.record("http.route", "/items");
//! });
//! # }
//! ```
//!
//! The callback runs once before the helper attaches the remote parent.
//! Record `otel.name` and `otel.kind` here, before OpenTelemetry creates the span.
//!
//! ## Propagation
//!
//! Configure a `tracing-opentelemetry` layer and a global propagator at startup.
//! [`otel-logger`](https://docs.rs/otel-logger) installs both.
//! `make_request_span` extracts the parent from incoming headers. For outgoing
//! requests, pass the current context to `propagation::inject_context_into_request`.

#[cfg(feature = "context")]
pub mod context;
#[cfg(feature = "fields")]
pub mod fields;
#[cfg(feature = "http")]
pub mod propagation;
#[cfg(feature = "span")]
pub mod span;

#[cfg(feature = "macros")]
pub mod macros;

/// Items used by exported macros in downstream crates.
#[cfg(feature = "macros")]
#[doc(hidden)]
pub mod __trace {
    pub use tracing::{Level, event, span};
}
