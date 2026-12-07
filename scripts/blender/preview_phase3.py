#!/usr/bin/env python3
"""
Phase 3 World Preview Sync for `blend/gibraltar_24km.blend`.

Imports Phase 3 decomposed assets into toggleable collections inside `blend/gibraltar_24km.blend`
at exact local `EPSG:25830` coordinates for visual QA with Eden Camera Nav (`Shift + ~`):
  - `Phase3_Cliffs_55deg`     : Textured steep >55° Rock limestone cliff reference meshes
  - `Phase3_Trees_Markers`    : Instanced canopy markers colored by Mediterranean biome class
  - `Phase3_Infra_Segments`   : Modular linear walls, retaining walls, city walls, fences & piers
  - `Phase3_Authored_Buildings`: Authored Arma 3 `.p3d` models placed at exact `(x, y, z, yaw_deg)`

Usage:
    blender --background blend/gibraltar_24km.blend --python scripts/preview_phase3_in_world.py
    blender --background blend/gibraltar_24km.blend --python scripts/preview_phase3_in_world.py -- --no-save --cliffs-only
"""

from __future__ import annotations

import json
import math
import sqlite3
import sys
from pathlib import Path

import bmesh
import bpy
from mathutils import Euler, Matrix, Vector

_SCRIPT_DIR = str(Path(__file__).resolve().parent)
if _SCRIPT_DIR not in sys.path:
    sys.path.insert(0, _SCRIPT_DIR)
from _config import load_config

_CFG = load_config()
PROJECT_ROOT = _CFG["workspace_root"]
WORLD_DB_PATH = _CFG["world_db_path"]
CLIFFS_DIR = _CFG["cliffs_dir"]
FACADES_DIR = _CFG["facades_dir"]
BLEND_PATH = _CFG["blend_dir"] / "gibraltar_24km.blend"


def _clear_or_create_collection(name: str, parent: bpy.types.Collection | None = None) -> bpy.types.Collection:
    if name in bpy.data.collections:
        col = bpy.data.collections[name]
        for obj in list(col.objects):
            col.objects.unlink(obj)
            if obj.users == 0:
                bpy.data.objects.remove(obj, do_unlink=True)
    else:
        col = bpy.data.collections.new(name)
        (parent or bpy.context.scene.collection).children.link(col)
    return col


def _make_material(name: str, rgba: tuple[float, float, float, float]) -> bpy.types.Material:
    if name in bpy.data.materials:
        return bpy.data.materials[name]
    mat = bpy.data.materials.new(name=name)
    if not getattr(mat, "use_nodes", True):
        mat.use_nodes = True
    bsdf = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    bsdf.inputs["Base Color"].default_value = rgba
    bsdf.inputs["Roughness"].default_value = 0.85
    mat.diffuse_color = rgba
    return mat


def _find_layer_collection(lc: bpy.types.LayerCollection, name: str) -> bpy.types.LayerCollection | None:
    if lc.collection.name == name:
        return lc
    for child in lc.children:
        found = _find_layer_collection(child, name)
        if found is not None:
            return found
    return None


def import_cliffs(root_col: bpy.types.Collection) -> int:
    col = _clear_or_create_collection("Phase3_Cliffs_55deg", root_col)
    if not CLIFFS_DIR.is_dir():
        return 0
    glbs = sorted(CLIFFS_DIR.glob("cliff_*.glb"))
    vl = bpy.context.view_layer
    orig_lc = vl.active_layer_collection
    lc = _find_layer_collection(vl.layer_collection, col.name)
    if lc is not None:
        vl.active_layer_collection = lc

    count = 0
    for glb in glbs:
        before = len(col.objects)
        try:
            bpy.ops.import_scene.gltf(filepath=str(glb))
            for obj in list(col.objects)[before:]:
                obj.name = f"P3_{glb.stem}"
            count += 1
        except Exception as exc:
            print(f"[PHASE3] WARN failed cliff import {glb.name}: {exc}")

    vl.active_layer_collection = orig_lc
    return count


