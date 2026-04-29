use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize, Clone, Debug)]
pub struct Config {
    pub listen: String,
    pub origin: Vec<String>,
    pub cache: CacheConfig,
    pub upstream: UpstreamConfig,
}

#[derive(Deserialize, Clone, Debug)]
pub struct CacheConfig {
    pub db: String,
    pub ttl_default: u64,
    pub ttl_failure: u64,
    pub stale_when_origin_down: bool,
}

#[derive(Deserialize, Clone, Debug)]
pub struct UpstreamConfig {
    pub timeout: u64,
}

impl Config {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        Ok(serde_yaml::from_str(&text)?)
    }
}
