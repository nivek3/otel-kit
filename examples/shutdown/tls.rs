//! See the examples README for local certificate setup and a curl command.
//! Inspired by the axum Contributors' TLS graceful shutdown example (MIT).
//! See the examples README for the source and license.

use std::{env, net::SocketAddr, time::Duration};

use anyhow::{Context, Result};
use axum::{Router, http::Uri, response::Redirect, routing::get};
use axum_server::{Control, Handle, tls_rustls::RustlsConfig};
use tokio::time::sleep;

async fn slow() -> &'static str {
    println!("HTTPS request started, press Ctrl+C now");
    sleep(Duration::from_secs(3)).await;
    "done\n"
}

#[tokio::main]
async fn main() -> Result<()> {
    let shutdown = axum_shutdown::signal()?;
    let cert = env::var("TLS_CERT").context("set TLS_CERT to the certificate PEM path")?;
    let key = env::var("TLS_KEY").context("set TLS_KEY to the private key PEM path")?;
    let tls = RustlsConfig::from_pem_file(cert, key).await?;
    let http = SocketAddr::from(([127, 0, 0, 1], 7878));
    let https = SocketAddr::from(([127, 0, 0, 1], 3000));

    let redirects = Router::new().fallback(move |uri: Uri| async move {
        // Use the configured HTTPS address, never the incoming Host header.
        let path = uri
            .path_and_query()
            .filter(|p| p.path().starts_with('/'))
            .map_or("/", |p| p.as_str());
        Redirect::permanent(&format!("https://{https}{path}"))
    });
    let app = Router::new().route("/slow", get(slow));

    let control = Control::new();
    let redirect_server = axum_server::bind(http)
        .handle(Handle::with_control(control.clone()))
        .serve(redirects.into_make_service());
    let tls_server = axum_server::bind_rustls(https, tls)
        .handle(Handle::with_control(control.clone()))
        .serve(app.into_make_service());

    println!("Try http://{http}/slow or https://{https}/slow");
    tokio::try_join!(redirect_server, tls_server, async {
        shutdown.await;
        println!("Draining HTTP and HTTPS connections");
        control.graceful_shutdown(Some(Duration::from_secs(10)));
        Ok(())
    })?;
    Ok(())
}
