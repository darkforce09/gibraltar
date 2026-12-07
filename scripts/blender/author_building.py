#!/usr/bin/env python3
"""
Phase 3 Per-Object Blender 5.2 + Arma3ObjectBuilder v2.5.1 Building Authoring Harness.

Opens any canonical Gibraltar building's clipped `bldg_<gers_id>.glb` squarely on Blender's
(0, 0, 0) grid (longest OBB axis along +X, ground datum at Z = 0) with exact 2D footprint,
roof/eave planes, local hillside DEM terrain slope patch, 1.8 m human scale guide, and starter
Arma3ObjectBuilder LODs ready to kitbash/model and export directly to Arma 3 MLOD `.p3d` +
register back into `data/gibraltar_world.db`.

CLI Usage (headless or GUI):
    blender --python scripts/author_building.py -- open "Moorish Castle"
    blender --background --python scripts/author_building.py -- open <gers_uuid>
    blender --background blend/buildings/bldg_<gers_uuid>.blend \
        --python scripts/author_building.py -- export [--archetype <id>]

Live Blender 5.2 Session (N-panel):
    Run this script inside Blender's Scripting workspace (or via MCP) to register the
    `Gibraltar` N-panel in the 3D Viewport for one-click Open / Export & Register.
"""

from __future__ import annotations

import json
import math
import sqlite3
import subprocess
import sys
from pathlib import Path
from typing import Any

import bmesh
import bpy
import numpy as np
from mathutils import Vector

_SCRIPT_DIR = str(Path(__file__).resolve().parent)
if _SCRIPT_DIR not in sys.path:
    sys.path.insert(0, _SCRIPT_DIR)
from _config import load_config

_CFG = load_config()
PROJECT_ROOT = _CFG["workspace_root"]
WORLD_DB_PATH = _CFG["world_db_path"]
DEM_NPY_PATH = _CFG["dem_npy"]
MANIFEST_PATH = _CFG["manifest_json"]
BLEND_BUILDINGS_DIR = _CFG["blend_buildings_dir"]
ASSETS_P3D_BUILDINGS_DIR = _CFG["assets_p3d_dir"] / "buildings"
ASSETS_P3D_ARCHETYPES_DIR = _CFG["assets_p3d_dir"] / "archetypes"

A3OB_MODULE = _CFG["a3ob_module"]


def ensure_a3ob_enabled() -> bool:
    if hasattr(bpy.types.Object, "a3ob_properties_object"):
        return True
    try:
        bpy.ops.preferences.addon_enable(module=A3OB_MODULE)
    except Exception as exc:
        print(f"[GIBRALTAR] WARN could not enable {A3OB_MODULE}: {exc}")
    return hasattr(bpy.types.Object, "a3ob_properties_object")


def resolve_building_record(query: str) -> dict[str, Any]:
    if not WORLD_DB_PATH.is_file():
        raise FileNotFoundError(f"World SQLite DB not found: {WORLD_DB_PATH}")
    q = query.strip()
    con = sqlite3.connect(str(WORLD_DB_PATH))
    con.row_factory = sqlite3.Row
    try:
        rows = con.execute(
            """
            SELECT e.id_str, e.name, e.class, e.subtype, e.area_m2, e.height_m,
                   e.ground_z_m, e.photo_roof_height_m, e.photo_eave_height_m,
                   e.obb_yaw_deg, e.obb_width_m, e.obb_length_m,
                   x.glb_path, x.meta_path, x.obb_cx, x.obb_cy, x.ground_z_m AS ext_ground_z,
                   x.yaw_deg AS ext_yaw_deg, x.dem_min_z_m, x.dem_max_z_m
            FROM entities e
            LEFT JOIN building_extractions x ON x.entity_id = e.entity_id
            WHERE e.kind = 0
              AND (e.id_str = ? OR e.id_str LIKE ? OR (e.name IS NOT NULL AND lower(e.name) LIKE lower(?)))
            ORDER BY CASE WHEN e.id_str = ? THEN 0 WHEN e.id_str LIKE ? THEN 1 ELSE 2 END,
                     e.area_m2 DESC
            LIMIT 10
            """,
            (q, f"{q}%", f"%{q}%", q, f"{q}%"),
        ).fetchall()
    finally:
        con.close()

    if not rows:
        raise LookupError(f"No canonical building found matching `{query}`")
    row = dict(rows[0])
    if not row.get("glb_path") or not row.get("meta_path"):
        raise FileNotFoundError(
            f"Building {row['id_str']} ({row.get('name') or '<unnamed>'}) has not been clipped yet. "
            f"Run: gibraltar buildings clip --ids {row['id_str']}"
        )
    return row


