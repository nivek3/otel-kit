use std::{fmt, sync::Arc};

use http::{Uri, uri::Authority};
use opentelemetry::{
    global,
    metrics::{Histogram, Meter},
};
use tower::Layer;

use crate::{SpanKind, TraceService, metrics};

/// The channel target has no usable host or Unix socket path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidTarget;

impl fmt::Display for InvalidTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected a gRPC host, HTTP(S) endpoint or Unix socket path")
    }
}

impl std::error::Error for InvalidTarget {}

#[derive(Clone, Debug)]
pub(crate) struct ClientTarget {
    pub(crate) address: Arc<str>,
    pub(crate) port: Option<u16>,
}

impl ClientTarget {
    fn parse(target: &str) -> Result<Self, InvalidTarget> {
        // Tonic replaces a Unix endpoint's URI with http://tonic. Read the
        // original target before handing it to the transport.
        if let Some(path) = target.strip_prefix("unix:") {
            let path = path.strip_prefix("//").unwrap_or(path);
            if path.is_empty() || path.contains(['?', '#']) {
                return Err(InvalidTarget);
            }
            return Ok(Self {
                address: path.into(),
                port: None,
            });
        }
        if let Some(name) = target.strip_prefix("dns:///") {
            return Self::from_authority(&name.parse().map_err(|_| InvalidTarget)?);
        }
        let uri = target.parse::<Uri>().map_err(|_| InvalidTarget)?;
        Self::from_uri(&uri)
    }

    fn from_uri(uri: &Uri) -> Result<Self, InvalidTarget> {
        if !matches!(uri.scheme_str(), None | Some("http" | "https")) {
            return Err(InvalidTarget);
        }
        Self::from_authority(uri.authority().ok_or(InvalidTarget)?)
    }

    fn from_authority(authority: &Authority) -> Result<Self, InvalidTarget> {
        let (address, port) = server_address(authority).ok_or(InvalidTarget)?;
        Ok(Self {
            address: address.into(),
            port,
        })
    }
}

/// Extract the same host and explicit port for both sides of the RPC.
pub(crate) fn server_address(authority: &Authority) -> Option<(&str, Option<u16>)> {
    // Keep userinfo out of telemetry and reject malformed explicit ports.
    let host_port = authority.as_str().rsplit('@').next()?;
    if host_port.is_empty() {
        return None;
    }
    let host = authority.host();
    let port = authority.port_u16();
    if host_port != host && port.is_none() {
        return None;
    }
    let address = host.trim_start_matches('[').trim_end_matches(']');
    (!address.is_empty()).then_some((address, port))
}

/// Tower layer for outgoing RPCs. Construct with [`Self::new`] or [`Self::from_uri`].
#[must_use = "apply the layer to a service to trace RPCs"]
#[derive(Clone, Debug)]
pub struct ClientLayer {
    target: ClientTarget,
    methods: &'static [&'static str],
    duration_histogram: Option<Histogram<f64>>,
}

impl ClientLayer {
    /// Trace calls to a host with an optional port, an HTTP(S) URI, a
    /// `dns:///host:port` target or the original `unix:///path` string.
    ///
    /// Returns [`InvalidTarget`] for relative HTTP paths and unsupported targets.
    pub fn new(target: &str) -> Result<Self, InvalidTarget> {
        ClientTarget::parse(target).map(Self::for_target)
    }

    fn for_target(target: ClientTarget) -> Self {
        Self {
            target,
            methods: &[],
            duration_histogram: None,
        }
    }

    /// Use an HTTP(S) endpoint's URI. For Unix sockets, Tonic returns the
    /// placeholder `http://tonic`. Pass the original target to [`Self::new`]
    /// to preserve the socket path.
    pub fn from_uri(uri: &Uri) -> Result<Self, InvalidTarget> {
        ClientTarget::from_uri(uri).map(Self::for_target)
    }

    /// Recognize methods on hand-written clients with no [`tonic::GrpcMethod`].
    /// Replaces the previous list. Paths may include a leading slash.
    pub fn with_methods(mut self, methods: &'static [&'static str]) -> Self {
        self.methods = methods;
        self
    }

    /// Call after installing the global meter provider to record client durations.
    pub fn with_metrics(self) -> Self {
        self.with_meter(&global::meter(env!("CARGO_CRATE_NAME")))
    }

    /// Record client call durations with the supplied meter.
    pub fn with_meter(mut self, meter: &Meter) -> Self {
        self.duration_histogram = Some(metrics::duration_histogram(meter, SpanKind::Client));
        self
    }
}

impl<S> Layer<S> for ClientLayer {
    type Service = TraceService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        TraceService {
            inner,
            target: Some(self.target.clone()),
            methods: self.methods,
            duration_histogram: self.duration_histogram.clone(),
        }
    }
}

/// Tower layer for incoming RPCs.
///
/// By default, all methods are grouped under `_OTHER`. Use [`Self::with_methods`]
/// to name known RPCs without exporting arbitrary request paths.
#[must_use = "apply the layer to a service to trace RPCs"]
#[derive(Clone, Debug, Default)]
pub struct ServerLayer {
    methods: &'static [&'static str],
    duration_histogram: Option<Histogram<f64>>,
}

impl ServerLayer {
    /// Trace incoming RPCs without recording individual method names.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replace the list of known RPC paths, with or without a leading slash.
    /// Unlisted methods remain grouped under `_OTHER`.
    pub fn with_methods(mut self, methods: &'static [&'static str]) -> Self {
        self.methods = methods;
        self
    }

    /// Call after installing the global meter provider to record server durations.
    pub fn with_metrics(self) -> Self {
        self.with_meter(&global::meter(env!("CARGO_CRATE_NAME")))
    }

    /// Record server call durations with the supplied meter.
    pub fn with_meter(mut self, meter: &Meter) -> Self {
        self.duration_histogram = Some(metrics::duration_histogram(meter, SpanKind::Server));
        self
    }
}

impl<S> Layer<S> for ServerLayer {
    type Service = TraceService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        TraceService {
            inner,
            target: None,
            methods: self.methods,
            duration_histogram: self.duration_histogram.clone(),
        }
    }
}
