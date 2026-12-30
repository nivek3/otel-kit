# Trace an Axum request

Run the [demo](src/main.rs) from the repository root. It listens on port 8080
and works without a collector.

```sh
cargo run -p axum-otel-demo
```

In another terminal, send a request with a known trace ID.

```sh
curl -i -H 'traceparent: 00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01' \
  http://127.0.0.1:8080/hello
```

Expect `Hello world!` and an `x-request-id` response header. The server's
`response` event includes that request ID and the incoming trace ID
`4bf92f3577b34da6a3ce929d0e0e4736`. The `/health` route bypasses both layers.

Console output defaults to compact text. Set `LOG_FORMAT=json` for JSON or
[enable span lifecycle logs](../README.md#span-lifecycle-logs) for `new` and `close` events.

## Optional Jaeger export

With a Jaeger OTLP/gRPC receiver listening on port 4317, restart the demo
with trace export enabled.

```sh
OTEL_SERVICE_NAME=axum-otel-demo \
OTEL_EXPORTER_OTLP_TRACES_ENDPOINT=http://localhost:4317 \
OTEL_EXPORTER_OTLP_TRACES_PROTOCOL=grpc \
cargo run -p axum-otel-demo
```

Repeat the request and search for `axum-otel-demo` in the
[local Jaeger UI](http://localhost:16686).
