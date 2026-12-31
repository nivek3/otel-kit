use std::net::SocketAddr;

use anyhow::Result;
use axum::extract::Query;
use axum::{Router, routing::get};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tower::ServiceBuilder;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tracing::info;

#[derive(Debug, Deserialize, Serialize)]
pub struct HelloQuery {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<usize>,
}

#[tracing::instrument(skip(_q))]
async fn hello(_q: Query<HelloQuery>) -> &'static str {
    "Hello world!"
}

async fn health() -> &'static str {
    "OK"
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenv::dotenv().ok();

    let guard = otel_logger::init_logging_from_env(None)?;

    // Setup Axum router and server
    let app = Router::new()
        .route("/hello", get(hello))
        .layer(
            ServiceBuilder::new()
                .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
                .layer(axum_otel::trace_layer())
                .layer(PropagateRequestIdLayer::x_request_id()),
        )
        .route("/health", get(health)); // Registered outside the tracing and request ID layers.

    let shutdown = axum_shutdown::signal()?;
    let listener = TcpListener::bind("0.0.0.0:8080").await?;
    info!("Server is running on http://0.0.0.0:8080");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown)
    .await?;

    guard.shutdown()
}
