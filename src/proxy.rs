use anyhow::Result;
use reqwest::Client;
use std::time::Duration;

#[derive(Clone)]
pub struct Upstream {
    client: Client,
    origins: Vec<String>,
}

pub struct UpstreamResponse {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

#[derive(Debug, thiserror::Error)]
pub enum UpstreamError {
    #[error("all origins failed")]
    AllOriginsFailed,
}

impl Upstream {
    pub fn new(origins: Vec<String>, timeout_secs: u64) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(timeout_secs))
            .build()?;
        Ok(Self { client, origins })
    }

    /// Forward the request to each origin in order until one succeeds.
    /// `path_with_query` should start with `/`.
    pub async fn forward(
        &self,
        method: &str,
        path_with_query: &str,
        content_type: Option<&str>,
        body: Vec<u8>,
    ) -> Result<UpstreamResponse, UpstreamError> {
        for origin in &self.origins {
            let url = format!("{}{}", origin.trim_end_matches('/'), path_with_query);
            let mut req = match method.to_uppercase().as_str() {
                "GET" => self.client.get(&url),
                "POST" => self.client.post(&url).body(body.clone()),
                "PUT" => self.client.put(&url).body(body.clone()),
                _ => continue,
            };
            if let Some(ct) = content_type {
                req = req.header("Content-Type", ct);
            }
            req = req.header("Accept", "application/fhir+json");

            match req.send().await {
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    let ct = resp
                        .headers()
                        .get("content-type")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("application/fhir+json")
                        .to_string();
                    let bytes = resp.bytes().await.unwrap_or_default().to_vec();
                    return Ok(UpstreamResponse {
                        status,
                        content_type: ct,
                        body: bytes,
                    });
                }
                Err(e) => {
                    tracing::warn!(origin = origin.as_str(), error = %e, "origin failed, trying next");
                }
            }
        }
        Err(UpstreamError::AllOriginsFailed)
    }
}