def _clear_scene() -> None:
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.unit_settings.system = "METRIC"
    scene.unit_settings.scale_length = 1.0


def _get_or_create_collection(name: str, parent: bpy.types.Collection | None = None) -> bpy.types.Collection:
    if name in bpy.data.collections:
        col = bpy.data.collections[name]
    else:
        col = bpy.data.collections.new(name)
        (parent or bpy.context.scene.collection).children.link(col)
    return col


def _make_flat_material(name: str, rgba: tuple[float, float, float, float], alpha: float = 1.0) -> bpy.types.Material:
    mat = bpy.data.materials.new(name=name)
    if not getattr(mat, "use_nodes", True):
        mat.use_nodes = True
    bsdf = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    bsdf.inputs["Base Color"].default_value = rgba
    bsdf.inputs["Roughness"].default_value = 0.85
    if alpha < 1.0 and "Alpha" in bsdf.inputs:
        bsdf.inputs["Alpha"].default_value = alpha
    mat.diffuse_color = (rgba[0], rgba[1], rgba[2], alpha)
    return mat


def _build_wire_ring_object(
    name: str, ring_2d: list[list[float]], z_level: float, col: bpy.types.Collection
) -> bpy.types.Object:
    mesh = bpy.data.meshes.new(name)
    bm = bmesh.new()
    pts = ring_2d[:-1] if len(ring_2d) > 3 and ring_2d[0] == ring_2d[-1] else ring_2d
    verts = [bm.verts.new((float(p[0]), float(p[1]), z_level)) for p in pts]
    for i in range(len(verts)):
        bm.edges.new((verts[i], verts[(i + 1) % len(verts)]))
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    obj.display_type = "WIRE"
    obj.hide_select = True
    col.objects.link(obj)
    return obj


