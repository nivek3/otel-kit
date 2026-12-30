//! HTTP request span creation utilities.
//!
//! [`make_request_span`] sets attributes that match [OpenTelemetry HTTP server spans](https://opentelemetry.io/docs/specs/semconv/http/http-spans/)
//! (for example `server.address`, `user_agent.original`, `url.path`, `url.scheme`, `network.protocol.*`).
//! See the [`axum_otel` crate](https://docs.rs/axum-otel) documentation for a migration table from older attribute names.

use http::Request;
use tracing::{Level, Span, field::Empty};

use crate::{context, dyn_span, fields};

/// Creates a new [`Span`] and customizes it before applying the remote parent.
///
/// The `customize_span` callback runs synchronously exactly once after common
/// HTTP fields are recorded and before the parent context is applied.
/// Adapter-owned `otel.name` and `otel.kind` values must be recorded in this
/// callback because they cannot be changed after the OpenTelemetry span is
/// materialized.
///
/// # Example
///
/// ```rust
/// use http::Request;
/// use tracing::Level;
/// use otel_http::span::make_request_span;
///
/// let request = Request::builder().uri("/items").body(()).unwrap();
/// let _span = make_request_span(Level::INFO, &request, |span| {
///     span.record("http.route", "/items");
/// });
/// ```
///
/// # Panics
///
/// Panics if the `customize_span` callback panics.
pub fn make_request_span<B>(
    level: Level,
    request: &Request<B>,
    customize_span: impl FnOnce(&Span),
) -> Span {
    let span = dyn_span!(
        level,
        "request",
        // HTTP request
        http.request.method = %fields::extract_http_method(request),
        http.route = Empty,

        // Server and client
        server.address = Empty,
        server.port = Empty,
        client.address = Empty,
        user_agent.original = Empty,

        // Network protocol
        network.protocol.name = fields::extract_network_protocol_name(request),
        network.protocol.version = Empty,

        // Correlation IDs
        request_id = Empty,
        trace_id = Empty,

        // URL
        url.path = fields::extract_url_path(request),
        url.query = Empty,
        url.scheme = Empty,

        // Response and errors
        http.response.status_code = Empty,
        error.type = Empty,

        // OpenTelemetry span
        otel.name = Empty,
        otel.kind = Empty,
        otel.status_code = Empty,
        otel.status_description = Empty
    );

    if !span.is_disabled() {
        let authority = http_extract::extract_request_authority(request).unwrap_or(None);
        let server = authority.as_ref();

        tracing::record_all!(
            span,
            server.address = server.map(|a| a.host().trim_start_matches('[').trim_end_matches(']')),
            server.port = server.and_then(|a| a.port_u16()).map(i64::from),
            user_agent.original = fields::extract_user_agent(request).unwrap_or(None),
            network.protocol.version = fields::extract_network_protocol_version(request),
            request_id = fields::extract_request_request_id(request).unwrap_or(None),
            url.query = fields::extract_url_query(request),
            url.scheme = fields::extract_request_url_scheme(request).unwrap_or(None)
        );
    }

    customize_span(&span);
    context::set_otel_parent(request.headers(), &span);
    span
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::{HeaderValue, Method, Version};
    use opentelemetry::{
        global,
        trace::{SpanKind, TracerProvider as _},
    };
    use opentelemetry_sdk::{
        Resource,
        propagation::TraceContextPropagator,
        trace::{InMemorySpanExporter, Sampler, SdkTracerProvider},
    };
    use rstest::rstest;
    use tracing::field;
    use tracing_subscriber::{Registry, layer::SubscriberExt as _};

    fn span_attr(span: &opentelemetry_sdk::trace::SpanData, key: &str) -> Option<String> {
        span.attributes
            .iter()
            .find(|kv| kv.key.as_str() == key)
            .map(|kv| {
                let value = kv.value.to_string();
                value
                    .strip_prefix('"')
                    .and_then(|unquoted| unquoted.strip_suffix('"'))
                    .unwrap_or(&value)
                    .to_string()
            })
    }

    fn export_request_span(request: Request<()>) -> opentelemetry_sdk::trace::SpanData {
        let exporter = InMemorySpanExporter::default();
        let provider = SdkTracerProvider::builder()
            .with_sampler(Sampler::AlwaysOn)
            .with_simple_exporter(exporter.clone())
            .with_resource(Resource::builder().build())
            .build();

        let tracer = provider.tracer("http-span-test");
        let subscriber =
            Registry::default().with(tracing_opentelemetry::OpenTelemetryLayer::new(tracer));

        tracing::subscriber::with_default(subscriber, || {
            make_request_span(Level::INFO, &request, |_| {});
        });

        provider.force_flush().expect("spans should flush");
        let request_span = exporter
            .get_finished_spans()
            .expect("finished spans should be available")
            .into_iter()
            .find(|span| span.name == "request")
            .expect("request span should be exported");

        provider.shutdown().expect("provider should shut down");
        request_span
    }

    #[test]
    fn disabled_request_span_still_runs_customization() {
        tracing::subscriber::with_default(tracing::subscriber::NoSubscriber::default(), || {
            let mut called = false;
            let span = make_request_span(Level::INFO, &Request::new(()), |_| called = true);
            assert!(span.is_disabled());
            assert!(called);
        });
    }

    #[test]
    fn request_span_records_shared_http_fields() {
        let request = Request::builder()
            .method(Method::POST)
            .uri("https://example.com/items?kind=test")
            .version(Version::HTTP_2)
            .header("host", "example.com")
            .header("user-agent", "span-test")
            .header("x-request-id", "request-123")
            .body(())
            .expect("request should be valid");
        let request_span = export_request_span(request);

        assert!(request_span.span_context.is_valid());
        assert_eq!(request_span.parent_span_id, opentelemetry::SpanId::INVALID);
        assert_eq!(
            span_attr(&request_span, "trace_id"),
            Some(request_span.span_context.trace_id().to_string())
        );

        let expected = [
            ("http.request.method", "POST"),
            ("server.address", "example.com"),
            ("network.protocol.name", "http"),
            ("network.protocol.version", "2"),
            ("url.path", "/items"),
            ("url.query", "kind=test"),
            ("url.scheme", "https"),
            ("user_agent.original", "span-test"),
            ("request_id", "request-123"),
        ];
        for (key, value) in expected {
            assert_eq!(
                span_attr(&request_span, key),
                Some(value.to_string()),
                "{key}"
            );
        }

        for deprecated in [
            "http.method",
            "http.status_code",
            "http.target",
            "http.host",
            "http.user_agent",
        ] {
            assert_eq!(span_attr(&request_span, deprecated), None, "{deprecated}");
        }
    }

    #[rstest]
    #[case::host_port(
        "/items",
        Some("example.com:8443"),
        Version::HTTP_11,
        "example.com",
        Some(8443)
    )]
    #[case::ipv6_port(
        "/items",
        Some("[2001:db8::1]:8443"),
        Version::HTTP_11,
        "2001:db8::1",
        Some(8443)
    )]
    #[case::host("/items", Some("example.com"), Version::HTTP_11, "example.com", None)]
    #[case::ipv6("/items", Some("[2001:db8::1]"), Version::HTTP_11, "2001:db8::1", None)]
    #[case::authority(
        "https://authority.example:9443/items",
        None,
        Version::HTTP_2,
        "authority.example",
        Some(9443)
    )]
    #[case::authority_over_host(
        "https://authority.example/items",
        Some("other.example:8080"),
        Version::HTTP_3,
        "authority.example",
        None
    )]
    #[case::ipv6_authority(
        "https://[2001:db8::2]:9443/items",
        Some("invalid host"),
        Version::HTTP_2,
        "2001:db8::2",
        Some(9443)
    )]
    fn request_span_separates_server_address_and_port(
        #[case] uri: &str,
        #[case] host: Option<&str>,
        #[case] version: Version,
        #[case] address: &str,
        #[case] port: Option<i64>,
    ) {
        let mut request = Request::builder()
            .uri(uri)
            .version(version)
            .header("forwarded", "host=proxy.example:443")
            .header("x-forwarded-host", "proxy.example:443");
        if let Some(host) = host {
            request = request.header("host", host);
        }
        let span = export_request_span(request.body(()).unwrap());
        assert_eq!(span_attr(&span, "server.address").as_deref(), Some(address));
        let actual_port = span
            .attributes
            .iter()
            .find(|kv| kv.key.as_str() == "server.port")
            .map(|kv| &kv.value);
        assert_eq!(actual_port, port.map(opentelemetry::Value::I64).as_ref());
    }

    #[rstest]
    #[case::invalid(vec![HeaderValue::from_static("invalid host")])]
    #[case::empty(vec![HeaderValue::from_static("")])]
    #[case::non_ascii(vec![HeaderValue::from_bytes(&[0xff]).unwrap()])]
    #[case::duplicate(vec![
        HeaderValue::from_static("one.example:8080"),
        HeaderValue::from_static("two.example:9090"),
    ])]
    fn request_span_omits_invalid_or_duplicate_host(#[case] headers: Vec<HeaderValue>) {
        let mut request = Request::builder().uri("/items").body(()).unwrap();
        for value in headers {
            request.headers_mut().append(http::header::HOST, value);
        }
        let span = export_request_span(request);
        assert_eq!(span_attr(&span, "server.address"), None);
        assert_eq!(span_attr(&span, "server.port"), None);
        assert_eq!(span_attr(&span, "url.path").as_deref(), Some("/items"));
    }

    #[rstest]
    #[case::first_proxy(Some("HTTPS, http"), "proto=http", Some("https"))]
    #[case::quoted(None, r#"proto="h\ttps""#, Some("https"))]
    #[case::empty(Some(""), "proto=https", None)]
    #[case::invalid_list(Some("https, http_2"), "proto=https", None)]
    #[case::duplicate(None, "proto=https;proto=http", None)]
    #[case::unterminated(None, "proto=\"unterminated", None)]
    fn request_span_uses_validated_proxy_scheme(
        #[case] xfp: Option<&str>,
        #[case] forwarded: &str,
        #[case] expected: Option<&str>,
    ) {
        let mut request = Request::builder()
            .uri("/items")
            .header("forwarded", forwarded);
        if let Some(proto) = xfp {
            request = request.header("x-forwarded-proto", proto);
        }
        let span = export_request_span(request.body(()).unwrap());
        assert_eq!(span_attr(&span, "url.scheme").as_deref(), expected);
    }

    #[test]
    fn request_span_omits_invalid_optional_headers() {
        let request = Request::builder()
            .uri("/items")
            .header("x-request-id", "first")
            .header("x-request-id", "second")
            .header("user-agent", HeaderValue::from_bytes(&[0xff]).unwrap())
            .header(
                "x-forwarded-proto",
                HeaderValue::from_bytes(&[0xff]).unwrap(),
            )
            .header("forwarded", "proto=https")
            .body(())
            .unwrap();
        let span = export_request_span(request);
        for field in ["request_id", "user_agent.original", "url.scheme"] {
            assert_eq!(span_attr(&span, field), None, "{field}");
        }
    }

    #[test]
    fn request_span_omits_missing_optional_fields() {
        let request = Request::builder()
            .uri("/items")
            .body(())
            .expect("request should be valid");
        let request_span = export_request_span(request);

        for missing in [
            "client.address",
            "http.route",
            "server.address",
            "server.port",
            "url.query",
            "url.scheme",
            "user_agent.original",
            "request_id",
        ] {
            assert_eq!(span_attr(&request_span, missing), None, "{missing}");
        }
        assert_eq!(
            span_attr(&request_span, "network.protocol.version"),
            Some("1.1".to_string())
        );
    }

    #[test]
    fn request_span_inherits_remote_parent() {
        global::set_text_map_propagator(TraceContextPropagator::new());
        let trace_id = "4bf92f3577b34da6a3ce929d0e0e4736";
        let parent_span_id = "00f067aa0ba902b7";
        let request = Request::builder()
            .uri("/items")
            .header("traceparent", format!("00-{trace_id}-{parent_span_id}-01"))
            .body(())
            .expect("request should be valid");
        let request_span = export_request_span(request);

        assert_eq!(request_span.span_context.trace_id().to_string(), trace_id);
        assert_eq!(request_span.parent_span_id.to_string(), parent_span_id);
        assert_eq!(
            span_attr(&request_span, "trace_id"),
            Some(trace_id.to_string())
        );
    }

    #[test]
    fn adapter_customization_runs_before_parent_materializes_span() {
        global::set_text_map_propagator(TraceContextPropagator::new());
        let trace_id = "4bf92f3577b34da6a3ce929d0e0e4736";
        let request = Request::builder()
            .uri("/items")
            .header("traceparent", format!("00-{trace_id}-00f067aa0ba902b7-01"))
            .body(())
            .expect("request should be valid");

        let exporter = InMemorySpanExporter::default();
        let provider = SdkTracerProvider::builder()
            .with_sampler(Sampler::AlwaysOn)
            .with_simple_exporter(exporter.clone())
            .with_resource(Resource::builder().build())
            .build();
        let tracer = provider.tracer("http-span-customization-test");
        let subscriber =
            Registry::default().with(tracing_opentelemetry::OpenTelemetryLayer::new(tracer));

        tracing::subscriber::with_default(subscriber, || {
            make_request_span(Level::INFO, &request, |span| {
                span.record("http.route", "/items");
                span.record("client.address", field::display("192.0.2.1"));
                span.record("otel.name", "GET /items");
                span.record("otel.kind", field::debug(SpanKind::Server));
            });
        });

        provider.force_flush().expect("spans should flush");
        let request_span = exporter
            .get_finished_spans()
            .expect("finished spans should be available")
            .into_iter()
            .find(|span| span.name == "GET /items")
            .expect("customized request span should be exported");

        assert_eq!(request_span.span_kind, SpanKind::Server);
        assert_eq!(
            span_attr(&request_span, "http.route"),
            Some("/items".to_string())
        );
        assert_eq!(
            span_attr(&request_span, "client.address"),
            Some("192.0.2.1".to_string())
        );
        assert_eq!(request_span.span_context.trace_id().to_string(), trace_id);

        provider.shutdown().expect("provider should shut down");
    }
}
