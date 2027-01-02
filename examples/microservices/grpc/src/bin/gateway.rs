use std::{env, time::Duration};

use anyhow::Result;
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use axum_otel_metrics::HttpMetricsLayerBuilder;
use http::StatusCode;
use tokio::{
    net::TcpListener,
    time::{Instant, timeout_at},
};
use tonic::{
    Code, Request,
    transport::{Channel, Endpoint},
};
use tonic_otel::{ClientLayer, TraceService, with_timeout};
use tower::{ServiceBuilder, ServiceExt};

use grpc_demo::directory_client::DirectoryClient;

type DirectoryChannel = TraceService<Channel>;

async fn lookup(
    State(channel): State<DirectoryChannel>,
    Path(id): Path<u64>,
) -> Result<Json<String>, StatusCode> {
    let deadline = Instant::now() + Duration::from_secs(5);
    // Reserve capacity before computing the budget sent to Directory.
    let channel = timeout_at(deadline, channel.ready_oneshot())
        .await
        .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    let mut directory = DirectoryClient::new(channel);
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .ok_or(StatusCode::GATEWAY_TIMEOUT)?;
    with_timeout(remaining, Request::new(id), |request| {
        directory.lookup(request)
    })
    .await
    .map(|reply| Json(reply.into_inner()))
    .map_err(|status| match status.code() {
        Code::NotFound => StatusCode::NOT_FOUND,
        Code::DeadlineExceeded => StatusCode::GATEWAY_TIMEOUT,
        _ => StatusCode::BAD_GATEWAY,
    })
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenv::dotenv().ok();
    let guard = otel_logger::init_logging_from_env(None)?;
    let target = env::var("DIRECTORY_URL").unwrap_or_else(|_| "http://127.0.0.1:50051".into());
    let channel = ServiceBuilder::new()
        .layer(ClientLayer::new(&target)?.with_metrics())
        .service(Endpoint::from_shared(target)?.connect_lazy());
    let app = Router::new()
        .route("/lookup/{id}", get(lookup))
        .layer(HttpMetricsLayerBuilder::new().build())
        .layer(axum_otel::trace_layer())
        .with_state(channel);
    let host = env::var("HTTP_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let listener = TcpListener::bind((host.as_str(), 8083)).await?;
    tracing::info!("Gateway listening on {}", listener.local_addr()?);
    axum::serve(listener, app)
        .with_graceful_shutdown(axum_shutdown::signal()?)
        .await?;
    guard.shutdown()
}

#[cfg(test)]
mod tests {
    use tokio_stream::wrappers::TcpListenerStream;
    use tonic::{Response, Status, transport::Server};

    use grpc_demo::directory_server::{Directory, DirectoryServer};

    use super::*;

    struct TestDirectory;

    #[tonic::async_trait]
    impl Directory for TestDirectory {
        async fn lookup(&self, request: Request<u64>) -> Result<Response<String>, Status> {
            assert!(request.metadata().contains_key("grpc-timeout"));
            match request.into_inner() {
                1 => Err(Status::deadline_exceeded("timeout")),
                2 => Err(Status::not_found("missing")),
                3 => Err(Status::cancelled("Timeout expired")),
                id => Ok(Response::new(format!("user {id}"))),
            }
        }
    }

    #[tokio::test]
    async fn gateway_sends_timeout_and_preserves_error_mapping() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint =
            Endpoint::from_shared(format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let task = tokio::spawn(
            Server::builder()
                .add_service(DirectoryServer::new(TestDirectory))
                .serve_with_incoming(TcpListenerStream::new(listener)),
        );
        let channel = ServiceBuilder::new()
            .layer(ClientLayer::from_uri(endpoint.uri()).unwrap())
            .service(endpoint.connect().await.unwrap());
        let Json(name) = lookup(State(channel.clone()), Path(42)).await.unwrap();
        assert_eq!(name, "user 42");
        for (id, expected) in [
            (1, StatusCode::GATEWAY_TIMEOUT),
            (2, StatusCode::NOT_FOUND),
            (3, StatusCode::BAD_GATEWAY),
        ] {
            let error = lookup(State(channel.clone()), Path(id)).await.unwrap_err();
            assert_eq!(error, expected);
        }
        task.abort();
    }
}
