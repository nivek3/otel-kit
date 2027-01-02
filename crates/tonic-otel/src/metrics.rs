use std::{borrow::Cow, time::Instant};

use opentelemetry::{
    KeyValue,
    metrics::{Histogram, Meter},
};

use crate::{SpanKind, classifier::Outcome, layer::ClientTarget};

// OpenTelemetry gRPC call duration boundaries, in seconds.
const BOUNDS: &[f64] = &[
    0., 0.00001, 0.00005, 0.0001, 0.0003, 0.0006, 0.0008, 0.001, 0.002, 0.003, 0.004, 0.005, 0.006,
    0.008, 0.01, 0.013, 0.016, 0.02, 0.025, 0.03, 0.04, 0.05, 0.065, 0.08, 0.1, 0.13, 0.16, 0.2,
    0.25, 0.3, 0.4, 0.5, 0.65, 0.8, 1., 2., 5., 10., 20., 50., 100.,
];

pub(crate) fn duration_histogram(meter: &Meter, kind: SpanKind) -> Histogram<f64> {
    let name: &str = match kind {
        SpanKind::Server => "rpc.server.call.duration",
        SpanKind::Client => "rpc.client.call.duration",
    };
    meter
        .f64_histogram(name)
        .with_description("Duration of a gRPC call including the response stream")
        .with_unit("s")
        .with_boundaries(BOUNDS.to_vec())
        .build()
}

#[derive(Debug)]
pub(crate) struct Timer {
    start: Instant,
    histogram: Histogram<f64>,
    attributes: Vec<KeyValue>,
}

impl Timer {
    pub(crate) fn start(histogram: &Histogram<f64>) -> Self {
        Self {
            start: Instant::now(),
            histogram: histogram.clone(),
            attributes: Vec::with_capacity(6),
        }
    }

    pub(crate) fn record_request(
        &mut self,
        method: Cow<'static, str>,
        target: Option<&ClientTarget>,
    ) {
        let attributes = &mut self.attributes;
        attributes.push(KeyValue::new("rpc.system.name", "grpc"));
        attributes.push(KeyValue::new("rpc.method", method));
        // Only use an explicitly configured client target as a metric label.
        if let Some(target) = target {
            attributes.push(KeyValue::new("server.address", target.address.clone()));
            if let Some(port) = target.port {
                attributes.push(KeyValue::new("server.port", i64::from(port)));
            }
        }
    }

    pub(crate) fn finish(mut self, outcome: Outcome) {
        if let Some(status) = outcome.status {
            self.attributes
                .push(KeyValue::new("rpc.status_code", status));
        }
        if let Some(kind) = outcome.error_type {
            self.attributes.push(KeyValue::new("error.type", kind));
        }
        self.histogram
            .record(self.start.elapsed().as_secs_f64(), &self.attributes);
    }
}
