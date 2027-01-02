//! Shared gRPC requests and in-memory trace and metric exporters for integration tests.
use std::{collections::HashMap, convert::Infallible};

use http::{Request, Response, uri::PathAndQuery};
use http_body::Frame;
use http_body_util::StreamBody;
use opentelemetry::{
    global,
    metrics::{Meter, MeterProvider},
    trace::{SpanKind, Status, TracerProvider},
};
use opentelemetry_sdk::{
    metrics::{
        InMemoryMetricExporter, SdkMeterProvider,
        data::{AggregatedMetrics, Histogram, HistogramDataPoint, MetricData},
    },
    propagation::TraceContextPropagator,
    trace::{InMemorySpanExporter, Sampler, SdkTracerProvider, SpanData},
};
use tonic::{GrpcMethod, Request as RpcRequest, Status as RpcStatus, body::Body};
use tonic_prost::ProstCodec;
use tracing::{level_filters::LevelFilter, subscriber::DefaultGuard};
use tracing_subscriber::layer::SubscriberExt;

pub fn capture() -> (InMemorySpanExporter, DefaultGuard) {
    capture_at(LevelFilter::INFO)
}

pub fn capture_at(level: LevelFilter) -> (InMemorySpanExporter, DefaultGuard) {
    global::set_text_map_propagator(TraceContextPropagator::new());
    let exporter = InMemorySpanExporter::default();
    let provider = SdkTracerProvider::builder()
        .with_sampler(Sampler::AlwaysOn)
        .with_span_limits(Default::default())
        .with_simple_exporter(exporter.clone())
        .build();
    let subscriber = tracing_subscriber::registry()
        .with(level)
        .with(tracing_opentelemetry::layer().with_tracer(provider.tracer("test")));
    (exporter, tracing::subscriber::set_default(subscriber))
}

pub fn attr(span: &SpanData, key: &str) -> Option<String> {
    span.attributes
        .iter()
        .find(|kv| kv.key.as_str() == key)
        .map(|kv| kv.value.to_string())
}

#[derive(Clone)]
pub struct Metrics {
    pub meter: Meter,
    provider: SdkMeterProvider,
    exporter: InMemoryMetricExporter,
}

impl Default for Metrics {
    fn default() -> Self {
        let exporter = InMemoryMetricExporter::default();
        let provider = SdkMeterProvider::builder()
            .with_periodic_exporter(exporter.clone())
            .build();
        let meter = provider.meter("test");
        Self {
            meter,
            provider,
            exporter,
        }
    }
}

impl Metrics {
    pub fn single_point(&self, name: &str, count: u64) -> HistogramDataPoint<f64> {
        let histograms = self.histograms();
        let mut points = histograms[name].data_points();
        let point = points.next().expect("expected a histogram point");
        assert_eq!(point.count(), count, "{name}");
        assert!(points.next().is_none(), "unexpected extra point for {name}");
        point.clone()
    }

    pub fn histograms(&self) -> HashMap<String, Histogram<f64>> {
        self.provider.force_flush().unwrap();
        let batches = self.exporter.get_finished_metrics().unwrap();
        let mut histograms = HashMap::new();
        for metric in batches
            .last()
            .into_iter()
            .flat_map(|b| b.scope_metrics())
            .flat_map(|s| s.metrics())
        {
            assert_eq!(metric.unit(), "s");
            let AggregatedMetrics::F64(MetricData::Histogram(histogram)) = metric.data() else {
                panic!("expected duration histogram");
            };
            assert!(
                histograms
                    .insert(metric.name().to_owned(), histogram.clone())
                    .is_none()
            );
        }
        histograms
    }
}

pub fn metric_attr(point: &HistogramDataPoint<f64>, name: &str) -> Option<String> {
    point
        .attributes()
        .find(|kv| kv.key.as_str() == name)
        .map(|kv| kv.value.to_string())
}

pub fn test_client_layer() -> tonic_otel::ClientLayer {
    tonic_otel::ClientLayer::new("http://echo.test:50051").unwrap()
}

pub type Codec = ProstCodec<String, String>;

pub fn path(method: &str) -> PathAndQuery {
    format!("/test.Echo/{method}").parse().unwrap()
}

// Tonic's generated clients attach GrpcMethod before calling Grpc.
pub fn request<T>(method: &'static str, message: T) -> RpcRequest<T> {
    let mut req = RpcRequest::new(message);
    req.extensions_mut()
        .insert(GrpcMethod::new("test.Echo", method));
    req
}

pub fn unknown_request() -> Request<()> {
    Request::post("/unknown.Service/secret?token=private")
        .body(())
        .unwrap()
}

pub async fn stalled_response(send_headers: bool) -> Result<Response<Body>, Infallible> {
    if !send_headers {
        std::future::pending::<()>().await;
    }
    let frames = tokio_stream::pending::<Result<Frame<_>, RpcStatus>>();
    Ok::<_, Infallible>(
        Response::builder()
            .header("content-type", "application/grpc")
            .body(Body::new(StreamBody::new(frames)))
            .unwrap(),
    )
}

pub fn span_pair<'a>(
    spans: &'a [SpanData],
    method: &str,
    code: &str,
) -> (&'a SpanData, &'a SpanData) {
    let name = format!("test.Echo/{method}");
    let matches: Vec<_> = spans
        .iter()
        .filter(|s| s.name == name && attr(s, "rpc.status_code").as_deref() == Some(code))
        .collect();
    assert_eq!(matches.len(), 2, "{spans:#?}");
    let find = |kind| *matches.iter().find(|s| s.span_kind == kind).unwrap();
    let client = find(SpanKind::Client);
    let server = find(SpanKind::Server);
    assert_eq!(
        client.span_context.trace_id(),
        server.span_context.trace_id()
    );
    assert_eq!(client.span_context.span_id(), server.parent_span_id);
    for span in [client, server] {
        assert_eq!(attr(span, "rpc.system.name").as_deref(), Some("grpc"));
        assert_eq!(attr(span, "rpc.method").as_deref(), Some(name.as_str()));
        assert_eq!(
            attr(span, "trace_id"),
            Some(client.span_context.trace_id().to_string())
        );
    }
    (client, server)
}

pub fn assert_dropped_server_call(spans: &[SpanData], metrics: &Metrics) {
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].span_kind, SpanKind::Server);
    assert_eq!(spans[0].status, Status::Unset);
    let point = metrics.single_point("rpc.server.call.duration", 1);
    for key in ["rpc.status_code", "error.type"] {
        assert_eq!(attr(&spans[0], key), None);
        assert_eq!(metric_attr(&point, key), None);
    }
}
