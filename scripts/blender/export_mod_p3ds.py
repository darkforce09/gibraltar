#!/usr/bin/env python3
"""
Headless Blender 5.2 + Arma3ObjectBuilder v2.5.1 Multi-LOD Asset Exporter for @gibraltar.

Converts all current Gibraltar 3D assets into clean, Arma 3 MLOD `.p3d` models
with `autocenter = 0` locked origins, Arma 3 HDR-calibrated darkened albedos,
multi-tier Resolution LODs, and Geometry/Fire/View/Roadway/Shadow LODs:
  1. 5 Stage-3 CGAL + Facade-Stamped buildings (LOD 1 / 3 / 8 + ShadowVolume + Geo/Fire/View/Roadway)
  2. 1 authored building (`King's Bastion Leisure Centre`)
  3. 60 Gibraltar 3D Cliff chunks (LOD 1 <=2400f / LOD 4 <=600f / LOD 12 <=160f + darkened 512px textures)
  4. ~2,435 Gibraltar OSM skyline buildings in compact 200m / <=25-building cell P3Ds (LOD 1 + LOD 6)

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
OSM_PATH = _CFG["osm_24km_json"]
WORLD_DB_PATH = _CFG["world_db_path"]
FACADES_DIR = _CFG["facades_dir"]
CLIFFS_DIR = _CFG["cliffs_dir"]
PLACEMENTS_OUT = _CFG["placements_custom_json"]

A3OB_MODULE = _CFG["a3ob_module"]
EXTENT_M = float(_CFG["core_extent_m"])
CELL_SIZE_M = float(_CFG["core_cell_size_m"])
GRID_N = int(_CFG["core_grid_size"])
P3D_HDR_GAIN = float(_CFG["p3d_hdr_gain"])
P3D_HDR_GAMMA = float(_CFG["p3d_hdr_gamma"])
P3D_HDR_MAX_F = float(_CFG["p3d_hdr_max_v"]) / 255.0
CLIFF_LOD_TARGETS = [int(v) for v in _CFG["cliff_lod_targets"]]
SKYLINE_CELL_M = float(_CFG["skyline_cell_m"])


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
        geo = create_box_mesh(f"Geo_{short}", bmin, bmax)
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


def export_gibraltar_skyline(exclude_heroes: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """
    Export ~2,435 Gibraltar OSM skyline buildings in compact 200m cells (max 25 buildings/cell)
    with LOD 1 (pitched/flat roofs), LOD 6 (flat distant massing), darkened Mediterranean palette,
    Geometry, Fire Geometry, and walkable Roadway roofs.
    """
    print("[P3D] Building compact 200m multi-LOD Gibraltar OSM skyline P3Ds...")
    osm = json.loads(OSM_PATH.read_text())
    dem = np.load(str(DEM_PATH), mmap_mode="r")

    raw_bldgs = osm.get("buildings_gibraltar", [])
    print(f"  Loaded {len(raw_bldgs)} Gibraltar OSM buildings")

    out_dir = ASSETS_SRC / "skyline"
    if out_dir.exists():
        shutil.rmtree(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    wall_palette = [
        (232, 224, 208),  # warm cream
        (240, 236, 228),  # chalk white
        (225, 202, 168),  # Gibraltar ochre
        (219, 186, 158),  # pale terracotta
        (229, 212, 185),  # limestone sand
        (212, 192, 178),  # dusty rose
        (206, 208, 204),  # concrete grey
        (235, 216, 174),  # sunny yellow plaster
        (198, 185, 168),  # weathered stone
        (220, 218, 212),  # modern off-white
        (208, 176, 152),  # salmon plaster
        (188, 194, 196),  # cool light grey
    ]
    roof_palette = [
        (168, 92, 66),    # Spanish terracotta tile
        (152, 86, 62),    # aged clay tile
        (134, 138, 144),  # flat concrete roof
        (156, 154, 148),  # pale gravel flat roof
        (96, 102, 110),   # dark slate roof
        (120, 118, 112),  # weathered tar roof
    ]
    full_palette = wall_palette + roof_palette
    pal_png = out_dir / "gibraltar_palette_co.png"
    build_palette_png(full_palette, pal_png, grid=8, cell_px=32, darken=True)
    arma_tex = "gibraltar_assets\\skyline\\gibraltar_palette_co.paa"

    # Compact 200m cells -> smooth Arma 3 streaming!
    CELL_M = SKYLINE_CELL_M
    buckets: dict[tuple[int, int], list[dict[str, Any]]] = {}
    skipped = 0

    for b in raw_bldgs:
        ring = b.get("footprint") or b.get("ring") or b.get("pts") or b.get("coords")
        if not ring or len(ring) < 3:
            continue
        xs = [float(p[0]) for p in ring]
        ys = [float(p[1]) for p in ring]
        cx = sum(xs) / len(xs)
        cy = sum(ys) / len(ys)

        hit = False
        for h in exclude_heroes:
            r = float(h.get("exclude_radius_m", 25.0))
            if (cx - h["x"]) ** 2 + (cy - h["z"]) ** 2 < r * r:
                hit = True
                break
        if hit:
            skipped += 1
            continue

        if max(xs) - min(xs) < 1.5 or max(ys) - min(ys) < 1.5:
            continue

        cell = (int(cx // CELL_M), int(cy // CELL_M))
        buckets.setdefault(cell, []).append(b)

    print(f"  Grouped into {len(buckets)} compact 200m cells (skipped {skipped} overlapping hero footprints)")

    placements: list[dict[str, Any]] = []
    rng = random.Random(1704)
    total_exported = 0

    for (gx, gy), b_list in sorted(buckets.items()):
        CHUNK_MAX = 25
        for sub_idx in range(0, len(b_list), CHUNK_MAX):
            chunk = b_list[sub_idx : sub_idx + CHUNK_MAX]
            sub_id = f"c{gx}_{gy}_p{sub_idx // CHUNK_MAX}"

            all_xs = [
                float(p[0])
                for b in chunk
                for p in (b.get("footprint") or b.get("ring") or b.get("pts") or b.get("coords"))
            ]
            all_ys = [
                float(p[1])
                for b in chunk
                for p in (b.get("footprint") or b.get("ring") or b.get("pts") or b.get("coords"))
            ]
            ox = 0.5 * (min(all_xs) + max(all_xs))
            oy = 0.5 * (min(all_ys) + max(all_ys))

            reset_scene()
            bm_vis = bmesh.new()
            uv_vis = bm_vis.loops.layers.uv.new("UVMap")
            bm_lod6 = bmesh.new()
            uv_lod6 = bm_lod6.loops.layers.uv.new("UVMap")
            bm_geo = bmesh.new()
            bm_road = bmesh.new()

            geo_comp_ranges: list[tuple[int, int]] = []
            grid_n = 8

            def swatch_uvs(pidx: int) -> list[tuple[float, float]]:
                r_i = pidx // grid_n
                c_i = pidx % grid_n
                u0 = (c_i + 0.15) / grid_n
                u1 = (c_i + 0.85) / grid_n
                v1 = 1.0 - (r_i + 0.15) / grid_n
                v0 = 1.0 - (r_i + 0.85) / grid_n
                return [(u0, v0), (u1, v0), (u1, v1), (u0, v1)]

            for b in chunk:
                ring = b.get("footprint") or b.get("ring") or b.get("pts") or b.get("coords")
                pts = [(float(p[0]), float(p[1])) for p in ring]
                if len(pts) >= 2 and abs(pts[0][0] - pts[-1][0]) < 1e-4 and abs(pts[0][1] - pts[-1][1]) < 1e-4:
                    pts = pts[:-1]
                if len(pts) < 3:
                    continue

                area2 = sum(
                    pts[i][0] * pts[(i + 1) % len(pts)][1] - pts[(i + 1) % len(pts)][0] * pts[i][1]
                    for i in range(len(pts))
                )
                if abs(area2) < 2.0:
                    continue
                if area2 < 0:
                    pts.reverse()

                zs = [sample_dem(dem, px, py) for px, py in pts]
                z_base = min(zs) - 2.5
                z_ground_top = max(zs)
                h = float(b.get("height") or b.get("height_m") or 9.0)
                h = max(3.5, min(65.0, h))
                z_eave = z_ground_top + h

                is_tall = h > 16.0 or abs(area2) * 0.5 > 600.0
                wall_idx = rng.randrange(len(wall_palette))
                roof_idx = len(wall_palette) + (rng.choice([2, 3, 5]) if is_tall else rng.choice([0, 1, 4]))
                w_uv = swatch_uvs(wall_idx)
                r_uv = swatch_uvs(roof_idx)

                n = len(pts)
                bot_v = [bm_vis.verts.new((px - ox, py - oy, z_base)) for px, py in pts]
                top_v = [bm_vis.verts.new((px - ox, py - oy, z_eave)) for px, py in pts]

                for i in range(n):
                    j = (i + 1) % n
                    try:
                        f = bm_vis.faces.new((bot_v[i], bot_v[j], top_v[j], top_v[i]))
                        for k, lp in enumerate(f.loops):
                            lp[uv_vis].uv = w_uv[k % 4]
                    except ValueError:
                        pass

                if not is_tall and n <= 12:
                    rcx = sum(px - ox for px, _ in pts) / n
                    rcy = sum(py - oy for _, py in pts) / n
                    ridge_h = min(3.2, max(1.0, math.sqrt(abs(area2) * 0.5) * 0.14))
                    apex = bm_vis.verts.new((rcx, rcy, z_eave + ridge_h))
                    for i in range(n):
                        j = (i + 1) % n
                        try:
                            f = bm_vis.faces.new((top_v[i], top_v[j], apex))
                            for k, lp in enumerate(f.loops):
                                lp[uv_vis].uv = r_uv[k % 3]
                        except ValueError:
                            pass
                else:
                    try:
                        f = bm_vis.faces.new(top_v)
                        for k, lp in enumerate(f.loops):
                            lp[uv_vis].uv = r_uv[k % 4]
                        rv = [bm_road.verts.new((px - ox, py - oy, z_eave)) for px, py in pts]
                        bm_road.faces.new(rv)
                    except ValueError:
                        pass

                # Simple AABB box for BOTH Geometry LOD and ultra-lightweight distant LOD 6!
                bx0 = min(px - ox for px, _ in pts)
                bx1 = max(px - ox for px, _ in pts)
                by0 = min(py - oy for _, py in pts)
                by1 = max(py - oy for _, py in pts)
                box_m = Matrix.Translation(((bx0 + bx1) * 0.5, (by0 + by1) * 0.5, (z_base + z_eave) * 0.5)) @ Matrix.Diagonal(
                    (max(0.5, bx1 - bx0), max(0.5, by1 - by0), max(1.0, z_eave - z_base), 1.0)
                )

                # Distant LOD 6 simple colored box (12 tris total per building!)
                l6_ret = bmesh.ops.create_cube(bm_lod6, size=1.0, matrix=box_m)
                l6_verts_set = set(l6_ret["verts"])
                for f in bm_lod6.faces:
                    if all(v in l6_verts_set for v in f.verts):
                        f.normal_update()
                        uv_pick = r_uv if f.normal.z > 0.5 else w_uv
                        for k, lp in enumerate(f.loops):
                            lp[uv_lod6].uv = uv_pick[k % 4]

                # Geometry LOD convex box
                v_start = len(bm_geo.verts)
                bmesh.ops.create_cube(bm_geo, size=1.0, matrix=box_m)
                v_end = len(bm_geo.verts)
                geo_comp_ranges.append((v_start, v_end))
                total_exported += 1

            if len(bm_vis.faces) == 0:
                bm_vis.free()
                bm_lod6.free()
                bm_geo.free()
                bm_road.free()
                continue

            bmesh.ops.triangulate(bm_vis, faces=[f for f in bm_vis.faces if len(f.verts) > 4])
            vis_mesh = bpy.data.meshes.new(f"Vis_{sub_id}")
            bm_vis.to_mesh(vis_mesh)
            bm_vis.free()
            vis_obj = bpy.data.objects.new(f"Vis_{sub_id}", vis_mesh)
            bpy.context.scene.collection.objects.link(vis_obj)
            a3_mat = set_a3ob_material(f"Mat_Sky_{sub_id}", arma_tex)
            vis_mesh.materials.append(a3_mat)
            set_a3ob_lod(vis_obj, "0", resolution=1)
            export_objs = [vis_obj]

            # Distant LOD 6
            lod6_mesh = bpy.data.meshes.new(f"LOD6_{sub_id}")
            bm_lod6.to_mesh(lod6_mesh)
            bm_lod6.free()
            lod6_obj = bpy.data.objects.new(f"LOD6_{sub_id}", lod6_mesh)
            bpy.context.scene.collection.objects.link(lod6_obj)
            lod6_mesh.materials.append(a3_mat)
            set_a3ob_lod(lod6_obj, "0", resolution=6)
            export_objs.append(lod6_obj)

            # Geometry LOD
            geo_mesh = bpy.data.meshes.new(f"Geo_{sub_id}")
            bm_geo.to_mesh(geo_mesh)
            bm_geo.free()
            geo_obj = bpy.data.objects.new(f"Geo_{sub_id}", geo_mesh)
            bpy.context.scene.collection.objects.link(geo_obj)
            for ci, (vs, ve) in enumerate(geo_comp_ranges, start=1):
                vg = geo_obj.vertex_groups.new(name=f"Component{ci:02d}")
                vg.add(list(range(vs, ve)), 1.0, "REPLACE")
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
            export_objs.append(geo_obj)

            # Fire Geometry LOD
            fire_obj = geo_obj.copy()
            fire_obj.data = geo_mesh.copy()
            fire_obj.name = f"Fire_{sub_id}"
            bpy.context.scene.collection.objects.link(fire_obj)
            set_a3ob_lod(fire_obj, "15")
            export_objs.append(fire_obj)

            # Roadway LOD
            if len(bm_road.faces) > 0:
                bmesh.ops.triangulate(bm_road, faces=[f for f in bm_road.faces if len(f.verts) > 4])
                road_mesh = bpy.data.meshes.new(f"Road_{sub_id}")
                bm_road.to_mesh(road_mesh)
                road_obj = bpy.data.objects.new(f"Road_{sub_id}", road_mesh)
                bpy.context.scene.collection.objects.link(road_obj)
                set_a3ob_lod(road_obj, "11")
                export_objs.append(road_obj)
            bm_road.free()

            p3d_out = out_dir / f"sky_{sub_id}.p3d"
            export_selected_p3d(export_objs, p3d_out)

            placements.append(
                {
                    "kind": "skyline_cell",
                    "name": sub_id,
                    "stem": f"sky_{sub_id}",
                    "model": f"gibraltar_assets\\skyline\\sky_{sub_id}.p3d",
                    "x": ox,
                    "y": 0.0,
                    "z": oy,
                    "yaw_deg": 0.0,
                    "scale": 1.0,
                }
            )

    print(f"  [OK] Exported {total_exported} Gibraltar skyline buildings across {len(placements)} 200m multi-LOD cell P3Ds")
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
