## Examples

- [otel](./otel/README.md) - OpenTelemetry tracing for axum
- [microservices](./microservices/README.md) - Microservices example
  - [users](./microservices/users/Cargo.toml) - Users microservice
  - [articles](./microservices/articles/Cargo.toml) - Articles microservice

## Span lifecycle logs

The examples omit span lifecycle logs by default. To include `new` and `close`,
add this line to the service's environment file.

```dotenv
LOG_SPAN_EVENTS='FMT::NEW|FMT::CLOSE'
```

The `new` message appears when the span is created, before the HTTP middleware
records the route, request ID and trace ID. The setting leaves OpenTelemetry
span export and explicit events such as HTTP `response` unchanged.
