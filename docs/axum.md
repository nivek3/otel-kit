# Axum request tracing

`axum_otel::trace_layer()` returns a native `tower_http::trace::TraceLayer`
with INFO request spans, INFO response events, and ERROR failure events.

```rust,no_run
use axum::{Router, routing::get};
use otel_logger::Logger;

async fn health() -> &'static str {
    "OK"
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _guard = Logger::new("web-api").init()?;

    let app = Router::new()
        .route("/health", get(health))
        .layer(axum_otel::trace_layer());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    axum::serve(listener, app).await?;
    Ok(())
}
```

## Migrating from manual callbacks

Replace `TraceLayer::new_for_http()` and the three standard Axum callbacks
with `axum_otel::trace_layer()`. The old constructor finishes classification
at the response headers, so attaching `AxumOtelOnFailure` alone cannot catch
a later body read error.

The factory accepts the usual Tower overrides. For example, to emit failures
at WARN while retaining the span status logic, use the existing callback.

```rust
use axum_otel::{AxumOtelOnFailure, Level, trace_layer};

let layer = trace_layer().on_failure(AxumOtelOnFailure::new().level(Level::WARN));
```

The standalone callbacks keep their original defaults of TRACE for
`AxumOtelSpanCreator`, DEBUG for `AxumOtelOnResponse`, and ERROR for
`AxumOtelOnFailure`. Replacing a callback also replaces the fields or status
it records. Enable the request span level in your subscriber filter.

## Failure handling

When headers are available, `AxumOtelOnResponse` records the same integer status
code as `status` on the `response` event and `http.response.status_code` on the
request span. The body may still fail.

Both `response` and `response failed` report `latency` in whole milliseconds.
Durations below one millisecond appear as `0`.
For responses and service errors, Tower measures from the start of the request.
For body errors after a frame, Tower measures from the previous frame.

| Outcome | HTTP status on the span | OpenTelemetry status |
| --- | --- | --- |
| Service error before a response | Omitted | Error |
| 5xx, even if reading the body later fails | Original status | Error immediately, reported once |
| Other response with a body read error | Original status | Error on read |
| Other response with no observed error | Original status | Unset |

Dropping a body early does not by itself trigger a failure. Filtering out the
failure event does not suppress the status update on an enabled span.

## Request fields

The span creator delegates shared HTTP attributes and remote-parent extraction
to `otel-http`. It owns only Axum-specific enrichment: matched route,
transport peer from `ConnectInfo<SocketAddr>`, span name, and server span kind.

To record `client.address`, serve the router with Axum connect information:

```rust,ignore
axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
    .await?;
```

The value comes from the socket peer, not `Forwarded` or `X-Forwarded-For`.
Deployments behind a proxy should interpret it accordingly.
