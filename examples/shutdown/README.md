# Graceful shutdown

Run one example at a time from the repository root. Both use port 3000 and
register `axum_shutdown::signal()?` once. On Unix, SIGTERM also works.

## Databases, Redis and background work

The [shutdown example](shutdown.rs) uses in-memory SQLite.
To also check Redis, set `REDIS_URL` before starting the server.

```sh
# Optional: export REDIS_URL=redis://127.0.0.1:6379/
cargo run -p axum-shutdown-examples
```

In another terminal, start a request.

```sh
curl -i http://127.0.0.1:3000/slow
```

Press Ctrl+C in the server terminal during the three-second delay. The request
can still ping Redis if configured. If the ping fails or exceeds two seconds,
the request returns HTTP 503 and skips the write.

HTTP 200 means the worker's queue accepted the event. On normal shutdown,
the worker drains the queue into the SQLite table `request_events` before
the pools and logger shut down.

If the worker exits early, `event_tx.closed()` triggers graceful shutdown
without waiting for Ctrl+C. In-flight requests that can no longer enqueue an
event return HTTP 500. Pending events may be lost. The example logs the worker
error, closes the pools and logger, then returns the error.

Keep a handle to each pool outside the router. In-flight handlers may still
need a connection after the signal arrives. Close pools **after** the server
finishes and all tasks using the pools have exited.

- [SQLx](https://docs.rs/sqlx/latest/sqlx/struct.Pool.html#method.close) uses
  `db_pool.close().await` to wait for checked-out connections to return.
- With [deadpool-redis](https://docs.rs/deadpool/latest/deadpool/managed/struct.Pool.html#method.close),
  `redis_pool.close()` stops new checkouts. Return borrowed connections first.

Axum does not wait for detached tasks. Here the shutdown future releases
its sender when it completes. Once the router and handlers release the
remaining senders, the worker can finish without a second signal.
For a Redis subscriber or blocking command, arrange cancellation or a finite
timeout so that it can exit. Keep logging alive throughout cleanup.

## TLS and HTTP redirects

The [TLS example](tls.rs) uses `axum-server` with rustls. Generate a
one-day local certificate in a temporary directory with OpenSSL and start
the example in the same terminal.

```sh
cert_dir=$(mktemp -d)
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj '/CN=localhost' \
  -addext 'subjectAltName=IP:127.0.0.1' \
  -keyout "$cert_dir/key.pem" -out "$cert_dir/cert.pem"
echo "$cert_dir/cert.pem"
TLS_CERT="$cert_dir/cert.pem" TLS_KEY="$cert_dir/key.pem" cargo run -p axum-shutdown-examples --bin tls
```

In a second terminal, replace the path below with the certificate path
printed above. Follow the HTTP 308 redirect to HTTPS on port 3000.

```sh
curl -iL --cacert /path/to/cert.pem http://127.0.0.1:7878/slow
```

Press Ctrl+C when the server prints `HTTPS request started`. Both listeners
share an `axum_server::Control`, so one signal stops new connections on both
ports. The three-second request should return HTTP 200 and `done`. The
example allows up to ten seconds for active connections to finish.

## Acknowledgments

The signal handling design and shutdown examples draw on the
[graceful shutdown](https://github.com/tokio-rs/axum/blob/133278535090f868058bdc2969e74d63a00fd161/examples/graceful-shutdown/src/main.rs)
and [TLS graceful shutdown](https://github.com/tokio-rs/axum/blob/133278535090f868058bdc2969e74d63a00fd161/examples/tls-graceful-shutdown/src/main.rs)
examples by the axum Contributors. The upstream [MIT license](https://github.com/tokio-rs/axum/blob/133278535090f868058bdc2969e74d63a00fd161/LICENSE)
is included in [LICENSE-AXUM](../../crates/axum-shutdown/LICENSE-AXUM).
