#!/usr/bin/env python3
"""
Headless Blender 5.2 + Arma3ObjectBuilder v2.5.1 Multi-LOD Asset Exporter for @gibraltar.

Converts all current Gibraltar 3D assets into clean, Arma 3 MLOD `.p3d` models
with `autocenter = 0` locked origins, Arma 3 HDR-calibrated darkened albedos,
multi-tier Resolution LODs, and Geometry/Fire/View/Roadway/Shadow LODs:
  1. 5 Stage-3 CGAL + Facade-Stamped buildings (LOD 1 / 3 / 8 + ShadowVolume + Geo/Fire/View/Roadway)
  2. 1 authored building (`King's Bastion Leisure Centre`)
  3. 60 Gibraltar 3D Cliff chunks (LOD 1 <=2400f / LOD 4 <=600f / LOD 12 <=160f + darkened 512px textures)
  4. 49.15 km Strait building massing via ~128 reusable 1:1 unscaled (`scale = 1.0`), roof-anchored (`<= 38 m`) 6-LOD mockup archetype P3Ds (`arch_*.p3d`) covering ~60k placed modules

Usage:
    blender --background --python scripts/export_mod_p3ds.py
"""

from __future__ import annotations

import json
import math
import random
import shutil
import sqlite3
import sys
from pathlib import Path
from typing import Any

import bmesh
import bpy
import numpy as np
from mathutils import Euler, Matrix, Vector

_SCRIPT_DIR = str(Path(__file__).resolve().parent)
if _SCRIPT_DIR not in sys.path:
    sys.path.insert(0, _SCRIPT_DIR)
from _config import load_config

_CFG = load_config()
PROJECT_ROOT = _CFG["workspace_root"]
BUILD_ROOT = _CFG["build_dir"]
ASSETS_SRC = _CFG["assets_src_dir"]
DEM_PATH = _CFG["dem_npy"]
DEM_49KM_PATH = _CFG["dem_49km_raw_su"]
OUTER_BUILDINGS_PATH = _CFG["outer_buildings_cache_json"]
OSM_PATH = _CFG["osm_24km_json"]
WORLD_DB_PATH = _CFG["world_db_path"]
FACADES_DIR = _CFG["facades_dir"]
CLIFFS_DIR = _CFG["cliffs_dir"]
PLACEMENTS_OUT = _CFG["placements_custom_json"]

A3OB_MODULE = _CFG["a3ob_module"]
EXTENT_M = float(_CFG["core_extent_m"])
CELL_SIZE_M = float(_CFG["core_cell_size_m"])
GRID_N = int(_CFG["core_grid_size"])
WORLD_SHIFT_E = float(_CFG["world_shift_easting_m"])
WORLD_SHIFT_N = float(_CFG["world_shift_northing_m"])
WORLD_GRID_N = int(_CFG["world_grid_size"])
WORLD_CELL_M = float(_CFG["world_cell_size_m"])
WORLD_EXTENT_M = WORLD_GRID_N * WORLD_CELL_M
P3D_HDR_GAIN = float(_CFG["p3d_hdr_gain"])
P3D_HDR_GAMMA = float(_CFG["p3d_hdr_gamma"])
P3D_HDR_MAX_F = float(_CFG["p3d_hdr_max_v"]) / 255.0
CLIFF_LOD_TARGETS = [int(v) for v in _CFG["cliff_lod_targets"]]
SKYLINE_CELL_M = float(_CFG["skyline_cell_m"])
SKYLINE_MAX_PER_CELL = int(_CFG["skyline_max_per_cell"])
MOCKUP_CELL_M = float(_CFG["mockup_cell_m"])
MOCKUP_MAX_PER_CELL = int(_CFG["mockup_max_per_cell"])
MOCKUP_MAX_SPAN_M = float(_CFG["mockup_max_span_m"])
MOCKUP_SHORT_BINS_M = sorted(float(v) for v in _CFG["mockup_short_bins_m"])
MOCKUP_LONG_BINS_M = sorted(float(v) for v in _CFG["mockup_long_bins_m"])
MOCKUP_HEIGHT_TIERS_M = sorted(float(v) for v in _CFG["mockup_height_tiers_m"])
MOCKUP_COLOR_VARIANT_TOP_N = int(_CFG["mockup_color_variant_top_n"])


def ensure_a3ob() -> None:
    if not hasattr(bpy.types.Object, "a3ob_properties_object"):
        bpy.ops.preferences.addon_enable(module=A3OB_MODULE)
    if not hasattr(bpy.types.Object, "a3ob_properties_object"):
        raise RuntimeError(f"Failed to enable {A3OB_MODULE}")


def reset_scene() -> None:
    ensure_a3ob()
    for obj in list(bpy.data.objects):
        bpy.data.objects.remove(obj, do_unlink=True)
    for mesh in list(bpy.data.meshes):
        bpy.data.meshes.remove(mesh, do_unlink=True)
    for mat in list(bpy.data.materials):
        bpy.data.materials.remove(mat, do_unlink=True)
    for img in list(bpy.data.images):
        bpy.data.images.remove(img, do_unlink=True)


def sample_dem(dem_north_down: np.ndarray, x: float, y: float) -> float:
    col = x / CELL_SIZE_M
    row = (EXTENT_M - y) / CELL_SIZE_M
    c0 = max(0, min(GRID_N - 2, int(math.floor(col))))
    r0 = max(0, min(GRID_N - 2, int(math.floor(row))))
    fx = max(0.0, min(1.0, col - c0))
    fy = max(0.0, min(1.0, row - r0))
    z00 = float(dem_north_down[r0, c0])
    z10 = float(dem_north_down[r0, c0 + 1])
    z01 = float(dem_north_down[r0 + 1, c0])
    z11 = float(dem_north_down[r0 + 1, c0 + 1])
    return (
        z00 * (1.0 - fx) * (1.0 - fy)
        + z10 * fx * (1.0 - fy)
        + z01 * (1.0 - fx) * fy
        + z11 * fx * fy
    )


def set_a3ob_lod(
    obj: bpy.types.Object,
    lod_id: str,
    resolution: int = 1,
    props: dict[str, str] | None = None,
) -> None:
    p = obj.a3ob_properties_object
    p.is_a3_lod = True
    p.lod = lod_id
    if lod_id in ("0", "4"):
        p.resolution = resolution
    if props:
        p.properties.clear()
        for k, v in props.items():
            item = p.properties.add()
            item.name = k
            item.value = v


