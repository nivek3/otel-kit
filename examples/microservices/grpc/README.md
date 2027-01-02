# HTTP → gRPC → HTTP

A request to the [Gateway](src/bin/gateway.rs) calls the
[Directory](src/bin/directory.rs) over gRPC. Directory uses a traced
Reqwest client to fetch the name from [Users](../users/src/main.rs).

```text
GET /lookup/{id}   Gateway  :8083   HTTP server
  └─ demo.v1.Directory/Lookup       gRPC client
     └─ Directory           :50051  gRPC server
        └─ GET                      HTTP client
           └─ GET /users/{id}       Users  :8084
```

[build.rs](build.rs) uses `tonic-prost-build` and a bundled `protoc` to generate
`DirectoryClient` and `DirectoryServer` from [directory.proto](proto/directory.proto).
Cargo rebuilds the bindings when the schema changes. [src/lib.rs](src/lib.rs)
loads them with `tonic::include_proto!("demo.v1")`. The wrapper messages map
to Rust `u64` and `String`. No separate protobuf installation is needed.

Gateway adds `ClientLayer::new(&target)?` to its channel with Tower's
`ServiceBuilder`. The client span and duration histogram use the host and
explicit port from `DIRECTORY_URL`. The generated client supplies the method
name. Directory adds tracing before the timeout and request filter so the
server span captures their results.

```rust,ignore
Server::builder()
    .layer(ServerLayer::new().with_methods(&[LOOKUP]).with_metrics())
    .layer(TimeoutLayer::new(Duration::from_secs(4)))
    .layer(FilterLayer::new(require_post))
    .add_service(DirectoryServer::new(users))
    .serve_with_shutdown(addr, axum_shutdown::signal()?)
    .await?;
```

The server span records
the immediate TCP peer in `network.peer.address` and `network.peer.port`.
Both layers enable call duration metrics, which exclude peer addresses and ports.

## Start the demo

Run commands from the repository root. The commands below use a separate
Users process on port 8084 so Articles and its Users service can keep running
on ports 8082 and 8081. The default Users port remains 8081.

```sh
docker compose -f examples/microservices/grafana/compose.yaml up -d --wait lgtm
cargo build --locked -p grpc-demo -p users-service
```

In **each Rust terminal**, set the following environment variables.

```sh
export HTTP_HOST=127.0.0.1
export OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:4317
export OTEL_EXPORTER_OTLP_PROTOCOL=grpc LOG_OTEL_LOGS_ENABLED=true
export OTEL_METRIC_EXPORT_INTERVAL=2000 OTEL_TRACES_SAMPLER=always_on RUST_LOG=info
```

On native Linux Docker Engine, set `HTTP_HOST` to the Docker bridge gateway
in all terminals so k6 can reach the two HTTP listeners.

```sh
export HTTP_HOST=$(docker network inspect bridge --format '{{(index .IPAM.Config 0).Gateway}}')
```

Run each service in its own terminal, in order.

```sh
# Terminal 1
USERS_HTTP_PORT=8084 OTEL_SERVICE_NAME=grpc-users cargo run --locked -p users-service
# Terminal 2
USERS_SERVICE_URL="http://$HTTP_HOST:8084" OTEL_SERVICE_NAME=directory cargo run --locked -p grpc-demo --bin directory
# Terminal 3
OTEL_SERVICE_NAME=gateway cargo run --locked -p grpc-demo --bin gateway
```

Directory defaults to `DIRECTORY_ADDR=127.0.0.1:50051`. If you change it,
set `DIRECTORY_URL` in Gateway to the corresponding HTTP URI.

## Verify one trace

In another terminal, create a user and look up the returned ID. On a fresh
process the ID is 1. ID 0 always returns HTTP 404.

```sh
host=${HTTP_HOST:-127.0.0.1}
curl "http://$host:8084/users" -H 'Content-Type: application/json' \
  -d '{"name":"RPC demo","email":"rpc@example.com"}'
curl -i "http://$host:8083/lookup/1" \
  -H 'traceparent: 00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01'
curl -i "http://$host:8083/lookup/0"
```

Expect HTTP 200 with `"RPC demo"`, then 404. In Tempo, search for
`4bf92f3577b34da6a3ce929d0e0e4736` and check the parent chain above.
Use a fresh trace ID on subsequent runs. Directory allows three seconds
for Users, including the time to read the JSON body. Directory also wraps
the handler in a four-second Tower timeout inside the gRPC tracing layer.
This lets tracing return and record `DEADLINE_EXCEEDED` if the handler stalls.
Gateway allows five seconds including channel readiness, propagates the remaining budget as
`grpc-timeout` and enforces it through the unary response. Expect 504 for a
deadline, an empty 404 for a missing user and 502 for other upstream errors.

## Exercise the dashboard

```sh
docker compose -f examples/microservices/grafana/compose.yaml run --rm --no-deps \
  -e USERS_HTTP_PORT=8084 k6 run --no-usage-report /scripts/grpc.js
```

The [k6 scenario](loadtest.js) creates its own user. It sends 50 lookups
per second for two minutes, requesting ID 0 every tenth call. Override
the defaults with `-e RPC_RATE=100 -e RPC_DURATION=3m` before `k6`. Any
unexpected response or body, dropped iteration, or lookup P95 of 500 ms
or more fails the run. The latency threshold is a local demo check.

Open [gRPC lookups](http://127.0.0.1:3000/d/otel-kit-grpc). After a full
minute of traffic expect roughly 50 client calls/s, 45 OK/s, 5 NOT_FOUND/s,
10% client errors and 0% server errors. The server handles missing users
normally. The [dashboard](../grafana/dashboards/grpc.json) calculates
each error rate from the corresponding histogram's `error_type` label.
The two HTTP series should each track the RPC rate. Select a Span ID to
inspect the entire trace in Tempo. The last panel shows both HTTP logs.

Stop each service with Ctrl+C to flush telemetry. If you started Grafana
only for this demo, stop it with
`docker compose -f examples/microservices/grafana/compose.yaml stop lgtm`.
