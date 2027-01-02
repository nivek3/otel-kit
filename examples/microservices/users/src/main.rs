use std::{net::SocketAddr, sync::Arc};

use anyhow::Result;
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use axum_otel_metrics::HttpMetricsLayerBuilder;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tower::ServiceBuilder;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};

#[derive(Debug, Serialize, Deserialize, Clone)]
struct User {
    id: u64,
    name: String,
    email: String,
}

#[derive(Debug, Deserialize)]
struct CreateUser {
    name: String,
    email: String,
}

#[derive(Clone, Debug)]
struct AppState {
    users: Arc<tokio::sync::RwLock<Vec<User>>>,
}

#[tracing::instrument(skip(state))]
async fn get_users(State(state): State<AppState>) -> Json<Vec<User>> {
    let users = state.users.read().await;
    Json(users.clone())
}

async fn health() -> &'static str {
    "OK"
}

#[tracing::instrument(skip(state))]
async fn get_user(
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<Json<User>, (axum::http::StatusCode, String)> {
    let users = state.users.read().await;
    let user = users.iter().find(|u| u.id == id);
    match user {
        Some(user) => Ok(Json(user.clone())),
        None => Err((
            axum::http::StatusCode::NOT_FOUND,
            "User not found".to_string(),
        )),
    }
}

#[tracing::instrument(skip(state, payload))]
async fn create_user(State(state): State<AppState>, Json(payload): Json<CreateUser>) -> Json<User> {
    let mut users = state.users.write().await;
    let id = users.len() as u64 + 1;
    let user = User {
        id,
        name: payload.name,
        email: payload.email,
    };
    users.push(user.clone());
    Json(user)
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenv::dotenv().ok();
    let guard = otel_logger::init_logging_from_env(None)?;

    let state = AppState {
        users: Arc::new(tokio::sync::RwLock::new(Vec::new())),
    };

    let app = Router::new()
        .route("/users", get(get_users))
        .route("/users/{id}", get(get_user))
        .route("/users", post(create_user))
        .layer(
            ServiceBuilder::new()
                .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
                .layer(axum_otel::trace_layer())
                .layer(HttpMetricsLayerBuilder::new().build())
                .layer(PropagateRequestIdLayer::x_request_id()),
        )
        .route("/health", get(health)) // Registered outside the tracing and request ID layers.
        .with_state(state);

    let shutdown = axum_shutdown::signal()?;
    let host = std::env::var("HTTP_HOST").unwrap_or_else(|_| "0.0.0.0".into());
    let port = std::env::var("USERS_HTTP_PORT")
        .unwrap_or_else(|_| "8081".into())
        .parse::<u16>()?;
    let listener = TcpListener::bind((host.as_str(), port)).await?;
    tracing::info!("Users service listening on {host}:{port}");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown)
    .await?;

    guard.shutdown()
}
