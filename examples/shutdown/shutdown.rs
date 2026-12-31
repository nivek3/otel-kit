//! Run `cargo run -p axum-shutdown-examples`, then request /slow
//! and press Ctrl+C while the request is in progress.
//!
//! Inspired by the axum Contributors' graceful shutdown example (MIT).
//! See the examples README for the source and license.

use std::{env, time::Duration};

use anyhow::Result;
use axum::{Router, extract::State, http::StatusCode, routing::get};
use deadpool_redis::{Config, Pool, Runtime, redis::cmd};
use otel_logger::Logger;
use sqlx::sqlite::SqlitePoolOptions;
use tokio::{
    net::TcpListener,
    sync::mpsc,
    time::{sleep, timeout},
};
use tracing::{error, info};

#[derive(Clone)]
struct AppState {
    redis: Option<Pool>,
    event_tx: mpsc::Sender<()>,
}

async fn slow(State(state): State<AppState>) -> Result<&'static str, StatusCode> {
    info!("request started, press Ctrl+C now");
    sleep(Duration::from_secs(3)).await;

    // A request may still need Redis after shutdown has started.
    if let Some(pool) = state.redis {
        let ping = async {
            let mut conn = pool.get().await?;
            cmd("PING").query_async::<String>(&mut conn).await?;
            Ok::<_, anyhow::Error>(())
        };
        if !matches!(timeout(Duration::from_secs(2), ping).await, Ok(Ok(()))) {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        info!("Redis ping succeeded");
    }

    state
        .event_tx
        .send(())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok("request event queued\n")
}

#[tokio::main]
async fn main() -> Result<()> {
    let guard = Logger::new("shutdown-example").init()?;
    let shutdown = axum_shutdown::signal()?;
    let listener = TcpListener::bind("127.0.0.1:3000").await?;
    let redis = match env::var("REDIS_URL") {
        Ok(url) => Some(Config::from_url(url).create_pool(Some(Runtime::Tokio1))?),
        Err(env::VarError::NotPresent) => None,
        Err(err) => return Err(err.into()),
    };
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        // Closing the only connection would discard the in-memory database.
        .idle_timeout(None)
        .max_lifetime(None)
        .connect("sqlite::memory:")
        .await?;
    sqlx::query("CREATE TABLE request_events (id INTEGER PRIMARY KEY)")
        .execute(&db)
        .await?;

    // The shutdown future drops its sender when either branch completes.
    // Once the router and handlers drop theirs, the worker can finish draining.
    let (event_tx, mut event_rx) = mpsc::channel(32);
    let writer = db.clone();
    let worker = tokio::spawn(async move {
        while event_rx.recv().await.is_some() {
            sqlx::query("INSERT INTO request_events DEFAULT VALUES")
                .execute(&writer)
                .await?;
            info!("request event saved to SQLite");
        }
        Ok::<_, sqlx::Error>(())
    });

    let app = Router::new()
        .route("/slow", get(slow))
        .with_state(AppState {
            redis: redis.clone(),
            event_tx: event_tx.clone(),
        });
    info!("try curl http://127.0.0.1:3000/slow");
    let server_result = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            tokio::select! {
                () = shutdown => info!("shutdown requested, waiting for active requests"),
                () = event_tx.closed() => info!("request event worker stopped, shutting down"),
            }
        })
        .await;
    let worker_result = worker.await;
    match &worker_result {
        Ok(Ok(())) => {}
        Ok(Err(error)) => error!(%error, "failed to save request event to SQLite"),
        Err(error) => error!(%error, "request event worker failed"),
    }

    // Attempt all cleanup before propagating server or worker errors.
    if let Some(pool) = redis {
        pool.close();
        info!("Redis pool closed");
    }
    db.close().await;
    info!("SQLite pool closed, shutting down logging");
    let log_result = guard.shutdown();
    server_result?;
    worker_result??;
    log_result
}