def import_tree_markers(con: sqlite3.Connection, root_col: bpy.types.Collection, max_trees: int = 100000) -> int:
    col = _clear_or_create_collection("Phase3_Trees_Markers", root_col)
    rows = con.execute(
        """
        SELECT centroid_x, centroid_y, COALESCE(ground_z_m, 0.0), COALESCE(height_m, 4.0),
               COALESCE(obb_width_m, 3.0), COALESCE(class, 'unknown')
        FROM entities
        WHERE kind = 8
        LIMIT ?
        """,
        (max_trees,),
    ).fetchall()
    if not rows:
        return 0

    palette = {
        "mediterranean_pine": (0.10, 0.34, 0.14, 1.0),
        "olive_cypress_woodland": (0.26, 0.40, 0.18, 1.0),
        "urban_palm_park": (0.18, 0.56, 0.22, 1.0),
        "rock_maquis_shrub": (0.42, 0.48, 0.22, 1.0),
    }

    # Build one lightweight batched canopy mesh per biome class (4 objects total -> 60 FPS!).
    grouped: dict[str, list[tuple]] = {}
    for row in rows:
        grouped.setdefault(row[5], []).append(row)

    for biome, items in grouped.items():
        mesh = bpy.data.meshes.new(f"P3_Trees_{biome}")
        bm = bmesh.new()
        for x, y, gz, h, diam, _ in items:
            r = max(float(diam) * 0.5, 0.8)
            ch = max(float(h), 1.2)
            # 5-sided low-poly canopy cone from base+0.3*h to base+h
            z_base = float(gz) + ch * 0.25
            z_top = float(gz) + ch
            top_v = bm.verts.new((float(x), float(y), z_top))
            ring_v = []
            for k in range(5):
                ang = (2.0 * math.pi * k) / 5.0
                ring_v.append(bm.verts.new((float(x) + r * math.cos(ang), float(y) + r * math.sin(ang), z_base)))
            for k in range(5):
                bm.faces.new((ring_v[k], ring_v[(k + 1) % 5], top_v))
        bm.to_mesh(mesh)
        bm.free()
        obj = bpy.data.objects.new(f"P3_Trees_{biome}", mesh)
        obj.data.materials.append(_make_material(f"Mat_P3_Tree_{biome}", palette.get(biome, (0.2, 0.45, 0.2, 1.0))))
        col.objects.link(obj)

    return len(rows)


def import_infra_segments(con: sqlite3.Connection, root_col: bpy.types.Collection) -> int:
    col = _clear_or_create_collection("Phase3_Infra_Segments", root_col)
    rows = con.execute(
        """
        SELECT centroid_x, centroid_y, COALESCE(ground_z_m, 0.0), COALESCE(height_m, 2.0),
               COALESCE(obb_yaw_deg, 0.0), COALESCE(obb_length_m, 4.0), COALESCE(obb_width_m, 0.4),
               COALESCE(class, 'wall_segment'), tags_json
        FROM entities
        WHERE kind = 10 AND authority = 4
        """
    ).fetchall()
    if not rows:
        return 0

    colors = {
        "city_wall_segment": (0.76, 0.68, 0.52, 1.0),
        "retaining_wall_segment": (0.58, 0.56, 0.52, 1.0),
        "wall_segment": (0.70, 0.66, 0.60, 1.0),
        "fence_segment": (0.35, 0.40, 0.44, 1.0),
        "pier_segment": (0.48, 0.52, 0.58, 1.0),
        "bridge_segment": (0.62, 0.62, 0.65, 1.0),
    }

    grouped: dict[str, list[tuple]] = {}
    for row in rows:
        grouped.setdefault(row[7], []).append(row)

    for cls, items in grouped.items():
        mesh = bpy.data.meshes.new(f"P3_Infra_{cls}")
        bm = bmesh.new()
        for mx, my, mz, h, yaw_deg, length_m, width_m, _, tags_s in items:
            tags = json.loads(tags_s) if tags_s else {}
            pitch_rad = math.radians(float(tags.get("pitch_deg", 0.0)))
            yaw_rad = math.radians(float(yaw_deg))
            rot = Euler((0.0, -pitch_rad, yaw_rad), "XYZ").to_matrix().to_4x4()
            xf = Matrix.Translation(Vector((float(mx), float(my), float(mz) + float(h) * 0.5))) @ rot
            scale_m = Matrix.Diagonal((max(float(length_m), 0.5), max(float(width_m), 0.25), max(float(h), 0.5), 1.0))
            bmesh.ops.create_cube(bm, size=1.0, matrix=xf @ scale_m)
        bm.to_mesh(mesh)
        bm.free()
        obj = bpy.data.objects.new(f"P3_Infra_{cls}", mesh)
        obj.data.materials.append(_make_material(f"Mat_P3_{cls}", colors.get(cls, (0.6, 0.6, 0.6, 1.0))))
        col.objects.link(obj)

    return len(rows)


