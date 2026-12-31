# Changelog

This file retains the history of `tracing-otel` and `tracing-otel-extra`.
Versions through `0.34.0` were published under those names.
`otel-logger` was first published at `0.34.1`.

## [Unreleased]

### Changed

- Ignoring a `LoggerGuard` now triggers `unused_must_use`. Keep the guard alive to prevent early provider shutdown and loss of buffered logs. Builds that deny this warning will fail if the guard is ignored.

## [0.34.2]

### Breaking Changes

- Remove `default::max_log_files()`. Read `LoggerFileAppender::default().max_log_files` for the new default of `0` (unlimited). Set `LOG_FILE_MAX_LOG_FILES=5` or use `.with_max_log_files(5)` to keep the previous limit.
- Console and file output now share Logger's format, ANSI setting, span events, and global filter. File output no longer has independent formatting or severity settings.
- Remove `LoggerFileAppender.level`, `.format`, `.ansi`, `merge_with_logger`, and `format_or_default`. Replace `LOG_FILE_LEVEL`, `LOG_FILE_FORMAT`, and `LOG_FILE_ANSI` with the shared `LOG_LEVEL` / `RUST_LOG`, `LOG_FORMAT`, and `LOG_ANSI`. Removed file settings now return configuration errors.

### Added

- Use `LoggerFileAppender::default()` to override only the file settings you need. File output still requires `enable: true`.
- Set a file count limit with `LoggerFileAppender::with_max_log_files`.
- Toggle OpenTelemetry logging with `Logger::with_otel_logs_enabled`.

### Changed

- Console and file output now omit span lifecycle logs by default. Set `LOG_SPAN_EVENTS='FMT::NEW|FMT::CLOSE'` or call `.with_span_events(FmtSpan::NEW | FmtSpan::CLOSE)` to restore the previous output. Explicit events and OpenTelemetry span export are unchanged.
- Select Compact, Pretty, or JSON directly in `init_layer` and reuse the existing `BoxLayer` return type.
- Match span event names directly while retaining both `FMT::` and `FmtSpan::` spellings.

### Fixed

- Reject invalid or empty entries after `FMT::FULL` or `FmtSpan::FULL` in `span_events` and `LOG_SPAN_EVENTS`.
- Format console and file logs once and fan out through native writers, avoiding duplicate dynamic span fields from multiple formatting layers.
- Shut down already-created providers when a later provider fails to initialize. Global registrations are not rolled back.
- Report invalid or incomplete file environment configuration instead of silently disabling file output.

### Documentation

- Clarify initialization, shutdown, logging defaults and optional OTLP export. Include the `env` APIs on docs.rs.

### Tests

- Check tracer shutdown after metric or log exporter setup fails and verify that disabled logs skip exporter setup.
- Use `rstest` for configuration, output and shutdown cases and remove the `serial_test` development dependency.
- Share child process isolation across initialization, file output and environment configuration tests.
- Isolate file configuration and output tests from inherited logging settings, including mixed-case keys.

## [0.34.1]

### Changed

- Derive `Copy` for `LogFormat` and `LogRollingRotation`.

- Re-export `otel-init::init_env_filter` instead of duplicating `RUST_LOG` parsing; existing public paths and fallback behavior are preserved.
- Reuse the environment configuration reader for file-appender settings.
- Use tracing-subscriber's native JSON layer configuration (including disabling ANSI escapes) and Serde's derived log-format parser, preserving case-insensitive values and optional empty values. Invalid formats now use Serde's standard error messages.
- Re-export the standard `http::header::FORWARDED` constant instead of defining a duplicate.

### Fixed

- Inherit the workspace Rust 1.96 minimum in published package metadata.

- Apply the repository lint header, document all public default helpers, declare Serde derive support explicitly, and remove registry/documentation badges until the new package is published.

- Update README feature requirements and builder examples, and document SDK environment configuration and explicit resource attributes.

### Breaking Changes

