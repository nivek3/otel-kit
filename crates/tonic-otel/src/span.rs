use http::Request;
use opentelemetry::{Context, trace::TraceContextExt as _};
use otel_http::{
    context::set_otel_parent,
    propagation::{extract_context_from_headers, inject_context_into_request},
};
use tracing::{Span, field::Empty};
use tracing_opentelemetry::OpenTelemetrySpanExt as _;

use crate::{
    SpanKind,
    classifier::Outcome,
    layer::{ClientTarget, server_address},
};

/// Return the remote context separately when a filtered server span cannot carry it.
pub(crate) fn start_span<B>(
    kind: SpanKind,
    target: Option<&ClientTarget>,
    request: &mut Request<B>,
    method: &str,
) -> (Span, Option<Context>) {
    let name = if method == "_OTHER" { "grpc" } else { method };
    // Use the configured channel target even when a client overrides :authority.
    let address = match target {
        Some(target) => Some((target.address.as_ref(), target.port)),
        None => request.uri().authority().and_then(server_address),
    };
    // Keep the tracing target stable for existing subscriber filters.
    let span = tracing::info_span!(
        target: "tonic_otel::span",
        "grpc",
        otel.name = name,
        otel.kind = match kind { SpanKind::Client => "client", SpanKind::Server => "server" },
        rpc.system.name = "grpc",
        rpc.method = method,
        rpc.status_code = Empty,
        server.address = address.map(|(host, _)| host),
        server.port = address.and_then(|(_, port)| port).map(i64::from),
        network.peer.address = Empty,
        network.peer.port = Empty,
        trace_id = Empty,
        error.type = Empty,
        otel.status_code = Empty,
    );
    match kind {
        SpanKind::Server => {
            set_otel_parent(request.headers(), &span);
            #[cfg(feature = "peer")]
            if !span.is_disabled() {
                record_peer(&span, request.extensions());
            }
            // A filter on just the OTel layer can leave the tracing span enabled.
            if !span.context().has_active_span() {
                let parent = extract_context_from_headers(request.headers());
                if parent.span().span_context().is_remote()
                    && parent.span().span_context().is_valid()
                {
                    return (span, Some(parent));
                }
            }
        }
        SpanKind::Client => {
            let context = client_context(&span);
            let id = context.span().span_context().trace_id();
            if id != opentelemetry::TraceId::INVALID {
                span.record("trace_id", tracing::field::display(id));
                inject_context_into_request(&context, request);
            }
        }
    }
    (span, None)
}

fn client_context(span: &Span) -> Context {
    let context = span.context();
    if context.has_active_span() {
        return context;
    }

    let current = Context::current();
    if !current.has_active_span() {
        return Span::current().context();
    }

    // With context activation disabled, entering a handler leaves the remote
    // parent attached. Only prefer a tracing span from that same trace.
    if current.span().span_context().is_remote() {
        let handler = Span::current().context();
        if handler.span().span_context().trace_id() == current.span().span_context().trace_id() {
            return handler;
        }
    }
    current
}

pub(crate) fn record_outcome(span: &Span, outcome: Outcome) {
    if let Some(status) = outcome.status {
        span.record("rpc.status_code", status);
    }
    if let Some(error_type) = outcome.error_type {
        tracing::record_all!(span, otel.status_code = "ERROR", error.type = error_type);
    }
}

#[cfg(feature = "peer")]
fn record_peer(span: &Span, extensions: &http::Extensions) {
    use tonic::transport::server::TcpConnectInfo;

    // Tonic also inserts the underlying TCP info for its built-in TLS transport.
    if let Some(peer) = extensions
        .get::<TcpConnectInfo>()
        .and_then(TcpConnectInfo::remote_addr)
    {
        span.record("network.peer.address", tracing::field::display(peer.ip()));
        span.record("network.peer.port", i64::from(peer.port()));
        return;
    }
    #[cfg(unix)]
    if let Some(path) = extensions
        .get::<tonic::transport::server::UdsConnectInfo>()
        .and_then(|info| info.peer_addr.as_ref())
        .and_then(|addr| addr.as_pathname())
        .and_then(|path| path.to_str())
    {
        span.record("network.peer.address", path);
    }
}
