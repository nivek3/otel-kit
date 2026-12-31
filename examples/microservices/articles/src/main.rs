mod users;

use std::{net::SocketAddr, sync::Arc};

use anyhow::Result;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use axum_otel_metrics::HttpMetricsLayerBuilder;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tower::ServiceBuilder;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};

use users::UsersClient;

#[derive(Debug, Serialize, Deserialize, Clone)]
struct Article {
    id: u64,
    title: String,
    content: String,
    author_id: u64,
}

#[derive(Debug, Deserialize)]
struct CreateArticle {
    title: String,
    content: String,
    author_id: u64,
}

#[derive(Clone, Debug)]
struct AppState {
    articles: Arc<tokio::sync::RwLock<Vec<Article>>>,
    users: UsersClient,
}

#[tracing::instrument(skip(state))]
async fn get_articles(State(state): State<AppState>) -> Json<Vec<Article>> {
    let articles = state.articles.read().await;
    Json(articles.clone())
}

#[tracing::instrument(skip(state))]
async fn get_article(
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<Json<Article>, (StatusCode, String)> {
    let articles = state.articles.read().await;
    let article = articles.iter().find(|a| a.id == id);
    match article {
        Some(article) => Ok(Json(article.clone())),
        None => Err((StatusCode::NOT_FOUND, "Article not found".to_string())),
    }
}

#[tracing::instrument(skip(state))]
async fn get_articles_by_author(
    State(state): State<AppState>,
    Path(author_id): Path<u64>,
) -> Result<Json<Vec<Article>>, (StatusCode, String)> {
    state.users.ensure_author_exists(author_id).await?;

    let articles = state.articles.read().await;
    let author_articles: Vec<Article> = articles
        .iter()
        .filter(|a| a.author_id == author_id)
        .cloned()
        .collect();
    Ok(Json(author_articles))
}

#[tracing::instrument(skip(state, payload))]
async fn create_article(
    State(state): State<AppState>,
    Json(payload): Json<CreateArticle>,
) -> Json<Article> {
    let mut articles = state.articles.write().await;
    let id = articles.len() as u64 + 1;
    let article = Article {
        id,
        title: payload.title,
        content: payload.content,
        author_id: payload.author_id,
    };
    articles.push(article.clone());
    Json(article)
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenv::dotenv().ok();
    let guard = otel_logger::init_logging_from_env(None)?;

    let state = AppState {
        articles: Arc::new(tokio::sync::RwLock::new(Vec::new())),
        users: UsersClient::from_env(),
    };

    let app = Router::new()
        .route("/articles", get(get_articles))
        .route("/articles/{id}", get(get_article))
        .route("/articles/author/{author_id}", get(get_articles_by_author))
        .route("/articles", post(create_article))
        .layer(
            ServiceBuilder::new()
                .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
                .layer(axum_otel::trace_layer())
                .layer(HttpMetricsLayerBuilder::new().build())
                .layer(PropagateRequestIdLayer::x_request_id()),
        )
        .with_state(state);

    let shutdown = axum_shutdown::signal()?;
    let host = std::env::var("HTTP_HOST").unwrap_or_else(|_| "0.0.0.0".into());
    let listener = TcpListener::bind((host.as_str(), 8082)).await?;
    tracing::info!("Articles service listening on {host}:8082");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown)
    .await?;

    guard.shutdown()
}