def import_authored_buildings(con: sqlite3.Connection, root_col: bpy.types.Collection) -> int:
    col = _clear_or_create_collection("Phase3_Authored_Buildings", root_col)
    rows = con.execute(
        """
        SELECT e.id_str, e.name, a.p3d_path, a.offset_x, a.offset_y, a.offset_z, a.yaw_offset_deg, a.scale,
               x.obb_cx, x.obb_cy, x.ground_z_m, x.yaw_deg
        FROM entity_assets a
        JOIN entities e ON e.entity_id = a.entity_id
        JOIN building_extractions x ON x.entity_id = a.entity_id
        WHERE a.status IN ('authored_p3d', 'archetype_assigned', 'verified')
          AND a.p3d_path IS NOT NULL
        """
    ).fetchall()
    if not rows:
        return 0

    vl = bpy.context.view_layer
    orig_lc = vl.active_layer_collection
    lc = _find_layer_collection(vl.layer_collection, col.name)
    if lc is not None:
        vl.active_layer_collection = lc

    placed = 0
    for id_str, name, p3d_rel, dx, dy, dz, dyaw, scale, cx, cy, gz, yaw_deg in rows:
        p3d_abs = PROJECT_ROOT / p3d_rel
        if not p3d_abs.is_file():
            continue
        before_objs = set(bpy.data.objects)
        before_cols = set(bpy.data.collections)
        try:
            bpy.ops.a3ob.import_p3d(filepath=str(p3d_abs))
        except Exception as exc:
            print(f"[PHASE3] WARN failed P3D import {p3d_abs.name}: {exc}")
            continue
        added_objs = [o for o in bpy.data.objects if o not in before_objs]
        added_cols = [c for c in bpy.data.collections if c not in before_cols]
        loc = Vector((float(cx) + float(dx), float(cy) + float(dy), float(gz) + float(dz)))
        rot_z = math.radians(float(yaw_deg) + float(dyaw))
        for obj in added_objs:
            is_visual = (
                obj.type == "MESH"
                and (not hasattr(obj, "a3ob_properties_object") or obj.a3ob_properties_object.lod == "0")
            )
            if not is_visual:
                bpy.data.objects.remove(obj, do_unlink=True)
                continue
            for existing_col in list(obj.users_collection):
                existing_col.objects.unlink(obj)
            col.objects.link(obj)
            obj.name = f"Authored_{(name or id_str[:8])}"
            obj.location = loc
            obj.rotation_euler = (0.0, 0.0, rot_z)
            obj.scale = (float(scale), float(scale), float(scale))
            placed += 1
        for temp_col in added_cols:
            if len(temp_col.objects) == 0 and len(temp_col.children) == 0:
                bpy.data.collections.remove(temp_col)

    vl.active_layer_collection = orig_lc
    return placed


