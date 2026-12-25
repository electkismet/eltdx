use std::time::Duration;

use clap::Parser;
use eltdx::{OperationOptions, TdxClient};

mod connection_args;
#[path = "http/gateway.rs"]
mod gateway;

#[derive(Parser)]
#[command(version, about = "Run the eltdx HTTP/WebSocket gateway")]
struct Args {
    #[arg(long, default_value = "127.0.0.1")]
    host: String,
    #[arg(long, default_value_t = 8000)]
    port: u16,
    #[arg(long, conflicts_with = "tdx_hosts")]
    tdx_host: Option<String>,
    #[arg(long, conflicts_with = "tdx_host")]
    tdx_hosts: Option<String>,
    #[arg(long, default_value_t = 8.0)]
    timeout: f64,
    #[command(flatten)]
    connections: connection_args::ConnectionArgs,
    #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u16).range(1..), help = "Maximum admitted blocking RPCs and subscription workers, excess requests receive 503")]
    max_concurrent_requests: u16,
    #[arg(long, default_value = "info", value_parser = ["critical", "error", "warning", "info", "debug", "trace"])]
    log_level: String,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let args = Args::parse();
    let listener = tokio::net::TcpListener::bind((args.host.as_str(), args.port)).await?;
    let show_startup = matches!(args.log_level.as_str(), "info" | "debug" | "trace");
    let maximum = args.max_concurrent_requests;
    let client = tokio::task::spawn_blocking(move || {
        let timeout = Duration::try_from_secs_f64(args.timeout)?;
        let mut builder = args
            .connections
            .apply(TdxClient::builder().request_timeout(timeout), None);
        let candidates = args.tdx_host.as_deref().or(args.tdx_hosts.as_deref());
        if let Some(candidates) = candidates {
            builder = builder.endpoints(connection_args::endpoints(candidates)?);
        }
        let client = builder.build()?;
        client.connect(&OperationOptions::default())?;
        client.quotes().enable_push_frames()?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(client)
    })
    .await??;

    if show_startup {
        eprintln!("eltdx gateway listening on {}", listener.local_addr()?);
        eprintln!(
            "eltdx upstream pool capacity {}, selected servers {}, per-host limit {}",
            client.config().pool_size(),
            client.config().server_count(),
            client.config().max_connections_per_host(),
        );
    }
    let (router, shutdown) = gateway::router(client.clone(), maximum);
    let signal = shutdown.clone();
    let server = axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            #[cfg(unix)]
            if let Ok(mut terminate) =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            {
                tokio::select! {
                    _ = terminate.recv() => {},
                    _ = tokio::signal::ctrl_c() => {},
                }
                signal.signal();
                return;
            }
            let _ = tokio::signal::ctrl_c().await;
            signal.signal();
        })
        .await;
    let drained = shutdown.close().await;
    let closed = tokio::task::spawn_blocking(move || client.close()).await?;
    drained?;
    server?;
    closed?;
    Ok(())
}
