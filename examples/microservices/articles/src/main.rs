use std::sync::Arc;

use anyhow::Result;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use otel_logger::Logger;
use reqwest_middleware::{ClientBuilder, ClientWithMiddleware};
use reqwest_retry::{RetryTransientMiddleware, policies::ExponentialBackoff};
use reqwest_tracing::TracingMiddleware;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tower::ServiceBuilder;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};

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
    http_client: ClientWithMiddleware,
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
    let base_url =
        std::env::var("USERS_SERVICE_URL").unwrap_or_else(|_| "http://localhost:8081".to_string());
    ensure_author_exists(&state.http_client, &base_url, author_id).await?;

    let articles = state.articles.read().await;
    let author_articles: Vec<Article> = articles
        .iter()
        .filter(|a| a.author_id == author_id)
        .cloned()
        .collect();
    Ok(Json(author_articles))
}

async fn ensure_author_exists(
    client: &ClientWithMiddleware,
    base_url: &str,
    author_id: u64,
) -> Result<(), (StatusCode, String)> {
    let url = format!("{base_url}/users/{author_id}");
    let status = match client.get(url).send().await {
        Ok(res) if res.status().is_success() => return Ok(()),
        Ok(res) if res.status() == StatusCode::NOT_FOUND => {
            return Err((
                StatusCode::NOT_FOUND,
                format!("Author with id {author_id} not found"),
            ));
        }
        Err(err) if err.is_builder() => {
            tracing::error!("Failed to build Users service request");
            StatusCode::INTERNAL_SERVER_ERROR
        }
        _ => StatusCode::BAD_GATEWAY,
    };
    Err((status, "Failed to verify author".into()))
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

fn build_http_client(client: reqwest::Client) -> ClientWithMiddleware {
    let retry_policy = ExponentialBackoff::builder().build_with_max_retries(3);
    ClientBuilder::new(client)
        // Keep tracing outside retries so all attempts share one client span.
        .with(TracingMiddleware::default())
        .with(RetryTransientMiddleware::new_with_policy(retry_policy))
        .build()
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenv::dotenv().ok();
    let logger = Logger::from_env(Some("LOG"))?;
    let _guard = logger.init()?;

    let state = AppState {
        articles: Arc::new(tokio::sync::RwLock::new(Vec::new())),
        http_client: build_http_client(reqwest::Client::new()),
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
                .layer(PropagateRequestIdLayer::x_request_id()),
        )
        .with_state(state);

    let listener = TcpListener::bind("0.0.0.0:8082").await?;
    tracing::info!("Articles service listening on 0.0.0.0:8082");
    axum::serve(listener, app.into_make_service()).await?;

    Ok(())
}

#[cfg(test)]
mod tests;
