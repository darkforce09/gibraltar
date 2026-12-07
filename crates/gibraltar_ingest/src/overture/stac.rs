//! Overture Maps STAC catalog index fetcher and local JSON cache.

use std::path::Path;
use std::sync::Arc;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::error::{IngestError, IngestResult};

const OVERTURE_STAC_BASE: &str = "https://stac.overturemaps.org";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CachedStacEntry {
    pub(crate) bbox: [f64; 4],
    pub(crate) aws_href: String,
    pub(crate) azure_href: Option<String>,
}

#[derive(Deserialize)]
struct StacCollection {
    links: Vec<StacLink>,
}

#[derive(Deserialize)]
struct StacLink {
    rel: String,
    href: String,
}

#[derive(Deserialize)]
struct StacItem {
    bbox: Option<[f64; 4]>,
    assets: std::collections::HashMap<String, StacAsset>,
}

#[derive(Deserialize)]
struct StacAsset {
    href: String,
}

pub(crate) async fn load_or_fetch_stac_index(
    client: &Client,
    release_dir: &Path,
    release: &str,
    theme: &str,
    ftype: &str,
) -> IngestResult<Vec<CachedStacEntry>> {
    let index_path = release_dir.join(format!("stac_{theme}_{ftype}.json"));
    if index_path.is_file() {
        let bytes = std::fs::read(&index_path).map_err(|source| IngestError::Io {
            path: index_path.clone(),
            source,
        })?;
        return serde_json::from_slice(&bytes).map_err(|source| IngestError::Json {
            context: index_path.display().to_string(),
            source,
        });
    }

    let col_url = format!("{OVERTURE_STAC_BASE}/{release}/{theme}/{ftype}/collection.json");
    let resp = client
        .get(&col_url)
        .send()
        .await
        .map_err(|source| IngestError::Http {
            url: col_url.clone(),
            source,
        })?;
    if !resp.status().is_success() {
        return Err(IngestError::HttpStatus {
            url: col_url,
            status: resp.status().as_u16(),
        });
    }
    let col: StacCollection = resp.json().await.map_err(|source| IngestError::Http {
        url: col_url.clone(),
        source,
    })?;

    let item_urls: Vec<String> = col
        .links
        .into_iter()
        .filter(|l| l.rel == "item")
        .map(|l| l.href)
        .collect();

    let sem = Arc::new(Semaphore::new(24));
    let mut join_set = JoinSet::new();
    for item_url in item_urls {
        let sem_c = Arc::clone(&sem);
        let client_c = client.clone();
        join_set.spawn(async move {
            let _permit = sem_c.acquire().await;
            let resp =
                client_c
                    .get(&item_url)
                    .send()
                    .await
                    .map_err(|source| IngestError::Http {
                        url: item_url.clone(),
                        source,
                    })?;
            if !resp.status().is_success() {
                return Err(IngestError::HttpStatus {
                    url: item_url,
                    status: resp.status().as_u16(),
                });
            }
            let item: StacItem = resp.json().await.map_err(|source| IngestError::Http {
                url: item_url.clone(),
                source,
            })?;
            let Some(bbox) = item.bbox else {
                return Ok::<Option<CachedStacEntry>, IngestError>(None);
            };
            let Some(aws) = item.assets.get("aws") else {
                return Ok(None);
            };
            let azure_href = item.assets.get("azure").map(|a| a.href.clone());
            Ok(Some(CachedStacEntry {
                bbox,
                aws_href: aws.href.clone(),
                azure_href,
            }))
        });
    }

    let mut entries = Vec::new();
    while let Some(joined) = join_set.join_next().await {
        match joined {
            Ok(Ok(Some(entry))) => entries.push(entry),
            Ok(Ok(None)) => {}
            Ok(Err(err)) => return Err(err),
            Err(join_err) => {
                return Err(IngestError::Schema {
                    reason: format!("STAC index worker panicked: {join_err}"),
                });
            }
        }
    }

    entries.sort_by(|a, b| a.aws_href.cmp(&b.aws_href));
    let bytes = serde_json::to_vec(&entries).map_err(|source| IngestError::Json {
        context: index_path.display().to_string(),
        source,
    })?;
    std::fs::write(&index_path, bytes).map_err(|source| IngestError::Io {
        path: index_path,
        source,
    })?;

    Ok(entries)
}
