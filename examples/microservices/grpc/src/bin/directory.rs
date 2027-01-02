use std::{env, time::Duration};

use anyhow::Result;
use http::StatusCode;
use reqwest_middleware::{ClientBuilder, ClientWithMiddleware};
use reqwest_tracing::TracingMiddleware;
use serde::Deserialize;
use tonic::{Request, Response, Status, body::Body, transport::Server};
use tonic_otel::ServerLayer;
use tower::{filter::FilterLayer, timeout::TimeoutLayer};

use grpc_demo::{
    LOOKUP,
    directory_server::{Directory, DirectoryServer},
};

#[derive(Deserialize)]
struct User {
    name: String,
}

struct Users {
    base: reqwest::Url,
    http: ClientWithMiddleware,
}

#[tonic::async_trait]
impl Directory for Users {
    async fn lookup(&self, request: Request<u64>) -> Result<Response<String>, Status> {
        let id = request.into_inner();
        let url = self
            .base
            .join(&format!("users/{id}"))
            .map_err(|_| Status::internal("invalid users URL"))?;
        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|error| match error {
                reqwest_middleware::Error::Reqwest(e) if e.is_timeout() => {
                    Status::deadline_exceeded("users timed out")
                }
                _ => Status::unavailable("users unavailable"),
            })?;
        match response.status() {
            StatusCode::OK => {
                let user = response.json::<User>().await.map_err(|error| {
                    if error.is_timeout() {
                        Status::deadline_exceeded("users timed out")
                    } else {
                        Status::internal("invalid user")
                    }
                })?;
                Ok(Response::new(user.name))
            }
            StatusCode::NOT_FOUND => Err(Status::not_found("user not found")),
            _ => Err(Status::unavailable("users unavailable")),
        }
    }
}

// Generated Tonic routes match the path only. gRPC requires POST.
fn require_post(request: http::Request<Body>) -> Result<http::Request<Body>, Status> {
    if request.method() != http::Method::POST {
        return Err(Status::unimplemented("unknown method"));
    }
    Ok(request)
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenv::dotenv().ok();
    let guard = otel_logger::init_logging_from_env(None)?;
    let url = env::var("USERS_SERVICE_URL").unwrap_or_else(|_| "http://127.0.0.1:8081".into());
    let users = Users {
        base: format!("{}/", url.trim_end_matches('/')).parse()?,
        http: ClientBuilder::new(
            reqwest::Client::builder()
                .timeout(Duration::from_secs(3))
                .build()?,
        )
        .with(TracingMiddleware::default())
        .build(),
    };
    let addr = env::var("DIRECTORY_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:50051".into())
        .parse()?;
    tracing::info!("Directory listening on {addr}");
    Server::builder()
        .layer(ServerLayer::new().with_methods(&[LOOKUP]).with_metrics())
        // Keep the timeout inside tracing so both peers see DEADLINE_EXCEEDED.
        .layer(TimeoutLayer::new(Duration::from_secs(4)))
        .layer(FilterLayer::new(require_post))
        .add_service(DirectoryServer::new(users))
        .serve_with_shutdown(addr, axum_shutdown::signal()?)
        .await?;
    guard.shutdown()
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use axum::{Router, body::Body as HttpBody, routing::get};
    use tokio::net::TcpListener;
    use tokio_stream::StreamExt;
    use tonic::Code;

    use super::*;

    #[test]
    fn directory_rejects_non_post_requests() {
        let request = http::Request::get(LOOKUP).body(Body::empty()).unwrap();
        assert_eq!(
            require_post(request).unwrap_err().code(),
            Code::Unimplemented
        );
    }

    #[tokio::test]
    async fn users_timeout_includes_the_response_body() {
        let app = Router::new()
            .route(
                "/users/1",
                get(|| async {
                    let chunks =
                        tokio_stream::once(Ok::<_, Infallible>("{")).chain(tokio_stream::pending());
                    HttpBody::from_stream(chunks)
                }),
            )
            .route("/users/2", get(|| async { "invalid JSON" }))
            .route("/users/3", get(std::future::pending::<String>));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let users = Users {
            base: format!("http://{}/", listener.local_addr().unwrap())
                .parse()
                .unwrap(),
            http: ClientBuilder::new(
                reqwest::Client::builder()
                    .no_proxy()
                    .timeout(Duration::from_millis(250))
                    .build()
                    .unwrap(),
            )
            .build(),
        };
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        for (id, expected) in [
            (1, Code::DeadlineExceeded),
            (2, Code::Internal),
            (3, Code::DeadlineExceeded),
            (4, Code::NotFound),
        ] {
            let error = users.lookup(Request::new(id)).await.unwrap_err();
            assert_eq!(error.code(), expected, "user {id}");
        }
        task.abort();
    }
}