- Split `tracing-otel` into `otel-logger` and `otel-http`, with no compatibility crate. Logger entry points (including `default`, `setup_tracing`, `init_layer`, and `init_tracing_from_logger`) move to the `otel_logger` root. HTTP modules and macros move to `otel_http`; `extract::http` becomes `otel_http::propagation`.
- Remove `logger`, `otel`, and the implicit `opentelemetry-otlp` feature from this package. Logger is always available; `env` remains optional. Stop forwarding the full `otel-init` API and SDK crates; retain explicit `OtelGuard`, `BoxLayer`, and `init_env_filter` re-exports. See the [migration guide](../../docs/migration.md#splitting-tracing-otel).
- The default instrumentation scope name changes from `tracing_otel` to `otel_logger` for `Logger::default()` and deserialization without a service name. Resource `service.name` is unaffected.

- `Logger::service_name`, `with_service_name`, and `LOG_SERVICE_NAME` now only configure the tracer's instrumentation scope. Set resource `service.name` using native SDK environment settings or explicit resource attributes instead; explicit attributes override SDK-detected values.
- Remove `Logger::sample_ratio`, `with_sample_ratio`, `default::sample_ratio`, and the sample-ratio argument to `setup_tracing`. `LOG_SAMPLE_RATIO` no longer configures sampling. Use `OTEL_TRACES_SAMPLER=parentbased_traceidratio` and `OTEL_TRACES_SAMPLER_ARG` instead; without configuration, the SDK uses `parentbased_always_on`.
- Remove `Logger::metrics_interval_secs`, `with_metrics_interval_secs`, `default::metrics_interval_secs`, and the interval argument to `setup_tracing`. `LOG_METRICS_INTERVAL_SECS` no longer configures collection. Use `OTEL_METRIC_EXPORT_INTERVAL` in milliseconds; the SDK default is 60 seconds instead of the previous Logger default of 30 seconds.

## [0.34.0]

### Breaking Changes

- Upgrade HTTP propagation, trace context utilities, and Logger integration to OpenTelemetry `0.33` and `tracing-opentelemetry` `0.34`. Downstream applications must align their OpenTelemetry types and tracing bridge versions.

## [0.33.1]

### Added

- Publish `tracing-otel` `0.33.1` as the successor to `tracing-otel-extra` `0.33.0`. These are separate crates.io packages; Cargo does not migrate dependencies automatically.

### Migration

- Replace `tracing-otel-extra = "0.33.0"` with `tracing-otel = "0.33.1"` in `Cargo.toml`.
- Replace Rust imports from `tracing_otel_extra` with `tracing_otel`.
- The old `tracing-otel-extra` package remains available at `0.33.0` until it is yanked after the successor is published.

## Predecessor history

The entries below were published under the `tracing-otel-extra` package name.

## [0.33.0](https://github.com/nivek3/otel-kit/compare/tracing-otel-extra-v0.32.1...tracing-otel-extra-v0.33.0)

### ⚠️ Breaking Changes

- Upgrade OpenTelemetry dependencies to `0.32` and `tracing-opentelemetry` to `0.33`. Downstream crates must use matching OpenTelemetry versions.
- Change `make_request_span` to accept a customization callback that runs before remote parent context is applied.
- Return `LoggerGuard` from `Logger::init`, `init_logging`, and `init_logging_from_env`.
- Remove the public `logger::create_output_layers` and `logger::set_nonblocking_appender_guard` APIs so writer ownership cannot escape the returned guard. Applications should initialize logging through `Logger::init`, `init_logging`, or `init_logging_from_env` and retain the returned `LoggerGuard` for the lifetime of logging.

### 🐛 Bug Fixes

- Keep the non-blocking file writer guard in `LoggerGuard` so dropping or shutting down the logger triggers tracing-appender's writer shutdown and flush path instead of leaving the guard in a process-level `OnceLock`; the writer does not report the flush outcome.

## [0.31.8](https://github.com/nivek3/otel-kit/compare/tracing-otel-extra-v0.31.7...tracing-otel-extra-v0.31.8)




### Fixed


- *(opentelemetry)* Skip OTLP exporters when no endpoint is configured ([#21](https://github.com/nivek3/otel-kit/pull/21)) - ([4e614fe](https://github.com/nivek3/otel-kit/commit/4e614fe45568da3682ce2e4db4eb32a7317b3dd8))


## [0.31.7](https://github.com/nivek3/otel-kit/compare/tracing-otel-extra-v0.31.6...tracing-otel-extra-v0.31.7)




### Fixed

- Align HTTP spans with latest OpenTelemetry semantics ([#19](https://github.com/nivek3/otel-kit/pull/19)) - ([c5acf3f](https://github.com/nivek3/otel-kit/commit/c5acf3f3c0ad4584431733264acef245506a51bc))


### ⚠️ Breaking Changes

- [`make_request_span`](https://docs.rs/tracing-otel-extra/latest/tracing_otel_extra/http/span/fn.make_request_span.html) emits the same OpenTelemetry-aligned HTTP attribute names as `axum-otel` (for example `server.address` and `user_agent.original` instead of `http.host` and `http.user_agent`). Update any code or tests that depend on the previous field names.

### 📚 Documentation

- Document HTTP span attributes in `http::span` and link to the OpenTelemetry HTTP spec and `axum-otel` migration notes; README mentions `make_request_span`.

### 🐛 Bug Fixes

- Allow logger initialization without an OTLP endpoint, or with empty endpoint env vars, by using local OpenTelemetry providers with no exporters.

- Change default environment variable prefix from `LOG_` to `LOG` to avoid double underscores in variable names (e.g., `LOG__SERVICE_NAME` → `LOG_SERVICE_NAME`)

## [0.31.5](https://github.com/nivek3/otel-kit/compare/tracing-otel-extra-v0.31.4...tracing-otel-extra-v0.31.5)


### 🚜 Refactor

- Reorganize imports and simplify shutdown logic in tracing modules - ([0f95108](https://github.com/nivek3/otel-kit/commit/0f951082ae571380fef1c626855271d1ab74794a))

- Reorder imports and enhance test safety in logger.rs - ([171c58d](https://github.com/nivek3/otel-kit/commit/171c58d07ba727b60cbead34d92804871cc52c2f))


### 📚 Documentation

- Add comprehensive AGENTS.md for tracing-otel-extra project - ([630e018](https://github.com/nivek3/otel-kit/commit/630e0182880560076c271134920c7f2529461947))


### ⚙️ Miscellaneous Tasks

- Update workspace dependencies and enhance CI configuration - ([244742d](https://github.com/nivek3/otel-kit/commit/244742d220816d3750abfd67175be04bacd057da))

- Update dependencies and refactor configuration handling - ([576ba88](https://github.com/nivek3/otel-kit/commit/576ba887424fc684aaea33a92cfc60debe36a521))