def _build_terrain_slope_guide(
    meta: dict[str, Any], col: bpy.types.Collection
) -> bpy.types.Object | None:
    if not DEM_NPY_PATH.is_file():
        return None
    extent_m = 24576.0
    if MANIFEST_PATH.is_file():
        manifest = json.loads(MANIFEST_PATH.read_text(encoding="utf-8"))
        extent_m = float(manifest.get("coordinate_frame", {}).get("extent_m", extent_m))

    dem = np.load(str(DEM_NPY_PATH), mmap_mode="r")
    nrows, ncols = dem.shape

    wt = meta["world_transform"]
    cx = float(wt["obb_cx"])
    cy = float(wt["obb_cy"])
    gz = float(wt["ground_z_m"])
    yaw = math.radians(float(wt["yaw_deg"]))
    cos_y, sin_y = math.cos(yaw), math.sin(yaw)

    half_l = max(float(wt["length_m"]) * 0.5 + 8.0, 12.0)
    half_w = max(float(wt["width_m"]) * 0.5 + 8.0, 12.0)
    nx = max(8, min(40, int(round((2.0 * half_l) / 2.0))))
    ny = max(8, min(40, int(round((2.0 * half_w) / 2.0))))

    def sample_z(wx: float, wy: float) -> float:
        u = max(0.0, min(1.0, wx / extent_m))
        v = max(0.0, min(1.0, wy / extent_m))
        cf = u * (ncols - 1)
        rf = (1.0 - v) * (nrows - 1)
        c0 = min(int(math.floor(cf)), ncols - 1)
        r0 = min(int(math.floor(rf)), nrows - 1)
        c1 = min(c0 + 1, ncols - 1)
        r1 = min(r0 + 1, nrows - 1)
        dc, dr = cf - c0, rf - r0
        return float(
            dem[r0, c0] * (1.0 - dc) * (1.0 - dr)
            + dem[r0, c1] * dc * (1.0 - dr)
            + dem[r1, c0] * (1.0 - dc) * dr
            + dem[r1, c1] * dc * dr
        )

    mesh = bpy.data.meshes.new("Guide_Terrain_Slope")
    bm = bmesh.new()
    grid_verts: list[list[Any]] = []
    for iy in range(ny + 1):
        ly = -half_w + (2.0 * half_w) * (iy / ny)
        row_v = []
        for ix in range(nx + 1):
            lx = -half_l + (2.0 * half_l) * (ix / nx)
            wx = cx + lx * cos_y - ly * sin_y
            wy = cy + lx * sin_y + ly * cos_y
            lz = sample_z(wx, wy) - gz
            row_v.append(bm.verts.new((lx, ly, lz)))
        grid_verts.append(row_v)

    for iy in range(ny):
        for ix in range(nx):
            bm.faces.new(
                (
                    grid_verts[iy][ix],
                    grid_verts[iy][ix + 1],
                    grid_verts[iy + 1][ix + 1],
                    grid_verts[iy + 1][ix],
                )
            )
    bm.to_mesh(mesh)
    bm.free()

    obj = bpy.data.objects.new("Guide_Terrain_Slope", mesh)
    obj.data.materials.append(_make_flat_material("Mat_Guide_Terrain", (0.35, 0.55, 0.30, 0.35), alpha=0.35))
    obj.display_type = "WIRE"
    obj.hide_select = True
    col.objects.link(obj)
    return obj


def _build_extruded_massing(
    name: str,
    ring_2d: list[list[float]],
    z_bottom: float,
    z_top: float,
    col: bpy.types.Collection,
) -> bpy.types.Object:
    pts = ring_2d[:-1] if len(ring_2d) > 3 and ring_2d[0] == ring_2d[-1] else ring_2d
    if len(pts) < 3:
        pts = [[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]]

    mesh = bpy.data.meshes.new(name)
    bm = bmesh.new()
    bottom_verts = [bm.verts.new((float(p[0]), float(p[1]), z_bottom)) for p in pts]
    try:
        base_face = bm.faces.new(bottom_verts)
    except ValueError:
        base_face = bm.faces.new(list(reversed(bottom_verts)))

    ret = bmesh.ops.extrude_face_region(bm, geom=[base_face])
    top_verts = [g for g in ret["geom"] if isinstance(g, bmesh.types.BMVert)]
    bmesh.ops.translate(bm, verts=top_verts, vec=Vector((0.0, 0.0, z_top - z_bottom)))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bmesh.ops.triangulate(bm, faces=bm.faces)
    bm.to_mesh(mesh)
    bm.free()

    obj = bpy.data.objects.new(name, mesh)
    col.objects.link(obj)
    return obj


def _tag_a3_lod(
    obj: bpy.types.Object,
    lod_code: str,
    resolution: int = 1,
    named_props: list[tuple[str, str]] | None = None,
) -> None:
    if not hasattr(obj, "a3ob_properties_object"):
        return
    props = obj.a3ob_properties_object
    props.is_a3_lod = True
    props.lod = lod_code
    props.resolution = resolution
    if named_props:
        for k, v in named_props:
            item = props.properties.add()
            item.name = k
            item.value = v


