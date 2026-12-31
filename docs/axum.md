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

## Graceful shutdown

Call `axum_shutdown::signal()?` inside the Tokio runtime. Keep database and
Redis pool handles outside the router and pass clones into Axum state.
In-flight requests may still need these pools after the signal arrives.

Run `cargo run -p axum-shutdown-examples` and call
`curl http://127.0.0.1:3000/slow` from another terminal. Press Ctrl+C in
the server terminal during the delay. A worker drains the queue after the
last handler drops its sender. The example uses in-memory SQLite and pings
Redis only when `REDIS_URL` is set.

For HTTPS, use the same signal to call `control.graceful_shutdown(...)` on
an `axum_server::Control` shared by the HTTP and HTTPS listeners. See the
[TLS example](https://github.com/nivek3/otel-kit/tree/main/examples/shutdown#tls-and-http-redirects)
for certificate setup and a redirect test.

For independent background workers, pass a clone of a Tokio `watch::Receiver<bool>` to
each worker before serving. Start the channel at `false`. When it changes to
`true`, stop taking new jobs and finish the current job. The server can notify
those workers as soon as the signal arrives.

```rust,ignore
let server_result = axum::serve(listener, app)
    .with_graceful_shutdown(async move {
        shutdown.await;
        stop_tx.send_replace(true);
    })
    .await;
```

Await the workers' task handles before closing either pool. If a worker
consumes jobs submitted by HTTP handlers, let those handlers finish sending
jobs before closing and draining the queue. Set timeouts for long requests
and blocking reads so shutdown can complete.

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

## Structured response logs

At response headers, `trace_layer()` emits an INFO event named `response` with
`status` and `latency`. The method, path, route template and request ID belong
to the request span.

With `otel-logger`, JSON places event fields at the top level and span fields
under `span` and `spans`. Compact text prints both on one line. Pretty text
prints span context on separate lines.

OTLP log export is independent of the console and file format.
`otel-init` copies `http.request.method`, `url.path`, `http.route` and `request_id`
from active tracing spans to exported logs. The
[Grafana demo](https://github.com/nivek3/otel-kit/tree/main/examples/microservices#grafana-demo)
uses a Collector transform to format the log body before writing it to Loki.
Loki exposes the fields and the original `response` message as structured
metadata. This transform only applies to the demo.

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
