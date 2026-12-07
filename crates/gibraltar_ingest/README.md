# `gibraltar_ingest` (`io`)

External geospatial dataset ingestion crate (Overture Maps, Microsoft Global ML Building Footprints, OpenStreetMap v0.6/Overpass, and elevation/imagery raster downloaders).

## Contents

- `src/overture/` — STAC discovery, HTTP range-reading Parquet client, and WKB geometry decoding into local `EPSG:25830`.
- `src/ms_buildings/` — Microsoft Global ML quadkey tile discovery and GeoJSONL ingestion.
- `src/osm/` — Local `gibraltar_24km_osm.json` loader, polite OSM v0.6 6×6 tiled API client (with recursive quad-split on HTTP 400), Overpass outer-Strait query, and tag/district/tunnel classifier.
- `src/rasters/` — Disk-cached downloaders for Spanish IGN MDT05 WCS, Copernicus GLO-30 COG, Esri slippy tiles, Esri EPSG:25830 exports, and IGN PNOA WMS.
- `src/model/` — Normalized geospatial record types and `Wgs84Bbox`.