def _build_starter_a3_lods(
    meta: dict[str, Any],
    col: bpy.types.Collection,
) -> dict[str, bpy.types.Object]:
    wt = meta["world_transform"]
    heights = meta["heights"]
    ring = meta.get("local_footprint_outer") or []

    ground_z = float(wt["ground_z_m"])
    dem_min_z = float(heights.get("dem_min_z_m", ground_z))
    roof_h = float(heights.get("photo_roof_height_m") or 8.0)
    roof_h = max(roof_h, 2.5)
    # Include hillside foundation skirt below Z = 0 so slopes never show floating corners in Arma 3.
    z_foundation = min(dem_min_z - ground_z - 1.0, -1.0)

    # 1. Visual LOD 1.000
    lod_vis = _build_extruded_massing("LOD_1.000", ring, z_foundation, roof_h, col)
    lod_vis.data.materials.append(_make_flat_material("Mat_Arma3_Starter", (0.78, 0.75, 0.70, 1.0)))
    _tag_a3_lod(lod_vis, lod_code="0", resolution=1)

    # 2. Geometry LOD (convex hull collision + Component01 + Arma 3 house properties)
    half_l = max(float(wt["length_m"]) * 0.5, 1.0)
    half_w = max(float(wt["width_m"]) * 0.5, 1.0)
    box_ring = [[-half_l, -half_w], [half_l, -half_w], [half_l, half_w], [-half_l, half_w]]
    lod_geo = _build_extruded_massing("LOD_Geometry", box_ring, z_foundation, roof_h, col)
    vg = lod_geo.vertex_groups.new(name="Component01")
    vg.add(list(range(len(lod_geo.data.vertices))), 1.0, "REPLACE")
    _tag_a3_lod(
        lod_geo,
        lod_code="6",
        resolution=1,
        named_props=[("class", "house"), ("map", "house"), ("autocenter", "0")],
    )
    lod_geo.display_type = "WIRE"
    lod_geo.hide_viewport = True

    # 3. ShadowVolume 0.000 (closed manifold triangulated hull)
    lod_shd = _build_extruded_massing("LOD_ShadowVolume_0", ring, z_foundation, roof_h, col)
    _tag_a3_lod(lod_shd, lod_code="4", resolution=0)
    lod_shd.display_type = "WIRE"
    lod_shd.hide_viewport = True

    # 4. LandContact LOD (ground-snapped perimeter points)
    lc_mesh = bpy.data.meshes.new("LOD_LandContact")
    bm = bmesh.new()
    perim_z = meta.get("dem_perimeter_local_z") or []
    if len(perim_z) >= 4:
        step = max(1, len(perim_z) // 8)
        for p in perim_z[::step]:
            bm.verts.new((float(p[0]), float(p[1]), float(p[2])))
    else:
        for corner in box_ring:
            bm.verts.new((corner[0], corner[1], 0.0))
    bm.to_mesh(lc_mesh)
    bm.free()
    lod_lc = bpy.data.objects.new("LOD_LandContact", lc_mesh)
    col.objects.link(lod_lc)
    _tag_a3_lod(lod_lc, lod_code="10", resolution=1)
    lod_lc.hide_viewport = True

    return {
        "visual": lod_vis,
        "geometry": lod_geo,
        "shadow": lod_shd,
        "landcontact": lod_lc,
    }


def open_building(
    query: str,
    save_blend: bool = True,
    reset_existing_blend: bool = False,
    mark_in_progress: bool = False,
) -> dict[str, Any]:
    """Open a clipped building square at (0, 0, 0) in Blender with Arma3ObjectBuilder LODs."""
    ensure_a3ob_enabled()
    rec = resolve_building_record(query)
    gers_id = rec["id_str"]
    glb_path = PROJECT_ROOT / rec["glb_path"]
    meta_path = PROJECT_ROOT / rec["meta_path"]
    if not glb_path.is_file() or not meta_path.is_file():
        raise FileNotFoundError(f"Missing clipped building files: {glb_path} / {meta_path}")

    meta = json.loads(meta_path.read_text(encoding="utf-8"))
    BLEND_BUILDINGS_DIR.mkdir(parents=True, exist_ok=True)
    blend_path = BLEND_BUILDINGS_DIR / f"bldg_{gers_id}.blend"

    if blend_path.is_file() and not reset_existing_blend:
        bpy.ops.wm.open_mainfile(filepath=str(blend_path))
        print(f"[GIBRALTAR] Opened existing authoring blend: {blend_path}")
        return {"gers_id": gers_id, "blend_path": str(blend_path), "reused": True}

    _clear_scene()
    ensure_a3ob_enabled()

    ref_col = _get_or_create_collection("Reference_Photogrammetry")
    guide_col = _get_or_create_collection("Authoring_Guides")
    export_col = _get_or_create_collection("Arma3_P3D_Export")

    # Import clipped photogrammetry GLB square at (0, 0, 0) into Reference_Photogrammetry.
    view_layer = bpy.context.view_layer
    orig_lc = view_layer.active_layer_collection
    for child in view_layer.layer_collection.children:
        if child.collection == ref_col:
            view_layer.active_layer_collection = child
            break

    bpy.ops.import_scene.gltf(filepath=str(glb_path))
    for obj in ref_col.objects:
        obj.name = f"Ref_Photo_{gers_id[:8]}"
        obj.hide_select = True
        if hasattr(obj, "a3ob_properties_object"):
            obj.a3ob_properties_object.is_a3_lod = False

    view_layer.active_layer_collection = orig_lc

    # Guides: 2D footprint at Z=0, eave & roof height guides, local hillside DEM slope, 1.8m human.
    ring = meta.get("local_footprint_outer") or []
    if len(ring) >= 3:
        _build_wire_ring_object("Guide_Footprint_Z0", ring, 0.0, guide_col)
        eave_h = meta["heights"].get("photo_eave_height_m")
        roof_h = meta["heights"].get("photo_roof_height_m")
        if eave_h is not None:
            _build_wire_ring_object("Guide_Eave_Level", ring, float(eave_h), guide_col)
        if roof_h is not None:
            _build_wire_ring_object("Guide_Roof_Level", ring, float(roof_h), guide_col)

    _build_terrain_slope_guide(meta, guide_col)

    # 1.8 m human scale reference just outside +X facade
    human_x = float(meta["world_transform"]["length_m"]) * 0.5 + 2.0
    human_ring = [
        [human_x - 0.25, -0.25],
        [human_x + 0.25, -0.25],
        [human_x + 0.25, 0.25],
        [human_x - 0.25, 0.25],
    ]
    human_obj = _build_extruded_massing("Guide_Human_180cm", human_ring, 0.0, 1.8, guide_col)
    human_obj.data.materials.append(_make_flat_material("Mat_Guide_Human", (0.15, 0.65, 0.95, 1.0)))
    human_obj.hide_select = True

    # Starter Arma 3 P3D LODs (unparented, tagged for Arma3ObjectBuilder v2.5.1)
    _build_starter_a3_lods(meta, export_col)

    # Persist authoring metadata directly on the Blender scene.
    bpy.context.scene["gibraltar_authoring"] = json.dumps(
        {
            "gers_id": gers_id,
            "name": meta.get("name"),
            "glb_path": rec["glb_path"],
            "meta_path": rec["meta_path"],
            "world_transform": meta["world_transform"],
            "heights": meta["heights"],
            "blend_path": str(blend_path.relative_to(PROJECT_ROOT)),
        }
    )

    if save_blend:
        bpy.ops.wm.save_as_mainfile(filepath=str(blend_path), compress=True)
        print(f"[GIBRALTAR] Saved authoring scene -> {blend_path}")

    if mark_in_progress:
        _run_cli_register(
            gers_id=gers_id,
            p3d_rel=None,
            blend_rel=str(blend_path.relative_to(PROJECT_ROOT)),
            archetype=None,
            status="in_progress",
            notes="Opened in Blender authoring harness",
        )

    return {
        "gers_id": gers_id,
        "name": meta.get("name"),
        "blend_path": str(blend_path),
        "glb_path": str(glb_path),
        "world_transform": meta["world_transform"],
        "heights": meta["heights"],
        "reused": False,
    }


def _find_gibraltar_cli() -> list[str]:
    for candidate in (
        PROJECT_ROOT / "target" / "release" / "gibraltar",
        PROJECT_ROOT / "target" / "debug" / "gibraltar",
    ):
        if candidate.is_file():
            return [str(candidate)]
    return ["cargo", "run", "--quiet", "--"]


def _run_cli_register(
    gers_id: str,
    p3d_rel: str | None,
    blend_rel: str | None,
    archetype: str | None,
    status: str,
    notes: str | None = None,
) -> None:
    cmd = _find_gibraltar_cli() + [
        "--workspace",
        str(PROJECT_ROOT),
        "assets",
        "register",
        "--entity",
        gers_id,
        "--status",
        status,
    ]
    if p3d_rel:
        cmd += ["--p3d", p3d_rel]
    if blend_rel:
        cmd += ["--blend", blend_rel]
    if archetype:
        cmd += ["--archetype", archetype]
    if notes:
        cmd += ["--notes", notes]
    subprocess.run(cmd, cwd=str(PROJECT_ROOT), check=True)


def export_current_building(
    archetype_id: str | None = None,
    archetype_name: str | None = None,
    notes: str | None = None,
) -> dict[str, Any]:
    """Export all Arma 3 LOD meshes in `Arma3_P3D_Export` to MLOD `.p3d` and register in SQLite."""
    if not ensure_a3ob_enabled():
        raise RuntimeError(f"Arma3ObjectBuilder extension ({A3OB_MODULE}) is not available")

    raw_meta = bpy.context.scene.get("gibraltar_authoring")
    if not raw_meta:
        raise RuntimeError("Active Blender scene has no `gibraltar_authoring` metadata.")
    info = json.loads(raw_meta)
    gers_id = info["gers_id"]

    export_col = bpy.data.collections.get("Arma3_P3D_Export")
    if export_col is None:
        raise RuntimeError("Missing `Arma3_P3D_Export` collection in scene.")

    # Temporarily unhide LODs for selection + export, then restore visibility.
    prev_hidden: list[tuple[bpy.types.Object, bool]] = []
    lod_objs: list[bpy.types.Object] = []
    lod_summary: dict[str, dict[str, int]] = {}

    bpy.ops.object.select_all(action="DESELECT")
    for obj in export_col.objects:
        if obj.type == "MESH" and obj.a3ob_properties_object.is_a3_lod and obj.parent is None:
            prev_hidden.append((obj, obj.hide_viewport))
            obj.hide_viewport = False
            obj.select_set(True)
            lod_objs.append(obj)
            lod_summary[obj.name] = {
                "lod": int(obj.a3ob_properties_object.lod),
                "resolution": int(obj.a3ob_properties_object.resolution),
                "verts": len(obj.data.vertices),
                "polys": len(obj.data.polygons),
            }

    if not lod_objs:
        raise RuntimeError("No Arma 3 LOD mesh objects (`is_a3_lod=True`) found in `Arma3_P3D_Export`.")

    bpy.context.view_layer.objects.active = lod_objs[0]

    if archetype_id:
        ASSETS_P3D_ARCHETYPES_DIR.mkdir(parents=True, exist_ok=True)
        out_p3d = ASSETS_P3D_ARCHETYPES_DIR / f"{archetype_id}.p3d"
    else:
        ASSETS_P3D_BUILDINGS_DIR.mkdir(parents=True, exist_ok=True)
        out_p3d = ASSETS_P3D_BUILDINGS_DIR / f"bldg_{gers_id}.p3d"

    try:
        res = bpy.ops.a3ob.export_p3d(
            filepath=str(out_p3d),
            use_selection=True,
            visible_only=False,
            relative_paths=True,
            preserve_normals=True,
            validate_meshes=True,
        )
        if "FINISHED" not in res:
            raise RuntimeError(f"a3ob.export_p3d returned {res}")
    finally:
        for obj, was_hidden in prev_hidden:
            obj.hide_viewport = was_hidden

    p3d_rel = str(out_p3d.relative_to(PROJECT_ROOT))
    blend_rel = info.get("blend_path")
    if bpy.data.filepath:
        bpy.ops.wm.save_mainfile()
        try:
            blend_rel = str(Path(bpy.data.filepath).resolve().relative_to(PROJECT_ROOT.resolve()))
        except ValueError:
            blend_rel = bpy.data.filepath

    if archetype_id:
        wt = info.get("world_transform", {})
        h = info.get("heights", {})
        cmd = _find_gibraltar_cli() + [
            "--workspace",
            str(PROJECT_ROOT),
            "assets",
            "archetype-add",
            "--id",
            archetype_id,
            "--name",
            archetype_name or archetype_id,
            "--category",
            "building",
            "--p3d",
            p3d_rel,
            "--lod-json",
            json.dumps(lod_summary),
        ]
        if blend_rel:
            cmd += ["--blend", blend_rel]
        if wt.get("width_m"):
            cmd += ["--width-m", f"{float(wt['width_m']):.2f}"]
        if wt.get("length_m"):
            cmd += ["--length-m", f"{float(wt['length_m']):.2f}"]
        if h.get("photo_roof_height_m"):
            cmd += ["--height-m", f"{float(h['photo_roof_height_m']):.2f}"]
        subprocess.run(cmd, cwd=str(PROJECT_ROOT), check=True)

    _run_cli_register(
        gers_id=gers_id,
        p3d_rel=p3d_rel,
        blend_rel=blend_rel,
        archetype=archetype_id,
        status="archetype_assigned" if archetype_id else "authored_p3d",
        notes=notes or f"Exported {len(lod_objs)} LODs via Arma3ObjectBuilder",
    )

    result = {
        "gers_id": gers_id,
        "p3d_path": str(out_p3d),
        "p3d_bytes": out_p3d.stat().st_size if out_p3d.is_file() else 0,
        "archetype_id": archetype_id,
        "lods": lod_summary,
    }
    print(f"[GIBRALTAR] Exported & registered P3D: {json.dumps(result, indent=2)}")
    return result


# ---------------------------------------------------------------------------
# Live Blender 5.2 N-Panel UI (`Gibraltar` tab in 3D Viewport)
# ---------------------------------------------------------------------------

class GIBRALTAR_OT_open_building(bpy.types.Operator):
    bl_idname = "gibraltar.open_building"
    bl_label = "Open Building at Origin"
    bl_description = "Import clipped bldg_<gers_id>.glb squarely on (0,0,0) with Arma 3 LOD starters"

    def execute(self, context):
        query = context.scene.get("gibraltar_query", "").strip()
        if not query:
            self.report({"ERROR"}, "Enter a GERS UUID or landmark name first.")
            return {"CANCELLED"}
        try:
            info = open_building(query, save_blend=True, mark_in_progress=True)
            self.report({"INFO"}, f"Opened {info.get('name') or info['gers_id']}")
            return {"FINISHED"}
        except Exception as exc:
            self.report({"ERROR"}, str(exc))
            return {"CANCELLED"}


class GIBRALTAR_OT_export_p3d(bpy.types.Operator):
    bl_idname = "gibraltar.export_register_p3d"
    bl_label = "Export P3D & Register"
    bl_description = "Export Arma3_P3D_Export LODs via Arma3ObjectBuilder and register in gibraltar_world.db"

    def execute(self, context):
        arch = context.scene.get("gibraltar_archetype", "").strip() or None
        try:
            res = export_current_building(archetype_id=arch)
            self.report({"INFO"}, f"Exported {Path(res['p3d_path']).name} ({res['p3d_bytes']} bytes)")
            return {"FINISHED"}
        except Exception as exc:
            self.report({"ERROR"}, str(exc))
            return {"CANCELLED"}


class GIBRALTAR_PT_author_panel(bpy.types.Panel):
    bl_label = "Gibraltar Building Author"
    bl_idname = "GIBRALTAR_PT_author_panel"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "Gibraltar"

    def draw(self, context):
        layout = self.layout
        scene = context.scene
        layout.prop(scene, '["gibraltar_query"]', text="ID / Name")
        layout.operator("gibraltar.open_building", icon="IMPORT")
        layout.separator()
        layout.prop(scene, '["gibraltar_archetype"]', text="Archetype")
        layout.operator("gibraltar.export_register_p3d", icon="EXPORT")
        if scene.get("gibraltar_authoring"):
            info = json.loads(scene["gibraltar_authoring"])
            box = layout.box()
            box.label(text=f"GERS: {info['gers_id'][:13]}...")
            if info.get("name"):
                box.label(text=f"Name: {info['name']}")
            wt = info.get("world_transform", {})
            box.label(text=f"OBB: {wt.get('length_m', 0):.1f} x {wt.get('width_m', 0):.1f} m")
            h = info.get("heights", {})
            if h.get("photo_roof_height_m") is not None:
                box.label(text=f"Roof H: {h['photo_roof_height_m']:.1f} m")


_UI_CLASSES = (
    GIBRALTAR_OT_open_building,
    GIBRALTAR_OT_export_p3d,
    GIBRALTAR_PT_author_panel,
)


def register_panel() -> None:
    if "gibraltar_query" not in bpy.context.scene:
        bpy.context.scene["gibraltar_query"] = ""
    if "gibraltar_archetype" not in bpy.context.scene:
        bpy.context.scene["gibraltar_archetype"] = ""
    for cls in _UI_CLASSES:
        try:
            bpy.utils.unregister_class(cls)
        except Exception:
            pass
        bpy.utils.register_class(cls)
    print("[GIBRALTAR] Registered 3D View N-Panel: Gibraltar -> Gibraltar Building Author")


def _parse_cli_args() -> list[str]:
    if "--" in sys.argv:
        return sys.argv[sys.argv.index("--") + 1 :]
    return []


def main() -> None:
    args = list(_CFG["remaining_args"])
    if not args and _CFG.get("entity_id"):
        args = ["open", str(_CFG["entity_id"])]
    if not args:
        register_panel()
        return

    cmd = args[0].lower()
    if cmd == "open":
        if len(args) < 2:
            raise SystemExit("Usage: author_building.py -- open <gers_id_or_name> [--reset] [--no-save]")
        query = args[1]
        reset = "--reset" in args
        save = "--no-save" not in args
        mark = "--mark-in-progress" in args
        info = open_building(query, save_blend=save, reset_existing_blend=reset, mark_in_progress=mark)
        print(json.dumps(info, indent=2))
    elif cmd == "export":
        archetype = None
        notes = None
        if "--archetype" in args:
            idx = args.index("--archetype")
            if idx + 1 < len(args):
                archetype = args[idx + 1]
        if "--notes" in args:
            idx = args.index("--notes")
            if idx + 1 < len(args):
                notes = args[idx + 1]
        export_current_building(archetype_id=archetype, notes=notes)
    elif cmd == "register-panel":
        register_panel()
    else:
        raise SystemExit(f"Unknown command `{cmd}`; expected `open`, `export`, or `register-panel`.")


if __name__ == "__main__":
    main()
