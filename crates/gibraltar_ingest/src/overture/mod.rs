//! Overture Maps STAC collection discovery and local disk-cached release ingestion.

pub mod http_reader;
mod outer_buildings;
mod parquet_reader;
mod stac;
pub mod wkb_decode;

pub use outer_buildings::{OuterBuildingRecord, fetch_outer_strait_buildings};

use std::path::Path;
use std::time::Duration;

use gibraltar_core::coords::{CoordinateFrame, LocalBounds};
use gibraltar_core::ecs::EntityScope;
use reqwest::Client;
use tracing::info;

use crate::error::{IngestError, IngestResult};
use crate::model::{OvertureFeatureRecord, Wgs84Bbox};
use parquet_reader::read_parquet_bbox;
use stac::load_or_fetch_stac_index;

pub const DEFAULT_OVERTURE_RELEASE: &str = "2026-11-18.0";

/// Complete Phase 2 Overture Maps bundle ingested for the active scope.
#[derive(Debug, Clone, Default)]
pub struct OvertureBundle {
    pub release: String,
    pub buildings: Vec<OvertureFeatureRecord>,
    pub building_parts: Vec<OvertureFeatureRecord>,
    pub transportation_segments: Vec<OvertureFeatureRecord>,
    pub land_cover: Vec<OvertureFeatureRecord>,
    pub land_use: Vec<OvertureFeatureRecord>,
    pub infrastructure: Vec<OvertureFeatureRecord>,
}

/// Ingests all Phase 2 Overture Maps themes (`buildings`, `building_part`, `transportation/segment`,
/// `base/land_cover`, `base/land_use`, `base/infrastructure`) over anonymous HTTPS GeoParquet Range
/// reads, caching STAC indexes and extracted local-UTM records under `cache_dir`.
pub async fn ingest_overture_release(
    cache_dir: &Path,
    release: &str,
    scope: EntityScope,
    frame: &CoordinateFrame,
    target_bounds: LocalBounds,
    force_refresh: bool,
) -> IngestResult<OvertureBundle> {
    let release_dir = cache_dir.join(release);
    let scope_dir = release_dir.join(scope.label());
    std::fs::create_dir_all(&scope_dir).map_err(|source| IngestError::Io {
        path: scope_dir.clone(),
        source,
    })?;

    let wgs_bbox = Wgs84Bbox::from_local_bounds(frame, target_bounds);
    let client = Client::builder()
        .user_agent("gibraltar-arma3-pipeline/0.1")
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .pool_max_idle_per_host(24)
        .build()
        .map_err(|source| IngestError::ClientBuild { source })?;

    let specs = [
        ("buildings", "building"),
        ("buildings", "building_part"),
        ("transportation", "segment"),
        ("base", "land_cover"),
        ("base", "land_use"),
        ("base", "infrastructure"),
    ];

    let mut bundle = OvertureBundle {
        release: release.to_owned(),
        ..Default::default()
    };

    for (theme, ftype) in specs {
        let out_cache = scope_dir.join(format!("{theme}_{ftype}.json"));
        let records = if !force_refresh && out_cache.is_file() {
            let bytes = std::fs::read(&out_cache).map_err(|source| IngestError::Io {
                path: out_cache.clone(),
                source,
            })?;
            let cached: Vec<OvertureFeatureRecord> =
                serde_json::from_slice(&bytes).map_err(|source| IngestError::Json {
                    context: out_cache.display().to_string(),
                    source,
                })?;
            info!(
                theme,
                ftype,
                count = cached.len(),
                "loaded cached Overture Maps features"
            );
            cached
        } else {
            let fetched = fetch_overture_type(
                &client,
                &release_dir,
                release,
                theme,
                ftype,
                frame,
                wgs_bbox,
            )
            .await?;
            let json_bytes = serde_json::to_vec(&fetched).map_err(|source| IngestError::Json {
                context: out_cache.display().to_string(),
                source,
            })?;
            std::fs::write(&out_cache, json_bytes).map_err(|source| IngestError::Io {
                path: out_cache.clone(),
                source,
            })?;
            info!(
                theme,
                ftype,
                count = fetched.len(),
                "ingested & cached Overture Maps features"
            );
            fetched
        };

        match (theme, ftype) {
            ("buildings", "building") => bundle.buildings = records,
            ("buildings", "building_part") => bundle.building_parts = records,
            ("transportation", "segment") => bundle.transportation_segments = records,
            ("base", "land_cover") => bundle.land_cover = records,
            ("base", "land_use") => bundle.land_use = records,
            ("base", "infrastructure") => bundle.infrastructure = records,
            _ => {}
        }
    }

    Ok(bundle)
}

async fn fetch_overture_type(
    client: &Client,
    release_dir: &Path,
    release: &str,
    theme: &str,
    ftype: &str,
    frame: &CoordinateFrame,
    wgs_bbox: Wgs84Bbox,
) -> IngestResult<Vec<OvertureFeatureRecord>> {
    let stac_entries = load_or_fetch_stac_index(client, release_dir, release, theme, ftype).await?;
    let matching: Vec<_> = stac_entries
        .iter()
        .filter(|e| wgs_bbox.intersects_array(e.bbox))
        .collect();

    info!(
        release,
        theme,
        ftype,
        total_stac_files = stac_entries.len(),
        matching_files = matching.len(),
        "querying Overture GeoParquet files intersecting target bbox"
    );

    let mut all_records = Vec::new();
    for entry in matching {
        let mut recs =
            read_parquet_bbox(client, &entry.aws_href, theme, ftype, frame, wgs_bbox).await?;
        all_records.append(&mut recs);
    }

    Ok(all_records)
}
