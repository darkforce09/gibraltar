//! External geospatial data ingestion: Overture Maps STAC/GeoParquet, Microsoft Global ML
//! Building Footprints, OpenStreetMap v0.6 / Overpass, and elevation/satellite raster downloaders.

#![forbid(unsafe_code)]

pub mod error;
pub mod model;
pub mod ms_buildings;
pub mod osm;
pub mod overture;
pub mod rasters;

pub use error::{IngestError, IngestResult};
pub use model::{
    LocalGeom2D, MsBuildingRecord, OsmBuildingRecord, OsmRoadRecord, OsmTunnelRecord,
    OvertureFeatureRecord, OvertureSourceRef, Wgs84Bbox, parse_osm_numeric_id,
};
pub use ms_buildings::ingest_ms_buildings;
pub use osm::{OsmDataset, load_local_osm};
pub use overture::{
    DEFAULT_OVERTURE_RELEASE, OuterBuildingRecord, OvertureBundle, fetch_outer_strait_buildings,
    ingest_overture_release,
};
