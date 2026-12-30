# Changelog

## [Unreleased]

## [0.34.2]

### Breaking Changes

- In `fields`, replace `extract_request_id` with `extract_request_request_id`, `extract_request_id_from_headers` with `extract_header_request_id`, `extract_field_from_headers` with `extract_single_header_text`, and `extract_url_scheme` with `extract_request_url_scheme`.
- Handle the new `Result` from these replacements and from `extract_host` and `extract_user_agent`. Invalid headers can now return errors.

### Documentation

- Show how to select HTTP features and build a server span. Publish all optional modules on docs.rs.

### Added

- Declare `error.type` on HTTP server spans so framework callbacks can record the failure category.

### Tests

- Run URL scheme, authority and invalid Host header cases independently with `rstest`.

### Changed

- Record optional HTTP fields in a single `on_record` call for enabled spans, even when all optional values are absent. Custom layers should visit values to check which fields are present because `Record::contains` can include fields with no value. Disabled spans skip extraction of these fields but still run the customization callback once.
- Share HTTP header handling across request and response trace propagation.

### Fixed

- Omit the `otel.kind=Empty` placeholder from Compact and Pretty logs and from JSON span creation events. The actual span kind still appears once the adapter records it.
- Run context tests without OTLP endpoint configuration or a process-wide tracing subscriber.

- Upgrade to `http-extract` 0.1.4 and directly re-export its Result-based request ID, singular header text, and URL scheme APIs. Remove the forwarding wrappers and local `Forwarded` proto parser; preserve errors for callers and omit invalid optional metadata only at span recording. Proxy schemes are now validated and normalized, with the first validated XFP protocol selected.
- Use `http-extract`'s authority extraction for URI/Host precedence and validation; split `server.address` from explicit integer `server.port`, without proxy-header handling or default-port inference.
- Skip parent attachment for disabled spans or missing OpenTelemetry layers without emitting warnings or recording invalid trace IDs.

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