def import_hero_facade_buildings(root_col: bpy.types.Collection) -> int:
    col = _clear_or_create_collection("Phase3_Hero_Buildings", root_col)
    if not FACADES_DIR.is_dir():
        return 0
    facade_jsons = sorted(FACADES_DIR.glob("*/*.facade.json"))
    if not facade_jsons:
        return 0

    vl = bpy.context.view_layer
    orig_lc = vl.active_layer_collection
    lc = _find_layer_collection(vl.layer_collection, col.name)
    if lc is not None:
        vl.active_layer_collection = lc

    placed = 0
    for fj in facade_jsons:
        meta = json.loads(fj.read_text(encoding="utf-8"))
        gers_id = str(meta.get("gers_id", fj.stem))
        name = str(meta.get("name") or gers_id[:8])
        glb_path = fj.parent / f"bldg_{gers_id}_facade.glb"
        if not glb_path.is_file():
            continue
        wt = meta.get("world_transform") or {}
        cx = float(wt.get("obb_cx", 0.0))
        cy = float(wt.get("obb_cy", 0.0))
        gz = float(wt.get("ground_z_m", 0.0))
        yaw_deg = float(wt.get("yaw_deg", 0.0))

        before = set(bpy.data.objects)
        try:
            bpy.ops.import_scene.gltf(filepath=str(glb_path))
        except Exception as exc:
            print(f"[PHASE3] WARN failed hero GLB import {glb_path.name}: {exc}")
            continue
        added = [o for o in bpy.data.objects if o not in before]
        meshes = [o for o in added if o.type == "MESH"]
        for o in added:
            if o.type != "MESH":
                bpy.data.objects.remove(o, do_unlink=True)
        if not meshes:
            continue

        bpy.ops.object.select_all(action="DESELECT")
        for o in meshes:
            o.select_set(True)
        vl.objects.active = meshes[0]
        if len(meshes) > 1:
            bpy.ops.object.join()
        obj = vl.objects.active
        for existing_col in list(obj.users_collection):
            existing_col.objects.unlink(obj)
        col.objects.link(obj)
        obj.name = f"Hero_{name[:28]}_{gers_id[:8]}"
        obj.location = Vector((cx, cy, gz))
        obj.rotation_euler = Euler((0.0, 0.0, math.radians(yaw_deg)), "XYZ")
        placed += 1

    vl.active_layer_collection = orig_lc
    return placed


def sync_phase3_preview(save_blend: bool = True, cliffs_only: bool = False) -> dict[str, int]:
    root_col = _clear_or_create_collection("Phase3_Decomposition")
    stats = {
        "cliffs": import_cliffs(root_col),
        "trees": 0,
        "infra_segments": 0,
        "authored_buildings": 0,
        "hero_buildings": 0,
    }
    if not cliffs_only:
        stats["hero_buildings"] = import_hero_facade_buildings(root_col)
    if not cliffs_only and WORLD_DB_PATH.is_file():
        con = sqlite3.connect(str(WORLD_DB_PATH))
        try:
            stats["trees"] = import_tree_markers(con, root_col)
            stats["infra_segments"] = import_infra_segments(con, root_col)
            stats["authored_buildings"] = import_authored_buildings(con, root_col)
        finally:
            con.close()

    if save_blend:
        bpy.ops.wm.save_as_mainfile(filepath=str(BLEND_PATH), compress=True)
        print(f"[PHASE3] Saved updated blend -> {BLEND_PATH}")
    print(f"[PHASE3] Preview sync complete: {stats}")
    return stats


def main() -> None:
    args = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    save = "--no-save" not in args
    cliffs_only = "--cliffs-only" in args
    sync_phase3_preview(save_blend=save, cliffs_only=cliffs_only)


if __name__ == "__main__":
    main()
