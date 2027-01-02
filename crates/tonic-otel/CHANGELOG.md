# Changelog

## [Unreleased]

## [0.34.2-alpha.1]

### Added

- Trace Tonic gRPC clients and servers with Tower layers, W3C context
  propagation and status handling for unary and streaming responses.
- Add opt-in client and server call duration histograms with status and
  error attributes, a concurrent channel test and a Tower microbenchmark.
- Enter the client span while polling Tonic request bodies and finish duration
  measurements before closing spans.
- Add `with_timeout` for propagated and local client deadlines. Distinguish
  elapsed deadlines from peer cancellation and early stream drops.
- Support Tower's boxed service and body errors, including buffered channels.
  Report typed timeouts as `DEADLINE_EXCEEDED` before and after response headers.
  Return `INVALID_ARGUMENT` for timeout values that gRPC cannot encode.
- Expose the wrapped service through `get_ref`, `get_mut` and `into_inner`.
- Preserve application status codes, details and metadata on service and
  body errors. Use the client HTTP fallback when a proxy omits gRPC status.
- Record one final outcome per RPC, including calls that finish after the
  caller's deadline.
- Cover client timeouts through a Tower buffer, including readiness failures
  that wrap the timeout in a `ServiceError`.
- Verify trace propagation and address attributes over a real Unix socket.
  Cover IPv6 targets with and without an explicit port.

### Changed

- Move generated method names into client metrics without cloning the string.
  Benchmark the Tonic request body and method extension against a plain service.
- Share error and cancellation handling across response futures and bodies.
  Unary and streaming calls both pass the classifier to the body when the
  final gRPC status is still pending.
- Classify each RPC once and share its final status and error type between
  the span and duration histogram. The response future and body manage the
  lifetime of both signals.
- Replace the layer factory functions with `ClientLayer::new(target)?` and
  `ServerLayer::new()`. Use `ServerLayer::with_methods` to name known RPCs.
  Both layers work with Tower's `.layer(...)` and share `TraceService`.
- Use the configured client address and optional port for both spans and
  duration histograms, including relative RPC requests and Unix targets.
- Record immediate TCP peer addresses and ports or named Unix peers on
  server spans with the default `peer` feature.

### Fixed

- Preserve the remote trace context for handlers, downstream calls and
  response streams when the server span is filtered out.
- Keep the active handler as the parent of filtered client calls when
  tracing-opentelemetry context activation is disabled.
- Record IPv6 `server.address` without brackets on both client and server spans.
- Keep local client deadlines out of server spans and metrics for in-process RPCs.
- Prefer a local deadline over a provisional HTTP status when a response
  stalls. Preserve the final result of a detached call that finishes later.
