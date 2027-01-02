//! Tower service contract, including non-Clone inner services.
use std::{
    future::{Ready, ready},
    io,
    task::{Context, Poll, Waker},
};

use http::{Request, Response};
use tonic::body::Body;
use tonic_otel::{ClientLayer, ServerLayer};
use tower::{Layer, Service, ServiceExt};

#[derive(Default)]
struct Inner {
    ready: bool,
    fail: bool,
    calls: usize,
}

impl Service<Request<()>> for Inner {
    type Response = Response<Body>;
    type Error = io::Error;
    type Future = Ready<Result<Self::Response, Self::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        if self.fail {
            return Poll::Ready(Err(io::Error::other("closed")));
        }
        if !self.ready {
            self.ready = true;
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _: Request<()>) -> Self::Future {
        assert!(std::mem::take(&mut self.ready));
        self.calls += 1;
        ready(Ok(Response::new(Body::empty())))
    }
}

#[tokio::test]
async fn readiness_and_call_use_the_same_non_clone_service() {
    for mut service in [
        ServerLayer::new().layer(Inner::default()),
        ClientLayer::new("http://test.local")
            .unwrap()
            .layer(Inner::default()),
    ] {
        let mut cx = Context::from_waker(Waker::noop());
        assert!(service.poll_ready(&mut cx).is_pending());
        assert!(service.get_ref().ready);
        service
            .ready()
            .await
            .unwrap()
            .call(Request::new(()))
            .await
            .unwrap();
        assert_eq!(service.get_ref().calls, 1);

        service.get_mut().fail = true;
        let error = service.ready().await.err().expect("readiness error");
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().to_string(),
            "closed"
        );
        assert_eq!(service.into_inner().calls, 1);
    }
}
