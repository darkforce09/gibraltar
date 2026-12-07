//! Async HTTP client for Cesium ion asset resolution and Google 3D Tiles downloads.

#[cfg(test)]
mod tests;

use std::time::Duration;

use gibraltar_core::config::SecretString;
use reqwest::{Client, StatusCode};
use serde_json::Value;
use tracing::{debug, warn};
use url::Url;

use crate::error::{CesiumError, CesiumResult};

const CESIUM_ION_API_BASE: &str = "https://api.cesium.com/v1/assets";
const MAX_RETRIES: usize = 5;

/// Resolved Cesium ion asset endpoint (supports both external Google 3D Tiles and native ion assets).
#[derive(Debug, Clone)]
pub struct CesiumEndpoint {
    pub root_tileset_url: Url,
    pub endpoint_host: Option<String>,
    pub access_token: Option<SecretString>,
    pub google_api_key: Option<String>,
}

/// Async HTTP client for Cesium ion and Google Photorealistic 3D Tiles.
#[derive(Debug, Clone)]
pub struct CesiumClient {
    http: Client,
    ion_token: SecretString,
}

impl CesiumClient {
    pub fn new(ion_token: SecretString) -> CesiumResult<Self> {
        let http = Client::builder()
            .user_agent("gibraltar-arma3-pipeline/0.1")
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(60))
            .pool_max_idle_per_host(16)
            .build()
            .map_err(|source| CesiumError::ClientBuild { source })?;
        Ok(Self { http, ion_token })
    }

    pub async fn resolve_asset_endpoint(&self, asset_id: u64) -> CesiumResult<CesiumEndpoint> {
        let endpoint_url = format!("{CESIUM_ION_API_BASE}/{asset_id}/endpoint");
        let resp = self
            .http
            .get(&endpoint_url)
            .bearer_auth(self.ion_token.expose())
            .send()
            .await
            .map_err(|source| CesiumError::HttpRequest {
                url: redact_url(&endpoint_url),
                source,
            })?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|source| CesiumError::HttpRequest {
                url: redact_url(&endpoint_url),
                source,
            })?;

        if !status.is_success() {
            return Err(CesiumError::HttpStatus {
                url: redact_url(&endpoint_url),
                status: status.as_u16(),
                body_preview: body.chars().take(300).collect(),
            });
        }

        let val: Value =
            serde_json::from_str(&body).map_err(|source| CesiumError::TilesetJson {
                url: redact_url(&endpoint_url),
                source,
            })?;

        let raw_url = val
            .get("url")
            .and_then(Value::as_str)
            .or_else(|| {
                val.get("options")
                    .and_then(|o| o.get("url"))
                    .and_then(Value::as_str)
            })
            .ok_or_else(|| CesiumError::UnexpectedEndpoint {
                reason: "response missing `url` (or `options.url`) field".to_owned(),
            })?;

        let root_tileset_url = Url::parse(raw_url).map_err(|source| CesiumError::InvalidUrl {
            input: redact_url(raw_url),
            source,
        })?;

        let access_token = val
            .get("accessToken")
            .and_then(Value::as_str)
            .map(|s| SecretString::new(s.to_owned()));

        let google_api_key = query_param(&root_tileset_url, "key");
        let endpoint_host = root_tileset_url.host_str().map(str::to_owned);

        debug!(
            asset_id,
            host = ?endpoint_host,
            has_google_key = google_api_key.is_some(),
            has_ion_access_token = access_token.is_some(),
            "resolved Cesium ion asset endpoint"
        );

        Ok(CesiumEndpoint {
            root_tileset_url,
            endpoint_host,
            access_token,
            google_api_key,
        })
    }

    pub async fn fetch_bytes(&self, endpoint: &CesiumEndpoint, url: &Url) -> CesiumResult<Vec<u8>> {
        let mut backoff = Duration::from_millis(250);
        let url_str = url.as_str();
        let redacted = redact_url(url_str);

        for attempt in 0..=MAX_RETRIES {
            let mut req = self.http.get(url.clone());
            if let (Some(token), Some(host)) = (&endpoint.access_token, &endpoint.endpoint_host)
                && url.host_str() == Some(host.as_str())
            {
                req = req.bearer_auth(token.expose());
            }

            let result = req.send().await;
            match result {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        let bytes =
                            resp.bytes()
                                .await
                                .map_err(|source| CesiumError::HttpRequest {
                                    url: redacted.clone(),
                                    source,
                                })?;
                        return Ok(bytes.to_vec());
                    }

                    let retryable = status == StatusCode::TOO_MANY_REQUESTS
                        || status.is_server_error()
                        || status == StatusCode::REQUEST_TIMEOUT;
                    if retryable && attempt < MAX_RETRIES {
                        warn!(
                            status = status.as_u16(),
                            attempt = attempt + 1,
                            url = %redacted,
                            "retryable HTTP response; backing off"
                        );
                        tokio::time::sleep(backoff).await;
                        backoff = (backoff * 2).min(Duration::from_secs(8));
                        continue;
                    }

                    let body = resp.text().await.unwrap_or_default();
                    return Err(CesiumError::HttpStatus {
                        url: redacted,
                        status: status.as_u16(),
                        body_preview: body.chars().take(300).collect(),
                    });
                }
                Err(source) => {
                    if attempt < MAX_RETRIES {
                        warn!(
                            attempt = attempt + 1,
                            url = %redacted,
                            error = %source,
                            "transient HTTP error; backing off"
                        );
                        tokio::time::sleep(backoff).await;
                        backoff = (backoff * 2).min(Duration::from_secs(8));
                        continue;
                    }
                    return Err(CesiumError::HttpRequest {
                        url: redacted,
                        source,
                    });
                }
            }
        }

        Err(CesiumError::UnexpectedEndpoint {
            reason: format!("exhausted retries fetching {redacted}"),
        })
    }
}

