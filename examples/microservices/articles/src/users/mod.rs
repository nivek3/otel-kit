use std::{pin::Pin, sync::Arc, time::Duration};

use axum::http::{Extensions, StatusCode};
use reqwest::{Request, Response};
use reqwest_middleware::{ClientBuilder, ClientWithMiddleware, Error, Next};
use reqwest_retry::{RetryTransientMiddleware, policies::ExponentialBackoff};
use reqwest_tracing::TracingMiddleware;
use tokio::time::{error::Elapsed, timeout};

const AUTHOR_LOOKUP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug)]
pub(super) struct UsersClient {
    base_url: Arc<str>,
    client: ClientWithMiddleware,
}

impl UsersClient {
    pub(super) fn from_env() -> Self {
        let base_url =
            std::env::var("USERS_SERVICE_URL").unwrap_or_else(|_| "http://localhost:8081".into());
        Self::new(&base_url, build_http_client(reqwest::Client::new()))
    }

    fn new(base_url: &str, client: ClientWithMiddleware) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').into(),
            client,
        }
    }

    pub(super) async fn ensure_author_exists(
        &self,
        author_id: u64,
    ) -> Result<(), (StatusCode, String)> {
        let url = format!("{}/users/{author_id}", self.base_url);
        let status = match self.client.get(url).send().await {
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
            Err(Error::Middleware(err)) if err.is::<Elapsed>() => StatusCode::GATEWAY_TIMEOUT,
            _ => StatusCode::BAD_GATEWAY,
        };
        Err((status, "Failed to verify author".into()))
    }
}

fn lookup_timeout<'a>(
    req: Request,
    extensions: &'a mut Extensions,
    next: Next<'a>,
) -> Pin<Box<dyn Future<Output = Result<Response, Error>> + Send + 'a>> {
    Box::pin(async move {
        timeout(AUTHOR_LOOKUP_TIMEOUT, next.run(req, extensions))
            .await
            .map_err(Error::middleware)?
    })
}

fn build_http_client(client: reqwest::Client) -> ClientWithMiddleware {
    let retry_policy = ExponentialBackoff::builder().build_with_max_retries(3);
    ClientBuilder::new(client)
        // Keep tracing outermost so one client span records the timeout.
        // Wrap retries and backoff in one deadline so RetryError cannot hide Elapsed.
        .with(TracingMiddleware::default())
        .with(lookup_timeout)
        .with(RetryTransientMiddleware::new_with_policy(retry_policy))
        .build()
}

#[cfg(test)]
mod tests;
