//! In-process Tower overhead. No TCP, protobuf encoding or network exporter.
use std::{convert::Infallible, hint::black_box, time::Instant};

use http::{HeaderMap, Request, Response};
use http_body::{Body, Frame};
use http_body_util::{BodyExt, StreamBody};
use opentelemetry::{global, metrics::MeterProvider, trace::TracerProvider};
use opentelemetry_sdk::{
    metrics::{InMemoryMetricExporter, SdkMeterProvider},
    propagation::TraceContextPropagator,
    trace::{Sampler, SdkTracerProvider},
};
use tonic::{GrpcMethod, body::Body as TonicBody};
use tonic_otel::{ClientLayer, ServerLayer};
use tower::{Layer, Service, ServiceExt, service_fn};
use tracing_subscriber::layer::SubscriberExt;

const METHOD: &str = "bench.Echo/Call";
const ITERATIONS: usize = 10_000;

fn tower_request() -> Request<()> {
    Request::post("/bench.Echo/Call")
        .header(
            "traceparent",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
        )
        .body(())
        .unwrap()
}

// Match the extensions and non-empty erased body of a generated client.
fn tonic_request() -> Request<TonicBody> {
    Request::post("/bench.Echo/Call")
        .extension(GrpcMethod::new("bench.Echo", "Call"))
        .body(TonicBody::new(String::from("hello")))
        .unwrap()
}

async fn tonic_echo(
    mut req: Request<TonicBody>,
) -> Result<Response<impl Body<Data = &'static [u8], Error = Infallible>>, Infallible> {
    while let Some(frame) = req.body_mut().frame().await {
        black_box(frame.unwrap());
    }
    echo(req.map(drop)).await
}

async fn echo(
    req: Request<()>,
) -> Result<Response<impl Body<Data = &'static [u8], Error = Infallible>>, Infallible> {
    black_box(req);
    let mut trailers = HeaderMap::new();
    trailers.insert("grpc-status", "0".parse().unwrap());
    let frames = [
        Ok(Frame::data(b"hello".as_slice())),
        Ok(Frame::trailers(trailers)),
    ];
    Ok(Response::new(StreamBody::new(tokio_stream::iter(frames))))
}

async fn measure<S, R, B>(label: &str, mut service: S, request: fn() -> Request<R>) -> f64
where
    S: Service<Request<R>, Response = Response<B>>,
    S::Error: std::fmt::Debug,
    B: Body<Data = &'static [u8]>,
    B::Error: std::fmt::Debug,
{
    let mut samples = Vec::new();
    for round in 0..=11 {
        let start = Instant::now();
        for _ in 0..ITERATIONS {
            let response = service
                .ready()
                .await
                .unwrap()
                .call(black_box(request()))
                .await
                .unwrap();
            let mut body = std::pin::pin!(response.into_body());
            while let Some(frame) = body.frame().await {
                black_box(frame.unwrap());
            }
        }
        if round > 0 {
            samples.push(start.elapsed().as_secs_f64() * 1e9 / ITERATIONS as f64);
        }
    }
    samples.sort_by(f64::total_cmp);
    let median = samples[samples.len() / 2];
    println!(
        "{label:28} {median:8.0} ns/call   range {:.0}..{:.0}",
        samples[0],
        samples.last().unwrap()
    );
    median
}

fn overhead(label: &str, baseline: f64, traced: f64, both: f64) {
    println!(
        "{label} vs plain {:+.0} ns/call, metrics increment {:+.0} ns/call",
        both - baseline,
        both - traced
    );
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    global::set_text_map_propagator(TraceContextPropagator::new());
    let traces = SdkTracerProvider::builder()
        .with_sampler(Sampler::AlwaysOn)
        .build();
    let metrics = SdkMeterProvider::builder()
        .with_periodic_exporter(InMemoryMetricExporter::default())
        .build();
    let meter = metrics.meter("bench");
    let subscriber = tracing_subscriber::registry()
        .with(tracing_opentelemetry::layer().with_tracer(traces.tracer("bench")));
    let _guard = tracing::subscriber::set_default(subscriber);
    println!("Median of 11 batches of {ITERATIONS} calls after one warm-up batch");
    let client = ClientLayer::new("http://echo.test:50051").unwrap();
    let tonic = service_fn(tonic_echo);
    let baseline = measure("plain Tonic body", tonic, tonic_request).await;
    let traced = measure("Tonic tracing", client.layer(tonic), tonic_request).await;
    let both = measure(
        "Tonic tracing + metrics",
        client.clone().with_meter(&meter).layer(tonic),
        tonic_request,
    )
    .await;
    overhead("Tonic client", baseline, traced, both);

    let baseline = measure("plain Tower", service_fn(echo), tower_request).await;
    let client = client.with_methods(&[METHOD]);
    let server = ServerLayer::new().with_methods(&[METHOD]);
    let service = service_fn(echo);
    for (side, traced, both) in [
        (
            "client",
            client.layer(service),
            client.with_meter(&meter).layer(service),
        ),
        (
            "server",
            server.layer(service),
            server.with_meter(&meter).layer(service),
        ),
    ] {
        let traced = measure(&format!("{side} tracing"), traced, tower_request).await;
        let both = measure(&format!("{side} tracing + metrics"), both, tower_request).await;
        overhead(side, baseline, traced, both);
    }
    metrics.shutdown().expect("Metrics shutdown");
    traces.shutdown().expect("Traces shutdown");
}
