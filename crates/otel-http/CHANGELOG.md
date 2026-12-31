# Changelog

## [Unreleased]

### Fixed

- `dyn_event!` and `dyn_span!` now resolve `tracing` through `otel-http`, so callers can rename the dependency or use a re-exported `Level` without depending on `tracing` directly.

## [0.34.2]

### Breaking Changes

- Replace `fields::extract_http_route` with `fields::extract_url_path` for the request path. For a route template, use the router's match information.
- In `fields`, rename `extract_request_id` to `extract_request_request_id`, `extract_request_id_from_headers` to `extract_header_request_id`, `extract_field_from_headers` to `extract_single_header_text`, and `extract_url_scheme` to `extract_request_url_scheme`.
- The renamed helpers, `extract_host` and `extract_user_agent` now return a `Result`. Handle invalid headers explicitly. The URL scheme is now an owned `String` when present.

### Added

- Declare `error.type` on HTTP server spans so framework callbacks can record the failure category.

### Changed

- Record optional HTTP fields in a single `on_record` call for enabled spans, even when all optional values are absent. Custom layers should visit values to check which fields are present because `Record::contains` can include fields with no value. Disabled spans skip extraction of these fields but still run the customization callback once.
- Share HTTP header handling across request and response trace propagation.
- Use `http-extract` 0.1.4 for request IDs, header text and URL schemes. Validate and normalize proxy schemes and omit invalid optional metadata when recording spans.
- Use `http-extract` to validate the URI authority or Host header. Record the host in `server.address` and only an explicit port in `server.port` as an integer.

### Fixed

- Omit the `otel.kind=Empty` placeholder from Compact and Pretty logs and from JSON span creation events. The actual span kind still appears once the adapter records it.
- Skip parent attachment for disabled spans or missing OpenTelemetry layers without emitting warnings or recording invalid trace IDs.

### Documentation

- Show how to select HTTP features and build a server span. Publish all optional modules on docs.rs.

### Tests

- Run URL scheme, authority and invalid Host header cases independently with `rstest`.
- Run context tests without OTLP endpoint configuration or a process-wide tracing subscriber.

## [0.34.1]

### Added

- Split the shared HTTP server span, field extraction, context propagation, and dynamic tracing macros out of `tracing-otel` into `otel-http`. HTTP modules are public at the crate root; the five HTTP features retain their existing dependency relationships and have no defaults.
- Retain the existing HTTP semantics, including the customization callback before parent attachment and the standard `http::header::FORWARDED` re-export.

### Fixed

- Inherit the workspace Rust 1.96 minimum in published package metadata.

- Apply the repository lint header, document public request-header constants, declare the test exporter feature explicitly, and list the complete feature dependencies in the README.

### Migration

- Replace `tracing_otel::http::*` with the corresponding `otel_http::*` modules and import dynamic macros from `otel_http`.
- Replace `tracing_otel::extract::http::*` with `otel_http::propagation::*`; other `extract` module aliases map directly to root modules. No `extract` or nested `http` module is provided.
- Remove the old implicit `opentelemetry-otlp` feature. The exporter is only a development dependency here; callers constructing exporters must depend on it directly.

This is a new package. Earlier HTTP API releases were published as
`tracing-otel` / `tracing-otel-extra`, not as `otel-http`.