def set_a3ob_material(name: str, tex_rel_arma: str, rvmat_rel_arma: str = "") -> bpy.types.Material:
    mat = bpy.data.materials.new(name=name)
    mp = mat.a3ob_properties_material
    mp.texture_type = "CUSTOM"
    mp.color_raw = tex_rel_arma
    if rvmat_rel_arma:
        mp.material_path = rvmat_rel_arma
    return mat


def export_selected_p3d(objs: list[bpy.types.Object], out_path: Path) -> None:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.object.select_all(action="DESELECT")
    for obj in objs:
        obj.hide_viewport = False
        obj.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    res = bpy.ops.a3ob.export_p3d(
        filepath=str(out_path),
        use_selection=True,
        visible_only=False,
        relative_paths=True,
        preserve_normals=True,
        validate_meshes=False,
    )
    if "FINISHED" not in res:
        raise RuntimeError(f"a3ob.export_p3d failed for {out_path}: {res}")


def create_box_mesh(
    name: str,
    min_v: tuple[float, float, float],
    max_v: tuple[float, float, float],
    triangulate: bool = False,
    add_component: bool = True,
    mass_kg: float = 0.0,
) -> bpy.types.Object:
    mesh = bpy.data.meshes.new(name)
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    bm = bmesh.new()
    x0, y0, z0 = min_v
    x1, y1, z1 = max_v
    cx, cy, cz = (x0 + x1) * 0.5, (y0 + y1) * 0.5, (z0 + z1) * 0.5
    sx, sy, sz = max(0.1, x1 - x0), max(0.1, y1 - y0), max(0.1, z1 - z0)
    bmesh.ops.create_cube(
        bm,
        size=1.0,
        matrix=Matrix.Translation((cx, cy, cz)) @ Matrix.Diagonal((sx, sy, sz, 1.0)),
    )
    if triangulate:
        bmesh.ops.triangulate(bm, faces=bm.faces)
    if mass_kg > 0.0 and len(bm.verts) > 0:
        mass_layer = bm.verts.layers.float.new("a3ob_mass")
        per_vert = float(mass_kg) / float(len(bm.verts))
        for v in bm.verts:
            v[mass_layer] = per_vert
    bm.to_mesh(mesh)
    bm.free()
    if add_component:
        vg = obj.vertex_groups.new(name="Component01")
        vg.add(list(range(len(mesh.vertices))), 1.0, "REPLACE")
    return obj


def darken_rgb_for_arma3(
    rgb: tuple[int, int, int],
    gain: float = 0.64,
    gamma: float = 1.15,
    max_v: int = 178,
) -> tuple[int, int, int]:
    """Calibrate standard sRGB albedo down for Arma 3's bright Altis HDR lighting."""
    out = []
    for c in rgb:
        n = max(0.0, min(1.0, c / 255.0))
        n = (n ** gamma) * gain
        out.append(min(max_v, int(round(n * 255.0))))
    return (out[0], out[1], out[2])


def build_palette_png(
    colors_srgb: list[tuple[int, int, int]],
    out_png: Path,
    grid: int = 8,
    cell_px: int = 32,
    darken: bool = True,
) -> None:
    """Create a 256x256 palette PNG with subtle stucco/stone micro-grain & Arma 3 albedo calibration."""
    size = grid * cell_px
    rng = np.random.default_rng(42)
    arr = np.zeros((size, size, 3), dtype=np.uint8)
    for idx in range(grid * grid):
        r_idx = idx // grid
        c_idx = idx % grid
        raw_rgb = colors_srgb[idx] if idx < len(colors_srgb) else (180, 175, 165)
        rgb = darken_rgb_for_arma3(raw_rgb) if darken else raw_rgb
        y0, y1 = r_idx * cell_px, (r_idx + 1) * cell_px
        x0, x1 = c_idx * cell_px, (c_idx + 1) * cell_px
        noise = rng.integers(-6, 7, size=(cell_px, cell_px, 1))
        patch = np.clip(np.array(rgb, dtype=np.int16)[None, None, :] + noise, 0, 255).astype(np.uint8)
        arr[y0:y1, x0:x1, :] = patch
    out_png.parent.mkdir(parents=True, exist_ok=True)
    rgba = np.ones((size, size, 4), dtype=np.float32)
    rgba[:, :, :3] = arr[::-1, :, :].astype(np.float32) / 255.0
    img = bpy.data.images.new(name=out_png.stem, width=size, height=size, alpha=False)
    img.pixels.foreach_set(rgba.ravel())
    img.filepath_raw = str(out_png)
    img.file_format = "PNG"
    img.save()
    bpy.data.images.remove(img)


def make_decimated_lod(
    src_obj: bpy.types.Object,
    name: str,
    target_faces: int,
    resolution: int,
) -> bpy.types.Object | None:
    """Clone visual object and decimate to `target_faces` for clean Arma 3 distance LOD."""
    n_polys = len(src_obj.data.polygons)
    if n_polys <= target_faces + 30:
        return None
    dup = src_obj.copy()
    dup.data = src_obj.data.copy()
    dup.name = name
    bpy.context.scene.collection.objects.link(dup)

    bpy.ops.object.select_all(action="DESELECT")
    dup.select_set(True)
    bpy.context.view_layer.objects.active = dup

    mod = dup.modifiers.new(name="DecimateLOD", type="DECIMATE")
    mod.ratio = max(0.03, min(0.85, float(target_faces) / float(n_polys)))
    bpy.ops.object.modifier_apply(modifier=mod.name)

    if len(dup.data.polygons) < 4:
        bpy.data.objects.remove(dup, do_unlink=True)
        return None
    set_a3ob_lod(dup, "0", resolution=resolution)
    return dup


def srgb_from_linear(c: float) -> int:
    c = max(0.0, min(1.0, c))
    s = 12.92 * c if c <= 0.0031308 else 1.055 * (c ** (1.0 / 2.4)) - 0.055
    return max(0, min(255, int(round(s * 255.0))))


