# Examples

Run these examples from the repository root. Each service reads the process
environment and loads a local `.env` if present. OTLP export is optional.

| Example | What to try |
| --- | --- |
| [Single Axum service](otel/README.md) | Send a request to `/hello` and inspect the request ID and trace ID. |
| [Articles and Users](microservices/README.md) | Follow one trace across a `reqwest` call between two services. |

All three examples record the socket peer's IP in `client.address`. Behind a
proxy, this can be the proxy's address. The demo and Users serve `/health`
without creating a span or adding a request ID.

## Span lifecycle logs

The examples in this checkout omit span creation and closure messages by
default. To include them, set the following before starting a service.

```sh
export LOG_SPAN_EVENTS='FMT::NEW|FMT::CLOSE'
```

The `new` event occurs before the middleware records route and ID fields.
Look at the `response` event for those fields. This setting leaves span export
and explicit events unchanged.
