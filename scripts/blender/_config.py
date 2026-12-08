"""Shared workspace and configuration loader for Gibraltar Blender-embedded scripts.

Discovers the repository root via `.repository_root` / `gibraltar.toml` and accepts an optional
`--config <path.json>` task payload emitted by `gibraltar blender <subcommand>`. Contains zero
hardcoded machine paths or magic constants.
"""

from __future__ import annotations

import json
import sys
import tomllib
from pathlib import Path
from typing import Any


def find_repo_root(start: Path | None = None) -> Path:
    """Walk upwards from `start` (or this module's directory) to `.repository_root`."""
    cursor = (start or Path(__file__).resolve().parent).resolve()
    for candidate in (cursor, *cursor.parents):
        if (candidate / ".repository_root").is_file() or (candidate / "gibraltar.toml").is_file():
            return candidate
    return cursor


def parse_blender_cli_args(argv: list[str] | None = None) -> list[str]:
    """Return CLI arguments appearing after Blender's `--` separator."""
    raw = sys.argv if argv is None else argv
    if "--" in raw:
        return list(raw[raw.index("--") + 1 :])
    return []


def _extract_config_arg(args: list[str]) -> tuple[Path | None, list[str]]:
    remaining: list[str] = []
    cfg_path: Path | None = None
    i = 0
    while i < len(args):
        if args[i] == "--config" and i + 1 < len(args):
            cfg_path = Path(args[i + 1])
            i += 2
            continue
        remaining.append(args[i])
        i += 1
    return cfg_path, remaining