def quantize_color(rgb: tuple[int, int, int], step: int = 16) -> tuple[int, int, int]:
    return (
        min(255, ((rgb[0] + step // 2) // step) * step),
        min(255, ((rgb[1] + step // 2) // step) * step),
        min(255, ((rgb[2] + step // 2) // step) * step),
    )


def build_roadway_from_visual(vis_obj: bpy.types.Object, name: str) -> bpy.types.Object | None:
    """Extract upward-facing flat roof/terrace polygons as Arma 3 Roadway LOD."""
    src_mesh = vis_obj.data
    bm_out = bmesh.new()
    verts = src_mesh.vertices
    added = 0
    for poly in src_mesh.polygons:
        if poly.normal.z > 0.72 and poly.area > 0.25:
            bvs = [bm_out.verts.new(verts[vi].co) for vi in poly.vertices]
            try:
                bm_out.faces.new(bvs)
                added += 1
            except ValueError:
                pass
    if added == 0:
        bm_out.free()
        return None
    bmesh.ops.remove_doubles(bm_out, verts=bm_out.verts, dist=0.01)
    mesh = bpy.data.meshes.new(name)
    bm_out.to_mesh(mesh)
    bm_out.free()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def export_facade_buildings() -> list[dict[str, Any]]:
    """Export all Stage-3 CGAL + Facade-Stamped buildings with multi-tier LODs & darkened Arma 3 palettes."""
    placements: list[dict[str, Any]] = []
    facade_jsons = sorted(FACADES_DIR.glob("*/*.facade.json"))
    print(f"[P3D] Exporting {len(facade_jsons)} Stage-3 CGAL+Facade buildings (multi-LOD + darkened)...")

    out_dir = ASSETS_SRC / "buildings"
    if out_dir.exists():
        shutil.rmtree(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    for fj in facade_jsons:
        meta = json.loads(fj.read_text())
        gers_id = meta["gers_id"]
        name = meta.get("name") or gers_id[:8]
        short = gers_id[:8]
        glb_path = fj.parent / f"bldg_{gers_id}_facade.glb"
        if not glb_path.is_file():
            continue

        wt = meta["world_transform"]
        cx, cy, gz = float(wt["obb_cx"]), float(wt["obb_cy"]), float(wt["ground_z_m"])
        yaw_deg = float(wt["yaw_deg"])

        reset_scene()
        bpy.ops.import_scene.gltf(filepath=str(glb_path))
        meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
        if not meshes:
            continue

        bpy.ops.object.select_all(action="DESELECT")
        for o in meshes:
            o.select_set(True)
        bpy.context.view_layer.objects.active = meshes[0]
        if len(meshes) > 1:
            bpy.ops.object.join()
        vis = bpy.context.view_layer.objects.active
        vis.name = f"LOD_1_{short}"

        vis.rotation_euler = Euler((0.0, 0.0, math.radians(yaw_deg)), "XYZ")
        bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)

        mesh = vis.data
        if len(mesh.vertices) > 25000:
            mod = vis.modifiers.new(name="Decimate", type="DECIMATE")
            mod.ratio = min(0.95, 22000.0 / len(mesh.vertices))
            bpy.ops.object.modifier_apply(modifier=mod.name)
            mesh = vis.data

        color_attr = None
        if mesh.color_attributes:
            color_attr = mesh.color_attributes.active_color or mesh.color_attributes[0]

        face_colors: list[tuple[int, int, int]] = []
        mat_fallbacks: dict[int, tuple[int, int, int]] = {}
        for mi, mat in enumerate(mesh.materials):
            rgb = (205, 195, 180)
            if mat and mat.node_tree:
                for node in mat.node_tree.nodes:
                    if node.type == "BSDF_PRINCIPLED":
                        bc = node.inputs["Base Color"].default_value
                        rgb = (srgb_from_linear(bc[0]), srgb_from_linear(bc[1]), srgb_from_linear(bc[2]))
                        break
            mat_fallbacks[mi] = rgb

        for poly in mesh.polygons:
            if color_attr is not None:
                if color_attr.domain == "CORNER":
                    r_sum = g_sum = b_sum = 0.0
                    for li in poly.loop_indices:
                        c = color_attr.data[li].color
                        r_sum += c[0]
                        g_sum += c[1]
                        b_sum += c[2]
                    n = max(1, len(poly.loop_indices))
                    rgb = (srgb_from_linear(r_sum / n), srgb_from_linear(g_sum / n), srgb_from_linear(b_sum / n))
                else:
                    r_sum = g_sum = b_sum = 0.0
                    for vi in poly.vertices:
                        c = color_attr.data[vi].color
                        r_sum += c[0]
                        g_sum += c[1]
                        b_sum += c[2]
                    n = max(1, len(poly.vertices))
                    rgb = (srgb_from_linear(r_sum / n), srgb_from_linear(g_sum / n), srgb_from_linear(b_sum / n))
            else:
                rgb = mat_fallbacks.get(poly.material_index, (205, 195, 180))
            face_colors.append(quantize_color(rgb, step=16))

        unique_counts: dict[tuple[int, int, int], int] = {}
        for c in face_colors:
            unique_counts[c] = unique_counts.get(c, 0) + 1
        palette = [c for c, _ in sorted(unique_counts.items(), key=lambda kv: -kv[1])[:64]]
        color_to_idx: dict[tuple[int, int, int], int] = {}
        for c in unique_counts:
            if c in palette:
                color_to_idx[c] = palette.index(c)
            else:
                best = min(range(len(palette)), key=lambda i: sum((c[k] - palette[i][k]) ** 2 for k in range(3)))
                color_to_idx[c] = best

        pal_png = out_dir / f"bldg_{short}_co.png"
        build_palette_png(palette, pal_png, grid=8, cell_px=32, darken=True)

        arma_tex = f"gibraltar_assets\\buildings\\bldg_{short}_co.paa"
        a3_mat = set_a3ob_material(f"Mat_Bldg_{short}", arma_tex)
        mesh.materials.clear()
        mesh.materials.append(a3_mat)

        if not mesh.uv_layers:
            mesh.uv_layers.new(name="UVMap")
        uv_layer = mesh.uv_layers.active.data

        grid_n = 8
        for poly, qrgb in zip(mesh.polygons, face_colors):
            poly.material_index = 0
            idx = color_to_idx[qrgb]
            r_idx = idx // grid_n
            c_idx = idx % grid_n
            u0 = (c_idx + 0.15) / grid_n
            u1 = (c_idx + 0.85) / grid_n
            v1 = 1.0 - (r_idx + 0.15) / grid_n
            v0 = 1.0 - (r_idx + 0.85) / grid_n
            corners = [(u0, v0), (u1, v0), (u1, v1), (u0, v1)]
            for k, li in enumerate(poly.loop_indices):
                uv_layer[li].uv = corners[k % 4]

        coords = np.array([[v.co.x, v.co.y, v.co.z] for v in mesh.vertices], dtype=np.float32)
        bmin = tuple(float(x) for x in coords.min(axis=0))
        bmax = tuple(float(x) for x in coords.max(axis=0))

        # Multi-tier Visual LODs: LOD 1 (full), LOD 3 (35%), LOD 8 (8% distant silhouette)
        set_a3ob_lod(vis, "0", resolution=1)
        export_objs = [vis]

        lod3 = make_decimated_lod(vis, f"LOD_3_{short}", max(300, int(len(mesh.polygons) * 0.35)), resolution=3)
        if lod3 is not None:
            export_objs.append(lod3)

        lod8 = make_decimated_lod(vis, f"LOD_8_{short}", max(120, int(len(mesh.polygons) * 0.08)), resolution=8)
        if lod8 is not None:
            export_objs.append(lod8)

        # ShadowVolume 0 (closed triangulated box hull for fast crisp shadows)
        shd = create_box_mesh(f"Shadow_{short}", bmin, bmax, triangulate=True, add_component=False)
        set_a3ob_lod(shd, "4", resolution=0)
        export_objs.append(shd)

        # Geometry LOD
        geo = create_box_mesh(f"Geo_{short}", bmin, bmax, mass_kg=50000.0)
        set_a3ob_lod(
            geo,
            "6",
            props={
                "autocenter": "0",
                "class": "house",
                "map": "house",
                "canocclude": "1",
                "dammage": "no",
            },
        )
        export_objs.append(geo)

        # Fire & View Geometry LODs
        fire = create_box_mesh(f"Fire_{short}", bmin, bmax)
        set_a3ob_lod(fire, "15")
        export_objs.append(fire)

        view = create_box_mesh(f"View_{short}", bmin, bmax)
        set_a3ob_lod(view, "14")
        export_objs.append(view)

        # Roadway LOD (walkable roofs/terraces)
        roadway = build_roadway_from_visual(vis, f"Roadway_{short}")
        if roadway is not None:
            set_a3ob_lod(roadway, "11")
            export_objs.append(roadway)

        p3d_out = out_dir / f"bldg_{short}.p3d"
        export_selected_p3d(export_objs, p3d_out)
        print(
            f"  [OK] {name} -> {p3d_out.name} "
            f"(LOD1={len(mesh.polygons)}f, LOD3={len(lod3.data.polygons) if lod3 else 0}f, "
            f"LOD8={len(lod8.data.polygons) if lod8 else 0}f, {len(palette)} colors)"
        )

        placements.append(
            {
                "kind": "hero_cgal_building",
                "name": name,
                "gers_id": gers_id,
                "stem": f"bldg_{short}",
                "model": f"gibraltar_assets\\buildings\\bldg_{short}.p3d",
                "x": cx,
                "y": gz,
                "z": cy,
                "yaw_deg": 0.0,
                "scale": 1.0,
                "exclude_radius_m": max(float(wt["width_m"]), float(wt["length_m"])) * 0.65 + 4.0,
            }
        )

    return placements


def export_authored_p3ds() -> list[dict[str, Any]]:
    """Re-export any manually authored `.p3d`s from SQLite with baked yaw + autocenter=0."""
    placements: list[dict[str, Any]] = []
    if not WORLD_DB_PATH.is_file():
        return placements

    con = sqlite3.connect(str(WORLD_DB_PATH))
    rows = con.execute(
        """
        SELECT e.id_str, e.name, a.p3d_path, x.obb_cx, x.obb_cy, x.ground_z_m, x.yaw_deg,
               COALESCE(e.obb_width_m, 30.0), COALESCE(e.obb_length_m, 30.0)
        FROM entity_assets a
        JOIN entities e ON e.entity_id = a.entity_id
        JOIN building_extractions x ON x.entity_id = a.entity_id
        WHERE a.p3d_path IS NOT NULL
        """
    ).fetchall()
    con.close()

    out_dir = ASSETS_SRC / "buildings"
    out_dir.mkdir(parents=True, exist_ok=True)

    for id_str, name, p3d_rel, cx, cy, gz, yaw_deg, w_m, l_m in rows:
        p3d_src = PROJECT_ROOT / p3d_rel
        if not p3d_src.is_file():
            continue
        short = id_str[:8]
        reset_scene()
        bpy.ops.a3ob.import_p3d(filepath=str(p3d_src))
        objs = [o for o in bpy.context.scene.objects if o.type == "MESH"]
        if not objs:
            continue

        for o in objs:
            o.rotation_euler = Euler((0.0, 0.0, math.radians(float(yaw_deg))), "XYZ")
        bpy.ops.object.select_all(action="DESELECT")
        for o in objs:
            o.select_set(True)
        bpy.context.view_layer.objects.active = objs[0]
        bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)

        has_geo = False
        for o in objs:
            if o.a3ob_properties_object.lod == "6":
                has_geo = True
                found = False
                for prop in o.a3ob_properties_object.properties:
                    if prop.name.lower() == "autocenter":
                        prop.value = "0"
                        found = True
                if not found:
                    item = o.a3ob_properties_object.properties.add()
                    item.name = "autocenter"
                    item.value = "0"
        if not has_geo:
            geo = create_box_mesh(f"Geo_{short}", (-5.0, -5.0, 0.0), (5.0, 5.0, 8.0))
            set_a3ob_lod(geo, "6", props={"autocenter": "0", "class": "house", "map": "house"})
            objs.append(geo)

        p3d_out = out_dir / f"authored_{short}.p3d"
        export_selected_p3d(objs, p3d_out)
        print(f"  [OK] Authored {name} -> {p3d_out.name}")
        placements.append(
            {
                "kind": "authored_building",
                "name": name or short,
                "gers_id": id_str,
                "stem": f"authored_{short}",
                "model": f"gibraltar_assets\\buildings\\authored_{short}.p3d",
                "x": float(cx),
                "y": float(gz),
                "z": float(cy),
                "yaw_deg": 0.0,
                "scale": 1.0,
                "exclude_radius_m": max(float(w_m), float(l_m)) * 0.65 + 4.0,
            }
        )
    return placements


def export_cliffs() -> list[dict[str, Any]]:
    """Export all 60 Gibraltar 3D Cliff chunks with 3 LODs (2400 / 600 / 160 faces) + darkened 512px textures."""
    placements: list[dict[str, Any]] = []
    meta_files = sorted(CLIFFS_DIR.glob("cliff_*.meta.json"))
    print(f"[P3D] Exporting {len(meta_files)} Gibraltar 3D Cliff chunks (3-LOD + darkened)...")

    out_dir = ASSETS_SRC / "cliffs"
    if out_dir.exists():
        shutil.rmtree(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    for idx, mf in enumerate(meta_files):
        meta = json.loads(mf.read_text())
        chunk_id = meta["chunk_id"]
        glb_path = PROJECT_ROOT / meta["glb_path"]
        if not glb_path.is_file():
            continue
        origin = meta["world_origin_zup"]

        reset_scene()
        bpy.ops.import_scene.gltf(filepath=str(glb_path))
        meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
        if not meshes:
            continue

        bpy.ops.object.select_all(action="DESELECT")
        for o in meshes:
            o.select_set(True)
        bpy.context.view_layer.objects.active = meshes[0]
        if len(meshes) > 1:
            bpy.ops.object.join()
        vis = bpy.context.view_layer.objects.active
        vis.name = f"LOD_1_{chunk_id}"

        vis.location = Vector((0.0, 0.0, 0.0))
        bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)

        # Save embedded rock texture resized to 512x512 & darkened for Arma 3 HDR
        tex_png = out_dir / f"{chunk_id}_co.png"
        saved_tex = False
        for img in bpy.data.images:
            if img.size[0] > 0 and img.size[1] > 0:
                img.scale(512, 512)
                n_px = 512 * 512
                buf = np.empty(n_px * 4, dtype=np.float32)
                img.pixels.foreach_get(buf)
                rgba = buf.reshape((512, 512, 4))
                # Darken RGB channels for Arma 3 HDR calibration from gibraltar.toml
                rgb = np.clip(rgba[:, :, :3], 0.0, 1.0)
                rgba[:, :, :3] = np.minimum(P3D_HDR_MAX_F, (rgb ** P3D_HDR_GAMMA) * P3D_HDR_GAIN)
                img.pixels.foreach_set(rgba.ravel())
                img.filepath_raw = str(tex_png)
                img.file_format = "PNG"
                img.save()
                saved_tex = True
                break
        if not saved_tex:
            build_palette_png([(145, 142, 134)] * 64, tex_png, grid=8, cell_px=32, darken=True)

        # LOD 1 target from gibraltar.toml
        n_polys = len(vis.data.polygons)
        target_lod1 = CLIFF_LOD_TARGETS[0] if len(CLIFF_LOD_TARGETS) > 0 else 2400
        if n_polys > target_lod1:
            mod = vis.modifiers.new(name="Decimate", type="DECIMATE")
            mod.ratio = max(0.03, target_lod1 / float(n_polys))
            bpy.ops.object.modifier_apply(modifier=mod.name)

        if len(vis.data.polygons) == 0 or len(vis.data.vertices) < 3:
            continue

        arma_tex = f"gibraltar_assets\\cliffs\\{chunk_id}_co.paa"
        a3_mat = set_a3ob_material(f"Mat_{chunk_id}", arma_tex)
        vis.data.materials.clear()
        vis.data.materials.append(a3_mat)
        for poly in vis.data.polygons:
            poly.material_index = 0

        set_a3ob_lod(vis, "0", resolution=1)
        export_objs = [vis]

        # LOD 4 & LOD 12 targets from gibraltar.toml
        target_lod4 = CLIFF_LOD_TARGETS[1] if len(CLIFF_LOD_TARGETS) > 1 else 600
        target_lod12 = CLIFF_LOD_TARGETS[2] if len(CLIFF_LOD_TARGETS) > 2 else 160
        lod4 = make_decimated_lod(vis, f"LOD_4_{chunk_id}", target_lod4, resolution=4)
        if lod4 is not None:
            export_objs.append(lod4)
        lod12 = make_decimated_lod(vis, f"LOD_12_{chunk_id}", target_lod12, resolution=12)
        if lod12 is not None:
            export_objs.append(lod12)

        # Anchor Geometry LOD with autocenter=0
        geo = create_box_mesh(f"Geo_{chunk_id}", (-0.25, -0.25, 0.0), (0.25, 0.25, 0.5))
        set_a3ob_lod(
            geo,
            "6",
            props={
                "autocenter": "0",
                "map": "rock",
                "canocclude": "0",
            },
        )
        export_objs.append(geo)

        p3d_out = out_dir / f"{chunk_id}.p3d"
        export_selected_p3d(export_objs, p3d_out)

        if (idx + 1) % 15 == 0 or idx == len(meta_files) - 1:
            print(f"  [CLIFF {idx + 1}/{len(meta_files)}] {chunk_id}: {n_polys} -> LOD1 {len(vis.data.polygons)}f")

        placements.append(
            {
                "kind": "cliff",
                "name": chunk_id,
                "stem": chunk_id,
                "model": f"gibraltar_assets\\cliffs\\{chunk_id}.p3d",
                "x": float(origin[0]),
                "y": float(origin[2]),
                "z": float(origin[1]),
                "yaw_deg": 0.0,
                "scale": 1.0,
            }
        )

    return placements


def sample_dem_49km_su(dem_su: np.ndarray, wx: float, wy: float) -> float:
    """Bilinear lookup on the south-up 16384x16384 f32 49.15 km DEM."""
    col = wx / WORLD_CELL_M
    row = wy / WORLD_CELL_M
    c0 = max(0, min(WORLD_GRID_N - 2, int(math.floor(col))))
    r0 = max(0, min(WORLD_GRID_N - 2, int(math.floor(row))))
    fx = max(0.0, min(1.0, col - c0))
    fy = max(0.0, min(1.0, row - r0))
    z00 = float(dem_su[r0, c0])
    z10 = float(dem_su[r0, c0 + 1])
    z01 = float(dem_su[r0 + 1, c0])
    z11 = float(dem_su[r0 + 1, c0 + 1])
    return (
        z00 * (1.0 - fx) * (1.0 - fy)
        + z10 * fx * (1.0 - fy)
        + z01 * (1.0 - fx) * fy
        + z11 * fx * fy
    )


def _convex_hull_2d(pts: list[tuple[float, float]]) -> list[tuple[float, float]]:
    """Andrew's monotone chain 2D convex hull."""
    uniq = sorted(set(pts))
    if len(uniq) <= 2:
        return uniq

    def cross(o: tuple[float, float], a: tuple[float, float], b: tuple[float, float]) -> float:
        return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])

    lower: list[tuple[float, float]] = []
    for p in uniq:
        while len(lower) >= 2 and cross(lower[-2], lower[-1], p) <= 0.0:
            lower.pop()
        lower.append(p)
    upper: list[tuple[float, float]] = []
    for p in reversed(uniq):
        while len(upper) >= 2 and cross(upper[-2], upper[-1], p) <= 0.0:
            upper.pop()
        upper.append(p)
    return lower[:-1] + upper[:-1]


def compute_min_obb_2d(
    pts: list[tuple[float, float]],
) -> tuple[float, float, float, float, float] | None:
    """Return `(cx, cy, width, length, yaw_rad)` for the minimum-area oriented bounding box."""
    hull = _convex_hull_2d(pts)
    n = len(hull)
    if n < 3:
        return None
    best_area = float("inf")
    best: tuple[float, float, float, float, float] | None = None
    for i in range(n):
        x0, y0 = hull[i]
        x1, y1 = hull[(i + 1) % n]
        dx, dy = x1 - x0, y1 - y0
        elen = math.hypot(dx, dy)
        if elen < 1e-6:
            continue
        ux, uy = dx / elen, dy / elen
        vx, vy = -uy, ux
        min_u = min_v = float("inf")
        max_u = max_v = float("-inf")
        for px, py in hull:
            pu = px * ux + py * uy
            pv = px * vx + py * vy
            if pu < min_u:
                min_u = pu
            if pu > max_u:
                max_u = pu
            if pv < min_v:
                min_v = pv
            if pv > max_v:
                max_v = pv
        w = max_u - min_u
        l = max_v - min_v
        area = w * l
        if area < best_area:
            best_area = area
            cu = 0.5 * (min_u + max_u)
            cv = 0.5 * (min_v + max_v)
            cx = cu * ux + cv * vx
            cy = cu * uy + cv * vy
            yaw = math.atan2(uy, ux)
            best = (cx, cy, w, l, yaw)
    return best


def _arch_stem(bs: float, bl: float, ht: float, variant: int) -> str:
    """Format an ASCII Arma-safe CfgVehicles stem (no decimals) for an instanced mockup archetype."""
    s_dm = int(round(bs * 10.0))
    l_dm = int(round(bl * 10.0))
    h_m = int(round(ht))
    return f"arch_{s_dm:03d}x{l_dm:03d}_h{h_m:02d}_c{variant}"


def _export_archetype_p3d(
    stem: str,
    bs: float,
    bl: float,
    ht: float,
    wall_uv: list[tuple[float, float]],
    roof_uv: list[tuple[float, float]],
    arma_tex: str,
    out_path: Path,
) -> None:
    """Export one 1:1 unscaled (`scale=1.0`), roof-anchored (`Z=0`, base `-ht`) mockup archetype P3D.

    LOD stack:
      - LOD 1 (Resolution 1): 5 quads / 10 tris (buried `-Z` bottom omitted), shared palette material
      - ShadowVolume 0: closed triangulated 12-tri box for real-time shadows
      - Geometry: closed convex `Component01` with `a3ob_mass`, `autocenter=0`, `canocclude=1`
      - Fire Geometry & View Geometry: closed convex `Component01`
      - Roadway: flat walkable roof quad at `Z = 0.0`
    """
    reset_scene()
    hx = 0.5 * bs
    hy = 0.5 * bl
    bmin = (-hx, -hy, -ht)
    bmax = (hx, hy, 0.0)

    # 1. Visual LOD 1 (5 quads / 10 tris — buried bottom face removed)
    bm_vis = bmesh.new()
    uv_layer = bm_vis.loops.layers.uv.new("UVMap")
    box_m = Matrix.Translation((0.0, 0.0, -0.5 * ht)) @ Matrix.Diagonal((bs, bl, ht, 1.0))
    bmesh.ops.create_cube(bm_vis, size=1.0, matrix=box_m)
    bottom_faces = []
    for f in bm_vis.faces:
        f.normal_update()
        if f.normal.z < -0.5:
            bottom_faces.append(f)
    if bottom_faces:
        bmesh.ops.delete(bm_vis, geom=bottom_faces, context="FACES_ONLY")
    for f in bm_vis.faces:
        f.normal_update()
        uv_pick = roof_uv if f.normal.z > 0.5 else wall_uv
        for k, lp in enumerate(f.loops):
            lp[uv_layer].uv = uv_pick[k % 4]

    vis_mesh = bpy.data.meshes.new(f"Vis_{stem}")
    bm_vis.to_mesh(vis_mesh)
    bm_vis.free()
    vis_obj = bpy.data.objects.new(f"Vis_{stem}", vis_mesh)
    bpy.context.scene.collection.objects.link(vis_obj)
    vis_mesh.materials.append(set_a3ob_material(f"Mat_{stem}", arma_tex))
    set_a3ob_lod(vis_obj, "0", resolution=1)

    # 2. ShadowVolume 0 (closed triangulated 12-tri cube)
    shd_obj = create_box_mesh(f"Shadow_{stem}", bmin, bmax, triangulate=True, add_component=False)
    set_a3ob_lod(shd_obj, "4", resolution=0)

    # 3. Geometry LOD (convex Component01 + explicit mass + autocenter=0)
    geo_obj = create_box_mesh(f"Geo_{stem}", bmin, bmax, add_component=True, mass_kg=50000.0)
    set_a3ob_lod(
        geo_obj,
        "6",
        props={
            "autocenter": "0",
            "class": "house",
            "map": "house",
            "canocclude": "1",
            "dammage": "no",
        },
    )

    # 4. Fire Geometry & View Geometry LODs
    fire_obj = create_box_mesh(f"Fire_{stem}", bmin, bmax, add_component=True)
    set_a3ob_lod(fire_obj, "15")

    view_obj = create_box_mesh(f"View_{stem}", bmin, bmax, add_component=True)
    set_a3ob_lod(view_obj, "14")

    # 5. Walkable roof Roadway LOD at Z = 0.0
    bm_road = bmesh.new()
    rv = [
        bm_road.verts.new((-hx, -hy, 0.0)),
        bm_road.verts.new((hx, -hy, 0.0)),
        bm_road.verts.new((hx, hy, 0.0)),
        bm_road.verts.new((-hx, hy, 0.0)),
    ]
    bm_road.faces.new(rv)
    road_mesh = bpy.data.meshes.new(f"Road_{stem}")
    bm_road.to_mesh(road_mesh)
    bm_road.free()
    road_obj = bpy.data.objects.new(f"Road_{stem}", road_mesh)
    bpy.context.scene.collection.objects.link(road_obj)
    set_a3ob_lod(road_obj, "11")

    export_selected_p3d([vis_obj, shd_obj, geo_obj, fire_obj, view_obj, road_obj], out_path)


def export_gibraltar_skyline(exclude_heroes: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """
    Export a compact library of ~130 1:1 unscaled (`scale=1.0`), roof-anchored (`Y=0`)
    instanced OBB building mockup archetype `.p3d`s covering all 49.15 km Strait buildings:
      - Subdivides >`mockup_max_span_m` (38 m) buildings along OBB axes so 0% exceed Arma's 50 m limit
      - Snaps `(short, long)` to discrete `gibraltar.toml` bins and picks smallest height tier `>= h + slope_drop + 1.5`
      - Places every module at `y = z_ground_top + h`, `scale = 1.0`, `yaw_deg = (-deg(eff_yaw)) % 360`
      - Eliminates the 4,143 unique `sky_*.p3d` cell files that caused 103-142 ms streaming freezes
    """
    print("[P3D] Building instanced 49.15 km OBB building mockup archetype library...")
    osm = json.loads(OSM_PATH.read_text())

    use_49km_dem = DEM_49KM_PATH.is_file()
    if use_49km_dem:
        dem_49 = np.memmap(str(DEM_49KM_PATH), dtype="<f4", mode="r", shape=(WORLD_GRID_N, WORLD_GRID_N))
        dem_24 = None
        print(f"  Sampling exact 49.15 km DEM: {DEM_49KM_PATH}")
    else:
        dem_49 = None
        dem_24 = np.load(str(DEM_PATH), mmap_mode="r")
        print(f"  [WARN] 49.15 km DEM missing; falling back to 24.58 km DEM: {DEM_PATH}")

    def sample_world_z(wx: float, wy: float) -> float:
        if dem_49 is not None:
            return sample_dem_49km_su(dem_49, wx, wy)
        return sample_dem(dem_24, wx - WORLD_SHIFT_E, wy - WORLD_SHIFT_N)

    out_dir = ASSETS_SRC / "skyline"
    if out_dir.exists():
        shutil.rmtree(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    wall_palette = [
        (232, 224, 208),  # 0: warm cream
        (240, 236, 228),  # 1: chalk white
        (225, 202, 168),  # 2: Gibraltar ochre
        (219, 186, 158),  # 3: pale terracotta
        (229, 212, 185),  # 4: limestone sand
        (212, 192, 178),  # 5: dusty rose
        (206, 208, 204),  # 6: concrete grey
        (235, 216, 174),  # 7: sunny yellow plaster
        (198, 185, 168),  # 8: weathered stone
        (220, 218, 212),  # 9: modern off-white
        (208, 176, 152),  # 10: salmon plaster
        (188, 194, 196),  # 11: cool light grey
    ]
    roof_palette = [
        (168, 92, 66),    # 12: Spanish terracotta tile
        (152, 86, 62),    # 13: aged clay tile
        (134, 138, 144),  # 14: flat concrete roof
        (156, 154, 148),  # 15: pale gravel flat roof
        (96, 102, 110),   # 16: dark slate roof
        (120, 118, 112),  # 17: weathered tar roof
    ]
    full_palette = wall_palette + roof_palette
    pal_png = out_dir / "gibraltar_palette_co.png"
    build_palette_png(full_palette, pal_png, grid=8, cell_px=32, darken=True)
    arma_tex = "gibraltar_assets\\skyline\\gibraltar_palette_co.paa"

    grid_n = 8

    def swatch_uvs(pidx: int) -> list[tuple[float, float]]:
        r_i = pidx // grid_n
        c_i = pidx % grid_n
        u0 = (c_i + 0.15) / grid_n
        u1 = (c_i + 0.85) / grid_n
        v1 = 1.0 - (r_i + 0.15) / grid_n
        v0 = 1.0 - (r_i + 0.85) / grid_n
        return [(u0, v0), (u1, v0), (u1, v1), (u0, v1)]

    # Hero exclusion circles in 49.15 km world space
    hero_exclusions_world = [
        (float(h["x"]) + WORLD_SHIFT_E, float(h["z"]) + WORLD_SHIFT_N, float(h.get("exclude_radius_m", 25.0)))
        for h in exclude_heroes
    ]

    # Collect subdivided <=38 m building modules and count exact discrete shapes used:
    # module tuple = (zone_tag, mcx, mcy, z_roof, wrp_yaw_deg, bs, bl, ht)
    modules: list[tuple[str, float, float, float, float, float, float, float]] = []
    shape_counts: dict[tuple[float, float, float], int] = {}
    skipped_hero = 0
    skipped_small = 0
    skipped_water = 0
    counts_by_zone = {"gib": 0, "spain": 0, "outer": 0}
    max_span = max(8.0, MOCKUP_MAX_SPAN_M)

    def pick_shape(short_m: float, long_m: float, req_h: float) -> tuple[float, float, float]:
        bs = min(MOCKUP_SHORT_BINS_M, key=lambda b: abs(math.log(b / short_m)))
        valid_longs = [b for b in MOCKUP_LONG_BINS_M if b >= bs]
        if not valid_longs:
            valid_longs = [MOCKUP_LONG_BINS_M[-1]]
        bl = min(valid_longs, key=lambda b: abs(math.log(b / long_m)))
        ht = next((t for t in MOCKUP_HEIGHT_TIERS_M if t >= req_h), MOCKUP_HEIGHT_TIERS_M[-1])
        return (bs, bl, ht)

    def ingest_building_list(
        records: list[dict[str, Any]],
        zone_tag: str,
        shift_x: float,
        shift_y: float,
        check_heroes: bool,
    ) -> None:
        nonlocal skipped_hero, skipped_small, skipped_water
        for b in records:
            ring = b.get("footprint") or b.get("ring") or b.get("pts") or b.get("coords")
            if not ring or len(ring) < 3:
                continue
            pts = [(float(p[0]) + shift_x, float(p[1]) + shift_y) for p in ring]
            if len(pts) >= 2 and abs(pts[0][0] - pts[-1][0]) < 1e-4 and abs(pts[0][1] - pts[-1][1]) < 1e-4:
                pts = pts[:-1]
            if len(pts) < 3:
                continue
            obb = compute_min_obb_2d(pts)
            if obb is None:
                continue
            cx, cy, w, l, yaw = obb
            if w < 1.8 or l < 1.8 or (w * l) < 5.0:
                skipped_small += 1
                continue
            if not (40.0 <= cx <= WORLD_EXTENT_M - 40.0 and 40.0 <= cy <= WORLD_EXTENT_M - 40.0):
                continue
            if check_heroes:
                if any((cx - hx) ** 2 + (cy - hy) ** 2 < hr * hr for hx, hy, hr in hero_exclusions_world):
                    skipped_hero += 1
                    continue
            h = max(3.5, min(65.0, float(b.get("height") or b.get("height_m") or 8.0)))

            # Subdivide oversized footprints along OBB axes so every module stays <= max_span (38 m)
            nx = max(1, math.ceil(w / max_span))
            ny = max(1, math.ceil(l / max_span))
            mw = w / nx
            ml = l / ny
            ca = math.cos(yaw)
            sa = math.sin(yaw)

            # Canonicalize so archetype local X = short side (<= long side)
            if mw <= ml:
                short_m, long_m, eff_yaw = mw, ml, yaw
            else:
                short_m, long_m, eff_yaw = ml, mw, yaw + 0.5 * math.pi
            wrp_yaw_deg = (-math.degrees(eff_yaw)) % 360.0

            for ix in range(nx):
                ox = (ix + 0.5 - 0.5 * nx) * mw
                for iy in range(ny):
                    oy = (iy + 0.5 - 0.5 * ny) * ml
                    mcx = cx + ox * ca - oy * sa
                    mcy = cy + ox * sa + oy * ca
                    if not (40.0 <= mcx <= WORLD_EXTENT_M - 40.0 and 40.0 <= mcy <= WORLD_EXTENT_M - 40.0):
                        continue
                    hw = 0.5 * mw
                    hl = 0.5 * ml
                    zs = [
                        sample_world_z(
                            mcx + sx * hw * ca - sy * hl * sa,
                            mcy + sx * hw * sa + sy * hl * ca,
                        )
                        for sx, sy in ((-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0))
                    ]
                    zs.append(sample_world_z(mcx, mcy))
                    z_ground_top = max(zs)
                    if z_ground_top < 0.2:
                        skipped_water += 1
                        continue
                    slope_drop = z_ground_top - min(zs)
                    req_h = h + slope_drop + 1.5
                    bs, bl, ht = pick_shape(short_m, long_m, req_h)
                    z_roof = z_ground_top + h
                    modules.append((zone_tag, mcx, mcy, z_roof, wrp_yaw_deg, bs, bl, ht))
                    key = (bs, bl, ht)
                    shape_counts[key] = shape_counts.get(key, 0) + 1
                    counts_by_zone[zone_tag] += 1

    # 1. Gibraltar peninsula buildings
    ingest_building_list(
        osm.get("buildings_gibraltar", []),
        "gib",
        WORLD_SHIFT_E,
        WORLD_SHIFT_N,
        check_heroes=True,
    )

    # 2. 24.58 km Spanish Bay districts
    spain_districts = osm.get("buildings_spain_districts", {})
    if isinstance(spain_districts, dict):
        for district_bldgs in spain_districts.values():
            if isinstance(district_bldgs, list):
                ingest_building_list(
                    district_bldgs,
                    "spain",
                    WORLD_SHIFT_E,
                    WORLD_SHIFT_N,
                    check_heroes=False,
                )

    # 3. Outer 49.15 km Strait buildings from Overture Maps (already in world space)
    if OUTER_BUILDINGS_PATH.is_file():
        outer_bldgs = json.loads(OUTER_BUILDINGS_PATH.read_text())
        if isinstance(outer_bldgs, list):
            ingest_building_list(
                outer_bldgs,
                "outer",
                0.0,
                0.0,
                check_heroes=False,
            )
    else:
        print(
            f"  [WARN] Outer Strait buildings cache not found at {OUTER_BUILDINGS_PATH}; "
            "run `gibraltar mod outer-buildings`"
        )

    # Top-N most frequent shapes receive 3 Mediterranean color variants; remaining shapes receive 1
    ranked_shapes = sorted(shape_counts.items(), key=lambda kv: (-kv[1], kv[0]))
    multi_variant_shapes = {shape for shape, _ in ranked_shapes[:MOCKUP_COLOR_VARIANT_TOP_N]}

    # Color presets: (wall_palette_idx, roof_palette_idx)
    med_variants = [(0, 12), (2, 13), (4, 12)]   # warm cream/ochre/sand + terracotta/clay
    tall_variants = [(9, 14), (6, 15), (1, 16)]  # off-white/grey/chalk + concrete/gravel/slate

    # Determine exact archetype keys to export & build placement manifest
    rng = random.Random(1704)
    archetype_specs: dict[str, tuple[float, float, float, int, int]] = {}
    placements: list[dict[str, Any]] = []

    for zone_tag, mcx, mcy, z_roof, wrp_yaw_deg, bs, bl, ht in modules:
        shape = (bs, bl, ht)
        n_vars = 3 if shape in multi_variant_shapes else 1
        var_idx = rng.randrange(n_vars) if n_vars > 1 else 0
        is_modern = ht >= 24.0 or (bs * bl) >= 400.0
        w_idx, r_idx = (tall_variants if is_modern else med_variants)[var_idx]
        stem = _arch_stem(bs, bl, ht, var_idx)
        if stem not in archetype_specs:
            archetype_specs[stem] = (bs, bl, ht, w_idx, r_idx)

        placements.append(
            {
                "kind": f"mockup_archetype_{zone_tag}",
                "name": stem,
                "stem": stem,
                "model": f"gibraltar_assets\\skyline\\{stem}.p3d",
                "x": round(mcx, 2),
                "y": round(z_roof, 2),
                "z": round(mcy, 2),
                "yaw_deg": round(wrp_yaw_deg, 2),
                "scale": 1.0,
                "world_space": True,
                "radius_m": round(0.5 * math.hypot(bs, bl), 2),
            }
        )

    print(
        f"  Queued {len(modules)} <= {max_span:.0f}m modules "
        f"(gib={counts_by_zone['gib']}, spain={counts_by_zone['spain']}, outer={counts_by_zone['outer']}; "
        f"skipped_hero={skipped_hero}, skipped_small={skipped_small}, skipped_water={skipped_water}) "
        f"-> exporting {len(archetype_specs)} unique instanced archetype P3Ds..."
    )

    for idx, (stem, (bs, bl, ht, w_idx, r_idx)) in enumerate(sorted(archetype_specs.items())):
        _export_archetype_p3d(
            stem=stem,
            bs=bs,
            bl=bl,
            ht=ht,
            wall_uv=swatch_uvs(w_idx),
            roof_uv=swatch_uvs(r_idx),
            arma_tex=arma_tex,
            out_path=out_dir / f"{stem}.p3d",
        )
        if (idx + 1) % 30 == 0 or idx == len(archetype_specs) - 1:
            print(f"  [ARCHETYPES {idx + 1}/{len(archetype_specs)}] exported {stem}.p3d")

    print(
        f"  [OK] Exported {len(archetype_specs)} reusable 1:1 building mockup archetypes "
        f"covering {len(placements)} placed modules across 49.15 km"
    )
    return placements


def main() -> None:
    BUILD_ROOT.mkdir(parents=True, exist_ok=True)
    ASSETS_SRC.mkdir(parents=True, exist_ok=True)

    heroes = export_facade_buildings()
    authored = export_authored_p3ds()
    cliffs = export_cliffs()
    skyline = export_gibraltar_skyline(heroes + authored)

    manifest = {
        "heroes": heroes,
        "authored": authored,
        "cliffs": cliffs,
        "skyline": skyline,
    }
    out_manifest = PLACEMENTS_OUT
    out_manifest.parent.mkdir(parents=True, exist_ok=True)
    out_manifest.write_text(json.dumps(manifest, indent=2))
    print(
        f"[P3D] Wrote placement manifest: {out_manifest} "
        f"(heroes={len(heroes)}, authored={len(authored)}, cliffs={len(cliffs)}, skyline={len(skyline)})"
    )


if __name__ == "__main__":
    main()
