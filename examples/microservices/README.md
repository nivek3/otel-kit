# Trace a request from Articles to Users

A request to `GET /articles/author/{author_id}` makes Articles call
`GET /users/{id}` on Users. Both services use `axum-otel` for incoming
requests. The [Articles client](articles/src/users/mod.rs) uses `reqwest-tracing`
to inject `traceparent` and `tracestate` into the outgoing request.

## Run from source

Run each command in a separate terminal at the repository root.
Both processes load `.env` if present. No collector is required.

```sh
OTEL_SERVICE_NAME=users cargo run -p users-service
```

```sh
OTEL_SERVICE_NAME=articles cargo run -p articles-service
```

Articles reads `USERS_SERVICE_URL` once at startup. It defaults to
`http://localhost:8081` and accepts a trailing slash. For optional trace export, set the
[OTLP variables](../../docs/otlp.md) in both terminals before startup.

## Verify propagation

In a third terminal, create a user and an article on freshly started services.
Data lives in memory, so the first user has ID `1`.

```sh
curl http://127.0.0.1:8081/users -H 'Content-Type: application/json' \
  -d '{"name":"John Doe","email":"john@example.com"}'
curl http://127.0.0.1:8082/articles -H 'Content-Type: application/json' \
  -d '{"title":"First article","content":"Hello","author_id":1}'
curl -H 'traceparent: 00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01' \
  http://127.0.0.1:8082/articles/author/1
```

The last request returns the article. Look for the same `trace_id`
(`4bf92f3577b34da6a3ce929d0e0e4736`) in both services' `response` events.
The two server spans have different route templates and span IDs.

The [workspace](../../Cargo.toml) pins the reqwest middleware crates to
`75197ef573cc5f9aec9b0c934e3114950c5cf1e4` for `opentelemetry_0_33`.
One client span covers the initial lookup, up to three retries and backoff.

| Author lookup result | Articles response |
| --- | --- |
| User found | `200` with the author's articles |
| User missing | `404` |
| Invalid request construction | `500` |
| Other upstream failure, including an upstream `504` | `502` |
| Total lookup time exceeds 10 seconds | `504` |

## Docker Compose

[Compose](../../docker-compose.yml) uses the prebuilt image
`ghcr.io/nivek-ph/tracing-otel-extra:main-78cf8fd`. Use the source instructions
above to verify this checkout's tracing and retry behavior.

Stop local services first. From the repository root, create `users.env`,
`articles.env` and `demo.env` **before** starting Compose. Each file is mounted
as `/app/.env` in its container. For example, use these settings in `users.env`
and change the service name in the other two files.

```dotenv
OTEL_SERVICE_NAME=users
LOG_SERVICE_NAME=users
LOG_FORMAT=json
LOG_FILE_ENABLE=true
LOG_FILE_DIR=./logs
```

For an OTLP/gRPC receiver on the Docker Desktop host, add
`OTEL_EXPORTER_OTLP_ENDPOINT=http://host.docker.internal:4317` and
`OTEL_EXPORTER_OTLP_PROTOCOL=grpc` to each file. Use a reachable collector
address on other platforms.

```sh
docker compose up -d
docker compose ps
docker compose logs users-service articles-service
```

Compose also starts the [demo](../otel/README.md) on port 8080 and
[Grafana Alloy](../../alloy/config.alloy). Alloy reads `logs/{users,articles,demo}/*.log`
and forwards logs to Loki on the host. Run Loki, Tempo and Grafana separately
if you want the [full observability stack](https://github.com/nivek3/dockotlp).

```sh
docker compose down
```