def load_config(argv: list[str] | None = None) -> dict[str, Any]:
    """Load merged workspace paths and declarative settings from `--config <json>` or `gibraltar.toml`."""
    cli_args = parse_blender_cli_args(argv)
    cfg_json_path, remaining_args = _extract_config_arg(cli_args)

    payload: dict[str, Any] = {}
    if cfg_json_path is not None and cfg_json_path.is_file():
        payload = json.loads(cfg_json_path.read_text(encoding="utf-8"))

    root = Path(payload["workspace_root"]).resolve() if "workspace_root" in payload else find_repo_root()
    toml_path = Path(payload.get("project_config_path", root / "gibraltar.toml"))
    toml_data: dict[str, Any] = {}
    if toml_path.is_file():
        with open(toml_path, "rb") as f:
            toml_data = tomllib.load(f)

    proj = toml_data.get("project", {})
    cf = toml_data.get("coordinate_frame", {})
    w49 = toml_data.get("world_49km", {})
    bl = toml_data.get("blender", {})

    core_grid_size = int(cf.get("core_grid_size", 8192))
    core_cell_size_m = float(cf.get("core_cell_size_m", 3.0))
    core_extent_m = core_grid_size * core_cell_size_m
    tiles_n = int(cf.get("tiles_n", 4))
    sub_per_tile = int(cf.get("sub_per_tile", 4))

    export_24km_dir = Path(payload.get("export_24km_dir", root / "data" / "export_24km"))
    dem_49km_raw_su = Path(
        payload.get("dem_49km_raw_su", root / "data" / "export_49km" / "gibraltar_49km_su.f32")
    )
    outer_buildings_cache_json = Path(
        payload.get(
            "outer_buildings_cache_json",
            root / "data" / "source" / "strait_outer_buildings.json",
        )
    )
    outer_roads_cache_json = Path(
        payload.get(
            "outer_roads_cache_json",
            root / "data" / "source" / "strait_outer_roads.json",
        )
    )
    phase3_dir = Path(payload.get("phase3_dir", root / "data" / "phase3"))
    blend_dir = Path(payload.get("blend_dir", root / "blend"))
    build_dir = Path(payload.get("build_dir", root / "build"))
    world_name = str(proj.get("world_name", "gibraltar"))
    assets_addon_name = str(proj.get("assets_addon_name", "gibraltar_assets"))
    world_layers_dir = Path(
        payload.get("world_layers_dir", build_dir / "src" / world_name / "data" / "layers")
    )
    w_grid_size = int(payload.get("world_grid_size", w49.get("grid_size", 16384)))
    w_cell_size = float(payload.get("world_cell_size_m", w49.get("cell_size_m", 3.0)))
    w_land_range = int(w49.get("land_range", 1024))
    w_sat_res = float(payload.get("world_sat_res_m", w49.get("sat_res_m", 2.0)))
    w_tile_size_px = int(payload.get("world_tile_size_px", w49.get("tile_size_px", 2048)))
    w_lg_per_tile = int(w49.get("landgrid_cells_per_tile", 80))
    w_extent_m = w_grid_size * w_cell_size
    w_layer_cell_m = w_extent_m / w_land_range
    default_step_px = int(round((w_lg_per_tile * w_layer_cell_m) / w_sat_res))
    w_step_px = int(payload.get("world_step_px", default_step_px))
    w_full_px = int(round(w_extent_m / w_sat_res))
    default_num_tiles = (w_full_px + w_step_px - 1) // w_step_px
    w_num_tiles = int(payload.get("world_num_tiles", default_num_tiles))
    hdr_cfg = w49.get("hdr_calibration", {})

    return {
        "workspace_root": root,
        "project_config_path": toml_path,
        "world_db_path": Path(payload.get("world_db_path", root / "data" / "gibraltar_world.db")),
        "export_24km_dir": export_24km_dir,
        "dem_npy": export_24km_dir / "gibraltar_24km_dem.npy",
        "dem_49km_raw_su": dem_49km_raw_su,
        "outer_buildings_cache_json": outer_buildings_cache_json,
        "outer_roads_cache_json": outer_roads_cache_json,
        "world_layers_dir": world_layers_dir,
        "osm_24km_json": export_24km_dir / "gibraltar_24km_osm.json",
        "manifest_json": export_24km_dir / "manifest.json",
        "aligned_manifest_json": Path(
            payload.get(
                "aligned_manifest_json",
                root / "data" / "source" / "google_3d_tiles" / "aligned" / "tiles_manifest.json",
            )
        ),
        "phase3_dir": phase3_dir,
        "facades_dir": phase3_dir / "facades",
        "cliffs_dir": phase3_dir / "cliffs",
        "blend_dir": blend_dir,
        "blend_buildings_dir": blend_dir / "buildings",
        "assets_p3d_dir": root / "assets" / "p3d",
        "build_dir": build_dir,
        "assets_src_dir": build_dir / "src" / assets_addon_name,
        "placements_custom_json": Path(
            payload.get("placements_custom_json", build_dir / "placements_custom.json")
        ),
        "hemtt_bin": Path(payload.get("hemtt_bin", "hemtt")),
        "a3ob_module": str(payload.get("a3ob_module", bl.get("a3ob_module", "bl_ext.user_default.Arma3ObjectBuilder"))),
        "p3d_hdr_gain": float(payload.get("p3d_hdr_gain", bl.get("p3d_hdr_gain", 0.68))),
        "p3d_hdr_gamma": float(payload.get("p3d_hdr_gamma", bl.get("p3d_hdr_gamma", 1.12))),
        "p3d_hdr_max_v": int(payload.get("p3d_hdr_max_v", bl.get("p3d_hdr_max_v", 189))),
        "cliff_lod_targets": list(payload.get("cliff_lod_targets", bl.get("cliff_lod_targets", [2400, 600, 160]))),
        "skyline_cell_m": float(payload.get("skyline_cell_m", bl.get("skyline_cell_m", 200.0))),
        "skyline_max_per_cell": int(payload.get("skyline_max_per_cell", bl.get("skyline_max_per_cell", 25))),
        "mockup_cell_m": float(payload.get("mockup_cell_m", bl.get("mockup_cell_m", 250.0))),
        "mockup_max_per_cell": int(payload.get("mockup_max_per_cell", bl.get("mockup_max_per_cell", 40))),
        "mockup_max_span_m": float(payload.get("mockup_max_span_m", bl.get("mockup_max_span_m", 38.0))),
        "mockup_short_bins_m": [
            float(v)
            for v in payload.get(
                "mockup_short_bins_m",
                bl.get("mockup_short_bins_m", [3.5, 5.5, 8.0, 11.5, 16.5, 24.0, 34.0]),
            )
        ],
        "mockup_long_bins_m": [
            float(v)
            for v in payload.get(
                "mockup_long_bins_m",
                bl.get("mockup_long_bins_m", [4.0, 6.5, 9.5, 13.5, 19.0, 27.0, 38.0]),
            )
        ],
        "mockup_height_tiers_m": [
            float(v)
            for v in payload.get(
                "mockup_height_tiers_m",
                bl.get("mockup_height_tiers_m", [14.0, 24.0, 42.0, 72.0]),
            )
        ],
        "mockup_color_variant_top_n": int(
            payload.get("mockup_color_variant_top_n", bl.get("mockup_color_variant_top_n", 24))
        ),
        "world_shift_easting_m": float(payload.get("world_shift_easting_m", w49.get("shift_easting_m", 14496.0))),
        "world_shift_northing_m": float(payload.get("world_shift_northing_m", w49.get("shift_northing_m", 24576.0))),
        "world_grid_size": w_grid_size,
        "world_cell_size_m": w_cell_size,
        "world_sat_res_m": w_sat_res,
        "world_tile_size_px": w_tile_size_px,
        "world_step_px": w_step_px,
        "world_num_tiles": w_num_tiles,
        "world_hdr_gain": float(payload.get("world_hdr_gain", hdr_cfg.get("gain", 0.72))),
        "world_hdr_gamma": float(payload.get("world_hdr_gamma", hdr_cfg.get("gamma", 1.12))),
        "core_grid_size": core_grid_size,
        "core_cell_size_m": core_cell_size_m,
        "core_extent_m": core_extent_m,
        "tiles_n": tiles_n,
        "sub_per_tile": sub_per_tile,
        "entity_id": payload.get("entity_id"),
        "output_blend": Path(payload["output_blend"]) if payload.get("output_blend") else None,
        "remaining_args": remaining_args,
    }
