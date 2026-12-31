# axum-shutdown

Use `axum_shutdown::signal()?` with Axum's `with_graceful_shutdown` to stop
on Ctrl+C or Unix SIGTERM. The only runtime dependency is Tokio.

## Usage

```rust,no_run
use axum::{Router, routing::get};
use tokio::net::TcpListener;

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    let shutdown = axum_shutdown::signal()?;
    let app = Router::new().route("/", get(|| async { "OK" }));
    let listener = TcpListener::bind("127.0.0.1:3000").await?;

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await
}
```

Register the signal before starting the server so registration errors reach
the caller. Axum stops accepting connections and waits for in-flight requests.
Set request deadlines in your application if handlers can run indefinitely.

## Examples

The [shutdown examples](https://github.com/nivek3/otel-kit/tree/main/examples/shutdown)
show how to drain background work before closing SQLite and Redis, and how to
stop HTTP and HTTPS listeners together with `axum_server::Control`.

## Acknowledgments

The signal handling design and shutdown examples draw on the
[graceful shutdown](https://github.com/tokio-rs/axum/blob/133278535090f868058bdc2969e74d63a00fd161/examples/graceful-shutdown/src/main.rs)
and [TLS graceful shutdown](https://github.com/tokio-rs/axum/blob/133278535090f868058bdc2969e74d63a00fd161/examples/tls-graceful-shutdown/src/main.rs)
examples by the axum Contributors. The upstream [MIT license](https://github.com/tokio-rs/axum/blob/133278535090f868058bdc2969e74d63a00fd161/LICENSE)
is included in this package as `LICENSE-AXUM`.
