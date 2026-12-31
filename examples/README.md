# Examples

Run these examples from the repository root. The tracing services load a
local `.env` if present. OTLP export is optional.

| Example | What to try |
| --- | --- |
| [Single Axum service](otel/README.md) | Send a request to `/hello` and inspect the request ID and trace ID. |
| [Articles and Users](microservices/README.md) | Follow one trace across a `reqwest` call between two services. |
| [Grafana dashboard](microservices/README.md#grafana-demo) | Generate traffic with k6, inspect HTTP metrics and follow a trace to its logs. |
| [Graceful shutdown](shutdown/README.md) | Drain SQLite writes, optionally check Redis or stop HTTP and HTTPS together. |

The three tracing services record the socket peer's IP in `client.address`. Behind a
proxy, this can be the proxy's address. The demo and Users serve `/health`
without creating a span or adding a request ID.

## Graceful shutdown

All three tracing services use [`axum-shutdown`](../crates/axum-shutdown/README.md).
Press Ctrl+C or send `SIGTERM` on Unix. Axum stops accepting new
connections and waits for in-flight requests to finish before the examples call
`LoggerGuard::shutdown()`. This gives exporters and non-blocking file writers
time to flush. A forced exit can still lose buffered data.

Run `cargo run -p axum-shutdown-examples` to watch a worker drain queued writes.
For HTTPS, follow the [TLS setup](shutdown/README.md#tls-and-http-redirects).

## Span lifecycle logs

The examples in this checkout omit span creation and closure messages by
default. To include them, set the following before starting a service.

```sh
export LOG_SPAN_EVENTS='FMT::NEW|FMT::CLOSE'
```

The `new` event occurs before the middleware records route and ID fields.
Look at the `response` event for those fields. This setting leaves span export
and explicit events unchanged.
