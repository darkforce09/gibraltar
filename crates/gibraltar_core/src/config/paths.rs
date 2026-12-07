//! Canonical repository path resolution anchored by `.repository_root`.

use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Resource;

/// Resolved repository paths for data sources, caches, builds, native workers, and exports.
#[derive(Debug, Clone, Resource)]
pub struct WorkspacePaths {
    pub root: PathBuf,
    pub project_config_path: PathBuf,
    pub tmp_dir: PathBuf,
    pub workstation_dir: PathBuf,
    pub benchmarks_dir: PathBuf,
    pub source_dir: PathBuf,
    pub export_24km_dir: PathBuf,
    pub export_49km_dir: PathBuf,
    pub manifest_json: PathBuf,
    pub dem_npy: PathBuf,
    pub osm_24km_json: PathBuf,
    pub sat_outer_dir: PathBuf,
    pub sat_hd_dir: PathBuf,
    pub google_3d_tiles_dir: PathBuf,
    pub google_3d_raw_dir: PathBuf,
    pub google_3d_aligned_dir: PathBuf,
    pub google_3d_blender_chunks_dir: PathBuf,
    pub aligned_manifest_json: PathBuf,
    pub overture_cache_dir: PathBuf,
    pub ms_buildings_cache_dir: PathBuf,
    pub copernicus_dir: PathBuf,
    pub strait_sat_cache_dir: PathBuf,
    pub outer_roads_cache_json: PathBuf,
    pub outer_buildings_cache_json: PathBuf,
    pub dem_49km_raw_su: PathBuf,
    pub world_db_path: PathBuf,
    pub phase3_dir: PathBuf,
    pub phase3_buildings_dir: PathBuf,
    pub phase3_reconstructed_dir: PathBuf,
    pub phase3_facades_dir: PathBuf,
    pub phase3_cliffs_dir: PathBuf,
    pub phase3_bare_ground_dir: PathBuf,
    pub blend_dir: PathBuf,
    pub blend_buildings_dir: PathBuf,
    pub assets_p3d_dir: PathBuf,
    pub workshop_dir: PathBuf,
    pub build_dir: PathBuf,
    pub hemtt_workshop_dir: PathBuf,
    pub placements_custom_json: PathBuf,
    pub blender_scripts_dir: PathBuf,
    pub cgal_ksr_bin: PathBuf,
}

impl WorkspacePaths {
    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let project_config_path = root.join("gibraltar.toml");
        let tmp_dir = root.join(".gibraltar").join("tmp");
        let workstation_dir = root.join(".workstation");
        let benchmarks_dir = workstation_dir.join("scratch").join("benchmarks");
        let data_dir = root.join("data");
        let source_dir = data_dir.join("source");
        let export_24km_dir = data_dir.join("export_24km");
        let export_49km_dir = data_dir.join("export_49km");
        let manifest_json = export_24km_dir.join("manifest.json");
        let dem_npy = export_24km_dir.join("gibraltar_24km_dem.npy");
        let osm_24km_json = export_24km_dir.join("gibraltar_24km_osm.json");
        let sat_outer_dir = export_24km_dir.join("sat_tiles");
        let sat_hd_dir = export_24km_dir.join("sat_tiles_hd");
        let google_3d_tiles_dir = source_dir.join("google_3d_tiles");
        let google_3d_raw_dir = google_3d_tiles_dir.join("raw");
        let google_3d_aligned_dir = google_3d_tiles_dir.join("aligned");
        let google_3d_blender_chunks_dir = google_3d_tiles_dir.join("blender_chunks");
        let aligned_manifest_json = google_3d_aligned_dir.join("tiles_manifest.json");
        let overture_cache_dir = source_dir.join("overture_cache");
        let ms_buildings_cache_dir = source_dir.join("ms_buildings");
        let copernicus_dir = source_dir.join("copernicus_strait");
        let strait_sat_cache_dir = source_dir.join("strait_sat_49km");
        let outer_roads_cache_json = source_dir.join("strait_outer_roads.json");
        let outer_buildings_cache_json = source_dir.join("strait_outer_buildings.json");
        let dem_49km_raw_su = export_49km_dir.join("gibraltar_49km_su.f32");
        let world_db_path = data_dir.join("gibraltar_world.db");
        let phase3_dir = data_dir.join("phase3");
        let phase3_buildings_dir = phase3_dir.join("buildings");
        let phase3_reconstructed_dir = phase3_dir.join("reconstructed");
        let phase3_facades_dir = phase3_dir.join("facades");
        let phase3_cliffs_dir = phase3_dir.join("cliffs");
        let phase3_bare_ground_dir = phase3_dir.join("bare_ground");
        let blend_dir = root.join("blend");
        let blend_buildings_dir = blend_dir.join("buildings");
        let assets_p3d_dir = root.join("assets").join("p3d");
        let workshop_dir = root.join("workshop");
        let build_dir = root.join("build");
        let hemtt_workshop_dir = build_dir.join("hemtt_workshop");
        let placements_custom_json = build_dir.join("placements_custom.json");
        let blender_scripts_dir = root.join("scripts").join("blender");
        let cgal_ksr_bin = root
            .join("native")
            .join("cgal_ksr")
            .join("build")
            .join("cgal_ksr");

