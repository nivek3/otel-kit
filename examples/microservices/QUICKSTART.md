# Microservices quick start

Choose how you want to run Articles and Users.

- [Run the Grafana demo](README.md#grafana-demo) with Grafana LGTM.
  Start the container, run both Rust services and generate traffic with k6.
  Inspect request rates, latency, traces and logs in one dashboard.
- [Run from source](README.md#run-from-source) with Cargo alone and
  [verify trace propagation](README.md#verify-propagation) using curl.
- [Use the prebuilt containers](README.md#docker-compose) to try the
  separate file logging setup with Grafana Alloy.

The Grafana demo uses OTLP directly. Query Loki with
`{service_name=~"articles|users"}` and add `| trace_id="<trace ID>"`
to find both responses for a lookup.
