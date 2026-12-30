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

//! Distributed tracing for Axum with OpenTelemetry and [`tower_http::trace::TraceLayer`](https://docs.rs/tower-http/0.6/tower_http/trace/struct.TraceLayer.html).
//!
//! [`trace_layer`] creates a server span for each instrumented request, continues
//! the caller's trace and names the span using Axum's route template.
//!
//! ## Usage
//!
//! [`otel-logger`](https://docs.rs/otel-logger) installs the `tracing-opentelemetry`
//! layer and global W3C propagator. With your own subscriber, configure both at
//! startup. [`otel-init`](https://docs.rs/otel-init) registers the propagator in
//! `init_tracer_provider`. Keep INFO spans enabled for [`trace_layer`].
//!
//! Apply the layer to the router after registering the routes to trace.
//!
//! ```rust
//! use axum::{Router, routing::get};
//!
//! let app: Router = Router::new()
//!     .route("/users/{id}", get(|| async { "OK" }))
//!     .layer(axum_otel::trace_layer())
//!     .route("/health", get(|| async { "OK" })); // Outside the tracing layer.
//! ```
//!
//! ## Distributed tracing and context propagation
//!
//! - **Incoming requests.** [`AxumOtelSpanCreator`] uses the global propagator
//!   to extract `traceparent` and `tracestate`. A valid upstream span becomes
//!   the server span's parent. Without a parent, a new trace starts.
//! - **Structured logging with `request_id` and `trace_id`.** The server span
//!   records the trace ID and, when available, the incoming request ID.
//! - **Outgoing requests.** Instrument the client to inject trace context.
//!   The [microservices example](https://github.com/nivek3/otel-kit/tree/main/examples/microservices)
//!   uses `reqwest-tracing` for calls from Articles to Users.
//! - **Responses.** [`trace_layer`] leaves headers unchanged. To send context
//!   back, pass `tracing::Span::current().context()` from `OpenTelemetrySpanExt`
//!   to `otel_http::propagation::inject_context_into_response` (`http` feature).
//!
//! ## Route templates and span names
//!
//! [`AxumOtelSpanCreator`] reads Axum's [`MatchedPath`](https://docs.rs/axum/0.8/axum/extract/struct.MatchedPath.html) automatically.
//! Group requests by `http.route` or the OpenTelemetry span name to keep
//! individual IDs out of the grouping key. The original path remains in `url.path`.
//!
//! | Request | `http.route` | OpenTelemetry span name | `url.path` |
//! | --- | --- | --- | --- |
//! | `GET /users/42` | `/users/{id}` | `GET /users/{id}` | `/users/42` |
//! | `GET /users/99` | `/users/{id}` | `GET /users/{id}` | `/users/99` |
//! | `GET /missing` without a match | unset | `GET` | `/missing` |
//!
//! ## Tower callbacks
//!
//! [`trace_layer`] combines [`AxumOtelClassifier`] with the callbacks below.
//! It records 5xx responses, service errors and response body read errors.
//! Existing users of `TraceLayer::new_for_http()` can switch to [`trace_layer`]
//! to include body errors and keep any custom callback overrides.
//!
//! - [`AxumOtelSpanCreator`] creates the request span and attaches the remote parent.
//! - [`AxumOtelOnResponse`] records the response status and emits a latency event.
//! - [`AxumOtelOnFailure`] records failure details and marks the span as an error.
//!
//! ## OpenTelemetry version compatibility
//!
//! If you configure tracing yourself, use compatible versions of the crates you
//! depend on directly. The middleware alone requires no additional OpenTelemetry
//! dependencies in your `Cargo.toml`.
//!
//! | `axum-otel` | `opentelemetry` | `opentelemetry_sdk` | `tracing-opentelemetry` |
//! | --- | --- | --- | --- |
//! | 0.34 | 0.33 | 0.33 | 0.34 |
//!
//! If you already use `otel-init` 0.34, you can import all three crates through
//! `otel_init::{opentelemetry, opentelemetry_sdk, tracing_opentelemetry}`.
//!
//! If requests start new traces despite a valid `traceparent` header, run
//! `cargo tree -d --depth 0` in your application to check for duplicate versions.
//! Different versions of `opentelemetry` have separate global propagators.
//! Mismatched versions of `tracing-opentelemetry` can prevent the middleware
//! from finding your tracing layer and attaching the remote parent.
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
