# Trace a request from Articles to Users

A request to `GET /articles/author/{author_id}` makes Articles call
`GET /users/{id}` on Users. Both services use `axum-otel` for incoming
requests. The [Articles client](articles/src/users/mod.rs) uses `reqwest-tracing`
to inject `traceparent` and `tracestate` into the outgoing request.

For a separate HTTP → gRPC → HTTP path, run the [Gateway and Directory demo](grpc/README.md) with the gRPC dashboard.

## Grafana demo

Start [Grafana LGTM](https://github.com/grafana/docker-otel-lgtm) from the
repository root. [Compose](grafana/compose.yaml) provisions the dashboard
and data sources. Select only `lgtm` here so k6 waits until you run it
after starting the Rust services. Leave ports 3000, 4317, 8081 and 8082 free.

```sh
docker compose -f examples/microservices/grafana/compose.yaml up -d --wait lgtm
```

Open two terminals at the repository root. In **both** terminals, configure
local OTLP export before starting the services.

```sh
export HTTP_HOST=127.0.0.1 USERS_SERVICE_URL=http://127.0.0.1:8081
export OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:4317
export OTEL_EXPORTER_OTLP_PROTOCOL=grpc LOG_OTEL_LOGS_ENABLED=true RUST_LOG=info
export OTEL_METRIC_EXPORT_INTERVAL=5000 OTEL_TRACES_SAMPLER=always_on
```

On native Linux Docker Engine, k6 reaches the host through Docker's
[bridge gateway](https://docs.docker.com/reference/cli/dockerd/#configure-host-gateway-ip).
In both terminals, override the loopback addresses before starting Cargo.

```sh
export HTTP_HOST=$(docker network inspect bridge --format '{{(index .IPAM.Config 0).Gateway}}')
export USERS_SERVICE_URL="http://$HTTP_HOST:8081"
```

Start each service with the name Grafana uses to filter metrics, traces
and logs. Set `OTEL_SERVICE_NAME` on each command so it applies only to
that process.

**Terminal 1 · Users**

```sh
OTEL_SERVICE_NAME=users cargo run -p users-service
```

**Terminal 2 · Articles**

```sh
OTEL_SERVICE_NAME=articles cargo run -p articles-service
```

### Generate traffic with k6

Once both Rust services are listening, run the [load test](loadtest.js)
in a third terminal from the repository root. Compose pulls the k6 image
and removes the test container after each run. No local k6 install is required.

```sh
docker compose -f examples/microservices/grafana/compose.yaml run --rm k6
```

Each run creates a user and an article, then sends 50 author lookups per
second for two minutes. Nine out of ten lookups must return the new article.
Every tenth lookup requests a missing author and must return 404. Only those
lookups treat 404 as a success. Unexpected responses, failed checks or
dropped iterations make k6 exit with a nonzero status.

### Inspect the dashboard

While k6 runs, allow about a minute for the rolling rates to stabilize.

1. Open [HTTP requests](http://127.0.0.1:3000/d/otel-kit-http). Select
   `articles` or `users` to see about 50 requests per second. **All** shows
   about 100 because each lookup reaches both services.
2. Compare requests per second, P50/P95/P99 latency and HTTP status codes
   over a rolling minute. Expect about 10% 4xx and zero 5xx even when all
   k6 checks pass.

   ![Grafana dashboard showing HTTP request rates, latency, status codes, spans and logs for Articles and Users](../../images/grafana-http.png)

3. Select `articles`. In **Spans For HTTP Requests**, click the **Span ID** for
   `GET /articles/author/{author_id}`. Tempo opens the trace, including the
   outbound client call and the Users server span at `GET /users/{id}`.
   Copy the trace ID from Tempo.

   ![Tempo waterfall showing the Articles request, its outbound GET and the Users request in one trace](../../images/tempo.png)

4. In **Logs For HTTP Requests**, look for a line like
   `GET /articles/author/2 200 24ms request_id=<UUID>`.
   Expand the row to see the structured fields. In Grafana Explore, select
   Loki and use the trace ID from Tempo in
   `{service_name=~"articles|users"} | trace_id="<trace ID>"` to find both
   responses for that lookup. The services share a trace ID but generate
   separate request IDs.

   ![Loki results for the same trace showing 200 responses for GET /articles/author/2 and GET /users/2](../../images/loki.png)

5. Open [Metrics](http://127.0.0.1:3000/a/grafana-metricsdrilldown-app/drilldown)
   and search `http_server_request`. The six request metrics should show
   traffic from the k6 run.

   ![Grafana Metrics Drilldown showing the six http_server_request metrics from the k6 run](../../images/metrics.png)

Log latency ends at response headers, while the HTTP histogram includes
the response body lifetime.

### Customize the log display

The `response` event carries only `status` and `latency`. By default, `otel-init`
copies `http.request.method`, `url.path`, `http.route` and `request_id` from
active tracing spans to OTLP logs. Loki exposes the dotted names with underscores.

The demo's [Collector](grafana/otelcol-config.yaml) formats the body of
`axum_otel::on_response` logs before sending them to Loki. The transform
preserves the original `response` in `log_record_original` and keeps all
structured fields. It leaves other messages and incomplete events unchanged.

When `request_id` is present and nonempty, the Collector also appends it to
the log line. Loki can deduplicate identical lines in the same stream at the
same timestamp even when their structured metadata differs. Including the ID
in the body keeps requests with different IDs distinct without adding a
Loki index label.

Only new logs get the new format. In Logs Drilldown, clear any displayed
field selection to see the stored log line.

To show the route template in Explore, use LogQL `line_format` with Loki.

```logql
{service_name=~"articles|users"} | scope_name="axum_otel::on_response"
  | line_format "{{.http_request_method}} {{.http_route}} {{.status}} {{.latency}}ms"
```

Replace `{{.http_route}}` with `{{.url_path}}` to see individual IDs, or append
`{{.request_id}}` and `{{.trace_id}}` for correlation. The fields are available
without a `json` parser, regardless of `LOG_FORMAT`.

### Stop the demo

Press Ctrl+C in each Cargo terminal to stop the services and flush telemetry.
Stop Grafana separately.

```sh
docker compose -f examples/microservices/grafana/compose.yaml stop
```

The [dashboard JSON](grafana/dashboards/http.json) uses the image's
`prometheus`, `tempo` and `loki` data source UIDs. Both services build
`axum-otel-metrics` after `otel-logger` registers the global meter provider.
The demo exports metrics every five seconds and samples every trace. These
settings and the local Grafana instance are for development only.

## Run from source

Run each command in a separate terminal at the repository root.
Both processes load `.env` if present. No collector is required.
Both listen on `0.0.0.0` by default. Set `HTTP_HOST` to change the listening
address. Users listens on port 8081 and Articles on port 8082.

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
If you used the Linux bridge gateway above, repeat the `HTTP_HOST` export
in this terminal before running these commands.

```sh
curl "http://${HTTP_HOST:-127.0.0.1}:8081/users" -H 'Content-Type: application/json' \
  -d '{"name":"John Doe","email":"john@example.com"}'
curl "http://${HTTP_HOST:-127.0.0.1}:8082/articles" -H 'Content-Type: application/json' \
  -d '{"title":"First article","content":"Hello","author_id":1}'
curl -H 'traceparent: 00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01' \
  "http://${HTTP_HOST:-127.0.0.1}:8082/articles/author/1"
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
