# Changelog

All notable changes to this project will be documented in this file.

## [Unreleased]

## [0.34.2]

### Added

- Add `trace_layer()` and the `AxumOtelTraceLayer` type alias for a native Tower layer with INFO request spans, INFO response events, and ERROR failure events. Standalone callback defaults are unchanged.
- Add `AxumOtelClassifier` to report 5xx responses immediately and classify body read errors on other responses without changing the HTTP status. Switch from `TraceLayer::new_for_http()` to `trace_layer()` to enable this behavior.

### Changed

- Update log queries to read `status` on `response` and `latency` on both `response` and `response failed` as integers instead of strings. Latency stays in whole milliseconds. The span attribute `http.response.status_code` remains an integer.
- Record failure fields in one batch before emitting `response failed`. For 5xx responses, use the status code string in `error.type` and omit the redundant span description. Service and body read errors use `_OTHER` and retain the original message without Tower's `Error: ` prefix. The event's `classification` is unchanged.
- Record Axum span fields in one batch and skip route lookup and name formatting for disabled spans. Custom layers receive fewer `on_record` calls. An absent route or peer can appear in `Record::contains` without producing a visited value.
- Borrow the HTTP method when naming a request span without a matched route, avoiding a temporary string.

### Fixed

- Mark service and response-body failures as OpenTelemetry errors even when failure events use WARN or INFO.
- Stop marking every response span as `OK`, allowing failure callbacks to record OpenTelemetry errors while successful spans retain an unset status.

### Documentation

- Explain W3C propagator registration and show how incoming trace context and Axum route templates shape server spans. Add a local propagation check and explain outbound client instrumentation and optional response headers.
- Document compatible OpenTelemetry versions and how to check for duplicate dependencies when incoming trace context is lost.

### Tests

- Report each failure class, event level and response body scenario separately with `rstest`.
- Keep integration tests independent of process-wide sampling and span attribute limits.

## [0.34.1]

### Changed

- Depend on `otel-http` with `macros` and `span` instead of `tracing-otel`. Public callbacks, shared span semantics, and the `Level` re-export are unchanged. Applications using Logger directly must migrate to `otel-logger`.

- Shorten the HTTP response log message from `finished processing request` to `response`.

### Fixed

- Update the quick start to the current `Logger` bootstrap and Axum 0.8 APIs, removing obsolete OTLP pipeline calls.

## [0.34.0]

### Breaking Changes

- Upgrade HTTP tracing to OpenTelemetry `0.33` and `tracing-opentelemetry` `0.34`. Applications that integrate OpenTelemetry directly must use compatible versions.

## [0.33.1](https://github.com/nivek3/otel-kit/compare/axum-otel-v0.33.0...axum-otel-v0.33.1)

### Changed

- Replace the internal `tracing-otel-extra` dependency with its successor, `tracing-otel`. Applications that also depend on the shared tracing crate directly must replace `tracing-otel-extra = "0.33.0"` with `tracing-otel = "0.33.1"` and update Rust imports from `tracing_otel_extra` to `tracing_otel`.

## [0.33.0](https://github.com/nivek3/otel-kit/compare/axum-otel-v0.32.1...axum-otel-v0.33.0)

### ⚠️ Breaking Changes

- Upgrade OpenTelemetry dependencies to `0.32` and `tracing-opentelemetry` to `0.33`. Downstream crates must use matching OpenTelemetry versions.

### Changed

- Delegate shared HTTP server span creation to `tracing-otel-extra`, leaving `AxumOtelSpanCreator` responsible only for Axum-specific enrichment.

## [0.31.7](https://github.com/nivek3/otel-kit/compare/axum-otel-v0.31.6...axum-otel-v0.31.7)




### Fixed

- Align HTTP spans with latest OpenTelemetry semantics ([#19](https://github.com/nivek3/otel-kit/pull/19)) - ([c5acf3f](https://github.com/nivek3/otel-kit/commit/c5acf3f3c0ad4584431733264acef245506a51bc))


### ⚠️ Breaking Changes

- HTTP span attributes were renamed to align with [OpenTelemetry HTTP semantic conventions](https://opentelemetry.io/docs/specs/semconv/http/http-spans/): `http.host` → `server.address`, `http.user_agent` → `user_agent.original`, `http.client_ip` → `client.address` (when `[ConnectInfo](https://docs.rs/axum/latest/axum/extract/struct.ConnectInfo.html)` is present). Update dashboards, alerts, and sampling rules that referenced the old attribute keys.
- `http.response.status_code` is recorded as an integer (OpenTelemetry `int`), not a string.

### 📚 Documentation

- Expand crate-level documentation with attribute migration and links to the OpenTelemetry HTTP spec.

## [0.31.5](https://github.com/nivek3/otel-kit/compare/axum-otel-v0.31.4...axum-otel-v0.31.5)

### 🚜 Refactor

- Reorganize imports and simplify shutdown logic in tracing modules - ([0f95108](https://github.com/nivek3/otel-kit/commit/0f951082ae571380fef1c626855271d1ab74794a))

### ⚙️ Miscellaneous Tasks

- Update workspace dependencies and enhance CI configuration - ([244742d](https://github.com/nivek3/otel-kit/commit/244742d220816d3750abfd67175be04bacd057da))
