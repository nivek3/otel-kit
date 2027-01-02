//! Generated client and server for the Directory service.

tonic::include_proto!("demo.v1");

/// Known RPC path for the server tracing layer, before Tonic dispatches the request.
pub const LOOKUP: &str = "/demo.v1.Directory/Lookup";

#[cfg(test)]
mod tests {
    use tonic::{Code, GrpcMethod, Status, body::Body};
    use tonic_otel::ClientLayer;
    use tower::{ServiceBuilder, service_fn};

    use super::{LOOKUP, directory_client::DirectoryClient};

    #[tokio::test]
    async fn generated_client_sends_the_registered_method_on_a_relative_uri() {
        let service = service_fn(|request: http::Request<Body>| async move {
            let method = request.extensions().get::<GrpcMethod>().unwrap();
            assert!(request.uri().authority().is_none());
            assert_eq!(request.uri().path(), LOOKUP);
            assert_eq!(format!("/{}/{}", method.service(), method.method()), LOOKUP);
            Err::<http::Response<Body>, _>(Status::not_found("missing"))
        });
        let traced = ServiceBuilder::new()
            .layer(ClientLayer::new("http://directory.test:50051").unwrap())
            .service(service);
        let error = DirectoryClient::new(traced)
            .lookup(42_u64)
            .await
            .unwrap_err();
        assert_eq!(error.code(), Code::NotFound);
    }
}