/// Resolves a relative or absolute 3D Tile content URI against its parent tileset URL while
/// preserving Google Map Tiles API `key` and `session` query parameters.
pub fn resolve_tile_url(
    parent_url: &Url,
    child_uri: &str,
    inherited_key: Option<&str>,
    inherited_session: Option<&str>,
) -> CesiumResult<(Url, Option<String>)> {
    let mut resolved = parent_url
        .join(child_uri)
        .map_err(|source| CesiumError::InvalidUrl {
            input: child_uri.to_owned(),
            source,
        })?;

    let child_has_key = query_param(&resolved, "key").is_some();
    let child_session = query_param(&resolved, "session");
    let effective_session = child_session
        .clone()
        .or_else(|| inherited_session.map(str::to_owned));

    if (!child_has_key && inherited_key.is_some())
        || (child_session.is_none() && inherited_session.is_some())
    {
        let mut pairs = resolved.query_pairs_mut();
        if !child_has_key && let Some(k) = inherited_key {
            pairs.append_pair("key", k);
        }
        if child_session.is_none()
            && let Some(s) = inherited_session
        {
            pairs.append_pair("session", s);
        }
    }

    Ok((resolved, effective_session))
}

pub fn query_param(url: &Url, name: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.into_owned())
}

/// Redacts sensitive query values (`key`, `session`, `access_token`) before logging URLs.
pub fn redact_url(raw: &str) -> String {
    let Ok(mut parsed) = Url::parse(raw) else {
        return "<invalid-url>".to_owned();
    };
    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(k, v)| {
            let redacted_v = if matches!(k.as_ref(), "key" | "session" | "access_token" | "token") {
                "REDACTED".to_owned()
            } else {
                v.into_owned()
            };
            (k.into_owned(), redacted_v)
        })
        .collect();
    parsed.set_query(None);
    if !pairs.is_empty() {
        let mut qp = parsed.query_pairs_mut();
        for (k, v) in pairs {
            qp.append_pair(&k, &v);
        }
    }
    parsed.to_string()
}