        Self {
            root,
            project_config_path,
            tmp_dir,
            workstation_dir,
            benchmarks_dir,
            source_dir,
            export_24km_dir,
            export_49km_dir,
            manifest_json,
            dem_npy,
            osm_24km_json,
            sat_outer_dir,
            sat_hd_dir,
            google_3d_tiles_dir,
            google_3d_raw_dir,
            google_3d_aligned_dir,
            google_3d_blender_chunks_dir,
            aligned_manifest_json,
            overture_cache_dir,
            ms_buildings_cache_dir,
            copernicus_dir,
            strait_sat_cache_dir,
            outer_roads_cache_json,
            outer_buildings_cache_json,
            dem_49km_raw_su,
            world_db_path,
            phase3_dir,
            phase3_buildings_dir,
            phase3_reconstructed_dir,
            phase3_facades_dir,
            phase3_cliffs_dir,
            phase3_bare_ground_dir,
            blend_dir,
            blend_buildings_dir,
            assets_p3d_dir,
            workshop_dir,
            build_dir,
            hemtt_workshop_dir,
            placements_custom_json,
            blender_scripts_dir,
            cgal_ksr_bin,
        }
    }

    /// Ensures the repository-contained temporary directory (`.gibraltar/tmp/`) exists and returns it.
    pub fn ensure_tmp_dir(&self) -> std::io::Result<&Path> {
        std::fs::create_dir_all(&self.tmp_dir)?;
        Ok(&self.tmp_dir)
    }

    /// Sharded output directory for per-building clipped `.glb` assets inside one `512 m` cell.
    pub fn building_cell_dir(&self, cell_label: &str) -> PathBuf {
        self.phase3_buildings_dir.join(cell_label)
    }

    /// Sharded `.glb` path for a single clipped building (`bldg_<gers_id>.glb`).
    pub fn building_glb_path(&self, cell_label: &str, id_str: &str) -> PathBuf {
        self.building_cell_dir(cell_label)
            .join(format!("bldg_{id_str}.glb"))
    }

    /// Sharded `.meta.json` world-transform sidecar path for a single clipped building.
    pub fn building_meta_path(&self, cell_label: &str, id_str: &str) -> PathBuf {
        self.building_cell_dir(cell_label)
            .join(format!("bldg_{id_str}.meta.json"))
    }

    /// Sharded output directory for CGAL KSR reconstructed building meshes inside one `512 m` cell.
    pub fn reconstructed_cell_dir(&self, cell_label: &str) -> PathBuf {
        self.phase3_reconstructed_dir.join(cell_label)
    }

    /// Sharded `.glb` path for a CGAL KSR reconstructed architectural building (`bldg_<uuid>_ksr.glb`).
    pub fn reconstructed_glb_path(&self, cell_label: &str, id_str: &str) -> PathBuf {
        self.reconstructed_cell_dir(cell_label)
            .join(format!("bldg_{id_str}_ksr.glb"))
    }

    /// Sharded `.recon.json` semantic/facade-frame sidecar for Stage 3 window/door/interior generation.
    pub fn reconstructed_meta_path(&self, cell_label: &str, id_str: &str) -> PathBuf {
        self.reconstructed_cell_dir(cell_label)
            .join(format!("bldg_{id_str}.recon.json"))
    }

    /// Sharded output directory for Stage 3 facade-stamped building assets inside one `512 m` cell.
    pub fn facade_cell_dir(&self, cell_label: &str) -> PathBuf {
        self.phase3_facades_dir.join(cell_label)
    }

    /// Sharded `.glb` path for a Stage 3 facade-detailed building (`bldg_<uuid>_facade.glb`).
    pub fn facade_glb_path(&self, cell_label: &str, id_str: &str) -> PathBuf {
        self.facade_cell_dir(cell_label)
            .join(format!("bldg_{id_str}_facade.glb"))
    }

    /// Sharded `.facade.json` sidecar containing detected openings, portals, stair roadways, and interior slabs.
    pub fn facade_meta_path(&self, cell_label: &str, id_str: &str) -> PathBuf {
        self.facade_cell_dir(cell_label)
            .join(format!("bldg_{id_str}.facade.json"))
    }

    /// Optional per-building orthographic facade debug PNG directory (`ortho_<uuid>/`).
    pub fn facade_ortho_debug_dir(&self, cell_label: &str, id_str: &str) -> PathBuf {
        self.facade_cell_dir(cell_label)
            .join(format!("ortho_{id_str}"))
    }

    /// Resolves the repository root from the current directory by searching upwards for
    /// `.repository_root`, falling back to `gibraltar.toml` or `data/export_24km/manifest.json`.
    pub fn discover() -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        Self::discover_from(&cwd)
    }

    pub fn discover_from(start: &Path) -> Self {
        let mut cursor: Option<&Path> = Some(start);
        while let Some(dir) = cursor {
            if dir.join(".repository_root").is_file()
                || dir.join("gibraltar.toml").is_file()
                || dir
                    .join("data")
                    .join("export_24km")
                    .join("manifest.json")
                    .is_file()
            {
                return Self::from_root(dir);
            }
            cursor = dir.parent();
        }
        Self::from_root(start)
    }
}
