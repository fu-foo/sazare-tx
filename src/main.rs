mod cache;
mod config;
mod handlers;
mod normalize;
mod proxy;

use axum::{Router, routing::any, routing::get};
use clap::Parser;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[derive(Parser, Debug)]
#[command(version, about = "Caching reverse proxy for FHIR terminology servers")]
struct Args {
    /// Path to config YAML
    #[arg(short, long, default_value = "config.yaml")]
    config: PathBuf,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer())
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new("sazare_tx=info,tower_http=info")
            }),
        )
        .init();

    let args = Args::parse();
    let cfg = config::Config::load(&args.config)?;
    tracing::info!(?cfg, "starting sazare-tx");

    let cache = cache::Cache::open(std::path::Path::new(&cfg.cache.db))?;
    let upstream = proxy::Upstream::new(cfg.origin.clone(), cfg.upstream.timeout)?;

    let state = Arc::new(handlers::AppState {
        cache,
        upstream,
        ttl_default: cfg.cache.ttl_default,
        ttl_failure: cfg.cache.ttl_failure,
        stale_when_origin_down: cfg.cache.stale_when_origin_down,
    });

    let app = Router::new()
        .route("/_stats", get(handlers::stats))
        .fallback(any(handlers::proxy))
        .with_state(state);

    let addr: SocketAddr = cfg.listen.parse()?;
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("listening on http://{}", addr);
    axum::serve(listener, app).await?;
    Ok(())
}
