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
#![doc(html_root_url = "https://docs.rs/axum-otel/latest")]

//! OpenTelemetry tracing for axum based on tower-http.
//!
//! This crate provides a middleware for Axum web framework that automatically instruments HTTP requests
//! and responses, and adds OpenTelemetry tracing to the request and response spans.
//!
//! ## Features
//!
//! - Automatic request and response tracing
//! - OpenTelemetry integration
//! - Request ID tracking
//! - Customizable span attributes
//! - Error tracking
//!
//! ## Usage
//!
//! ```rust
//! use axum::{
//!     routing::get,
//!     Router,
//! };
//!
//! async fn handler() -> &'static str {
//!     "Hello, world!"
//! }
//!
//! // Build our application with a route
//! let app: Router<()> = Router::new()
//!     .route("/", get(handler))
//!     .layer(axum_otel::trace_layer());
//! ```
//!
//! [`trace_layer`] combines [`AxumOtelClassifier`] with the callbacks below.
//! It records 5xx responses, service errors and response body read errors.
//! Existing users of `TraceLayer::new_for_http()` can switch to [`trace_layer`]
//! to include body errors and keep any custom callback overrides.
//!
//! ## Components
//!
//! - [`AxumOtelSpanCreator`] - Creates spans for each request with relevant HTTP information
//! - [`AxumOtelOnResponse`] - Records response status and latency
//! - [`AxumOtelOnFailure`] - Handles error cases and updates span status
//!
//! ## HTTP span attributes
//!
//! Field names follow the [OpenTelemetry HTTP traces](https://opentelemetry.io/docs/specs/semconv/http/http-spans/)
//! semantic conventions where applicable. If you upgrade from older releases, update queries and dashboards:
//!
//! | Previous attribute | Replacement |
//! |--------------------|-------------|
//! | `http.host` | `server.address` |
//! | `http.user_agent` | `user_agent.original` |
//! | `http.client_ip` | `client.address` |
//!
//! `http.response.status_code` is recorded as an **integer** when the response is sent ([`AxumOtelOnResponse`]).
//!
//! See the [examples](https://github.com/nivek3/otel-kit/tree/main/examples) directory for complete examples.
//!
mod classifier;
mod layer;
mod make_span;
mod on_failure;
mod on_response;

// Exports for the tower-http::trace::TraceLayer based middleware
pub use classifier::AxumOtelClassifier;
pub use layer::{AxumOtelTraceLayer, trace_layer};
pub use make_span::AxumOtelSpanCreator;
pub use on_failure::AxumOtelOnFailure;
pub use on_response::AxumOtelOnResponse;

// Re-export the Level enum from tracing crate
pub use tracing::Level;
