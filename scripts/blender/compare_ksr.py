#!/usr/bin/env python3
"""
Side-by-Side Blender 5.2 Visual Comparison for Milestone 1 (CGAL 6.2 KSR vs Raw Photogrammetry).

Builds `blend/ksr_benchmark_5.blend` arranging all reconstructed buildings cleanly along +X:
  - `Row_Raw_Photogrammetry` (Y = 0)        : Raw cropped `bldg_<uuid>.glb` with native Google textures
  - `Row_CGAL_KSR_Color`     (Y = +spacing) : CGAL 6.2 KSR architectural mesh tinted to real median RGB
  - `Row_CGAL_Overlay_Wire`  (Y = 0, hidden): Toggleable wireframe overlay on raw mesh to audit fit

Also renders high-resolution 3/4 isometric side-by-side comparison PNGs (raw on left, CGAL KSR
on right) for every building + a 5-building overview strip!

Usage:
    blender --background --python scripts/compare_ksr_buildings.py -- [--render-dir <dir>]
"""

from __future__ import annotations

import json
import math
import sqlite3
import sys
from pathlib import Path
from typing import Any

import bpy
from mathutils import Vector

_SCRIPT_DIR = str(Path(__file__).resolve().parent)
if _SCRIPT_DIR not in sys.path:
    sys.path.insert(0, _SCRIPT_DIR)
from _config import load_config

_CFG = load_config()
PROJECT_ROOT = _CFG["workspace_root"]
WORLD_DB_PATH = _CFG["world_db_path"]
BLEND_OUT = _CFG["blend_dir"] / "ksr_benchmark_5.blend"

BENCHMARK_IDS = [
    "cb7e8b0c-2698-4014-914f-4353e0af224a",  # Europa Mews (pitched/hipped + overhangs)
    "8c2a105e-78a2-4b7a-8427-faa6476181cc",  # Gibraltar Parliament (Old Town civic)
    "e47b2d4e-2804-41ed-b1b5-1771292f72e3",  # Ark Royal House (modern flat block)
    "52b1fff5-6c67-4196-9e5f-f5bc299d2e22",  # Prior Park School (13.0m steep hillside)
    "ac0e9a10-8e58-4169-ab56-c685d5ca7a93",  # Cathedral of the Holy Trinity (landmark)
]


def _load_records() -> list[dict[str, Any]]:
    con = sqlite3.connect(str(WORLD_DB_PATH))
    con.row_factory = sqlite3.Row
    rows = []
    try:
        for uid in BENCHMARK_IDS:
            r = con.execute(
                """
                SELECT e.id_str, e.name, e.area_m2, x.glb_path, x.meta_path,
                       k.ksr_glb_path, k.recon_json_path, k.input_tris, k.output_polys,
                       k.output_tris, k.wall_count, k.roof_count, k.overhang_count,
                       k.is_watertight, k.elapsed_ms
                FROM entities e
                JOIN building_extractions x ON x.entity_id = e.entity_id
                JOIN building_reconstructions k ON k.entity_id = e.entity_id
                WHERE e.id_str = ?
                """,
                (uid,),
            ).fetchone()
            if r:
                rows.append(dict(r))
    finally:
        con.close()
    return rows


def _get_or_create_col(name: str, parent: bpy.types.Collection | None = None) -> bpy.types.Collection:
    if name in bpy.data.collections:
        return bpy.data.collections[name]
    col = bpy.data.collections.new(name)
    (parent or bpy.context.scene.collection).children.link(col)
    return col


def _import_glb_into(glb_path: Path, col: bpy.types.Collection, name_prefix: str) -> list[bpy.types.Object]:
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(glb_path))
    added = [o for o in bpy.data.objects if o not in before]
    meshes = []
    for idx, obj in enumerate(added):
        for c in list(obj.users_collection):
            c.objects.unlink(obj)
        col.objects.link(obj)
        obj.name = f"{name_prefix}_{idx}" if len(added) > 1 else name_prefix
        if obj.type == "MESH":
            meshes.append(obj)
    return meshes


def _wire_vertex_color_shader(obj: bpy.types.Object) -> None:
    """Ensure every material on KSR mesh uses its COLOR_0 attribute in Principled BSDF."""
    if obj.type != "MESH" or not obj.data.color_attributes:
        return
    attr_name = obj.data.color_attributes[0].name
    for mat in obj.data.materials:
        if mat is None or not mat.node_tree:
            continue
        nt = mat.node_tree
        bsdf = next((n for n in nt.nodes if n.type == "BSDF_PRINCIPLED"), None)
        if bsdf is None:
            continue
        if not bsdf.inputs["Base Color"].is_linked:
            vc = nt.nodes.new("ShaderNodeVertexColor")
            vc.layer_name = attr_name
            vc.location = (-320, 260)
            nt.links.new(vc.outputs["Color"], bsdf.inputs["Base Color"])


def _bounds_world(objs: list[bpy.types.Object]) -> tuple[Vector, Vector]:
    bmin = Vector((1e9, 1e9, 1e9))
    bmax = Vector((-1e9, -1e9, -1e9))
    for obj in objs:
        for corner in obj.bound_box:
            wc = obj.matrix_world @ Vector(corner)
            bmin.x = min(bmin.x, wc.x)
            bmin.y = min(bmin.y, wc.y)
            bmin.z = min(bmin.z, wc.z)
            bmax.x = max(bmax.x, wc.x)
            bmax.y = max(bmax.y, wc.y)
            bmax.z = max(bmax.z, wc.z)
    return bmin, bmax


def _setup_lighting_and_world() -> None:
    scene = bpy.context.scene
    scene.unit_settings.system = "METRIC"
    scene.unit_settings.scale_length = 1.0

    # Use Blender 5.2 real-time PBR EEVEE so BOTH native Google textures (Raw) AND
    # real-world COLOR_0 vertex colors (CGAL KSR) render in full color with crisp daylight shadows!
    engines = {i.identifier for i in bpy.types.RenderSettings.bl_rna.properties["engine"].enum_items}
    if "BLENDER_EEVEE" in engines:
        scene.render.engine = "BLENDER_EEVEE"
        if hasattr(scene, "eevee"):
            scene.eevee.taa_render_samples = 32
    elif "CYCLES" in engines:
        scene.render.engine = "CYCLES"
        scene.cycles.device = "CPU"
        scene.cycles.samples = 24
    else:
        scene.render.engine = "BLENDER_WORKBENCH"

    world = bpy.data.worlds.new("Gibraltar_Daylight")
    scene.world = world
    if world.node_tree:
        nt = world.node_tree
        nt.nodes.clear()
        bg = nt.nodes.new("ShaderNodeBackground")
        bg.inputs["Color"].default_value = (0.68, 0.77, 0.88, 1.0)
        bg.inputs["Strength"].default_value = 0.45
        out = nt.nodes.new("ShaderNodeOutputWorld")
        nt.links.new(bg.outputs["Background"], out.inputs["Surface"])

    # Balanced Mediterranean sun light so bright white Gibraltar plaster shows crisp facets
    sun_data = bpy.data.lights.new("Sun_Gibraltar", type="SUN")
    sun_data.energy = 1.85
    sun_data.color = (1.0, 0.96, 0.89)
    sun_data.angle = math.radians(1.5)
    sun_obj = bpy.data.objects.new("Sun_Gibraltar", sun_data)
    sun_obj.rotation_euler = (math.radians(52.0), math.radians(14.0), math.radians(-38.0))
    scene.collection.objects.link(sun_obj)

    # Soft sky fill from opposite azimuth so shadowed facades remain readable
    fill_data = bpy.data.lights.new("Sun_Fill", type="SUN")
    fill_data.energy = 0.55
    fill_data.color = (0.82, 0.90, 1.0)
    fill_obj = bpy.data.objects.new("Sun_Fill", fill_data)
    fill_obj.rotation_euler = (math.radians(58.0), 0.0, math.radians(142.0))
    scene.collection.objects.link(fill_obj)

    vts = {i.identifier for i in scene.view_settings.bl_rna.properties["view_transform"].enum_items}
    if "AgX" in vts:
        scene.view_settings.view_transform = "AgX"
    elif "Filmic" in vts:
        scene.view_settings.view_transform = "Filmic"
    else:
        scene.view_settings.view_transform = "Standard"
    scene.render.image_settings.file_format = "PNG"


def _aim_camera(cam_obj: bpy.types.Object, eye: Vector, target: Vector) -> None:
    cam_obj.location = eye
    direction = target - eye
    cam_obj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()


def build_and_render(render_dir: Path | None = None, save_blend: bool = True) -> dict[str, Any]:
    records = _load_records()
    if not records:
        raise RuntimeError("No reconstructed benchmark buildings found in gibraltar_world.db")

    bpy.ops.wm.read_factory_settings(use_empty=True)
    _setup_lighting_and_world()

    raw_col = _get_or_create_col("Row_Raw_Photogrammetry")
    ksr_col = _get_or_create_col("Row_CGAL_KSR_Color")
    wire_col = _get_or_create_col("Row_CGAL_Overlay_Wire")
    label_col = _get_or_create_col("Comparison_Labels")

    cam_data = bpy.data.cameras.new("QA_Camera")
    cam_data.lens = 42.0
    cam_data.clip_end = 5000.0
    cam_obj = bpy.data.objects.new("QA_Camera", cam_data)
    bpy.context.scene.collection.objects.link(cam_obj)
    bpy.context.scene.camera = cam_obj

    cursor_x = 0.0
    rendered_paths: list[str] = []
    placements: list[dict[str, Any]] = []

    if render_dir is not None:
        render_dir.mkdir(parents=True, exist_ok=True)

    for idx, rec in enumerate(records, start=1):
        uid = rec["id_str"]
        name = rec["name"] or uid[:8]
        safe_slug = "".join(c if c.isalnum() else "_" for c in name).strip("_").lower()
        raw_glb = PROJECT_ROOT / rec["glb_path"]
        ksr_glb = PROJECT_ROOT / rec["ksr_glb_path"]
        meta = json.loads((PROJECT_ROOT / rec["meta_path"]).read_text(encoding="utf-8"))
        wt = meta["world_transform"]

        span_x = max(float(wt["length_m"]) + 6.0, 20.0)
        span_y = max(float(wt["width_m"]) + 6.0, 18.0)
        slot_cx = cursor_x + span_x * 0.5
        pair_offset_y = span_y + 8.0

        # 1. Raw photogrammetry at (slot_cx, 0, 0)
        raw_objs = _import_glb_into(raw_glb, raw_col, f"Raw_{idx}_{safe_slug}")
        for o in raw_objs:
            o.location = (slot_cx, 0.0, 0.0)

        # 2. CGAL KSR real-color mesh side-by-side at (slot_cx, pair_offset_y, 0)
        ksr_objs = _import_glb_into(ksr_glb, ksr_col, f"KSR_{idx}_{safe_slug}")
        for o in ksr_objs:
            o.location = (slot_cx, pair_offset_y, 0.0)
            _wire_vertex_color_shader(o)

        # 3. Toggleable wireframe overlay directly on top of raw mesh at (slot_cx, 0, 0)
        wire_objs = _import_glb_into(ksr_glb, wire_col, f"Wire_{idx}_{safe_slug}")
        for o in wire_objs:
            o.location = (slot_cx, 0.0, 0.0)
            o.display_type = "WIRE"
            o.hide_render = True
            o.hide_viewport = True

        # Floating 3D text label
        red_pct = 100.0 * (1.0 - float(rec["output_tris"]) / max(float(rec["input_tris"]), 1.0))
        curve = bpy.data.curves.new(name=f"Label_{idx}", type="FONT")
        curve.body = (
            f"{idx}. {name}\n"
            f"Raw {rec['input_tris']} -> KSR {rec['output_tris']} tris (-{red_pct:.1f}%) | "
            f"{rec['output_polys']} polys"
        )
        curve.size = 2.2
        curve.align_x = "CENTER"
        lbl_obj = bpy.data.objects.new(f"Label_{idx}_{safe_slug}", curve)
        lbl_obj.location = (slot_cx, -span_y * 0.65, 0.5)
        lbl_obj.hide_render = True
        label_col.objects.link(lbl_obj)

        bpy.context.view_layer.update()
        bmin_raw, bmax_raw = _bounds_world(raw_objs)
        bmin_ksr, bmax_ksr = _bounds_world(ksr_objs)
        pair_min = Vector((min(bmin_raw.x, bmin_ksr.x), min(bmin_raw.y, bmin_ksr.y), min(bmin_raw.z, bmin_ksr.z)))
        pair_max = Vector((max(bmax_raw.x, bmax_ksr.x), max(bmax_raw.y, bmax_ksr.y), max(bmax_raw.z, bmax_ksr.z)))
        pair_center = 0.5 * (pair_min + pair_max)
        pair_diag = (pair_max - pair_min).length

        placements.append({"name": name, "id": uid, "cx": slot_cx, "pair_offset_y": pair_offset_y})

        # Render side-by-side 3/4 isometric comparison PNG (looking along -X/+Y so Raw is on left, KSR on right)
        if render_dir is not None:
            # Hide other buildings temporarily so each close-up render is razor-clean!
            all_pair = set(raw_objs) | set(ksr_objs)
            hidden_restore = []
            for o in list(raw_col.objects) + list(ksr_col.objects):
                if o not in all_pair and not o.hide_render:
                    o.hide_render = True
                    hidden_restore.append(o)

            # Side-by-side camera from +X looking toward -X (so Y=0 Raw is LEFT, Y=+pair_offset_y KSR is RIGHT)
            dist = max(pair_diag * 1.15, 25.0)
            eye = pair_center + Vector((dist * 0.85, -dist * 0.20, dist * 0.52))
            _aim_camera(cam_obj, eye, pair_center)
            bpy.context.scene.render.resolution_x = 1280
            bpy.context.scene.render.resolution_y = 720
            out_png = render_dir / f"ksr_cmp_{idx}_{safe_slug}.png"
            bpy.context.scene.render.filepath = str(out_png)
            bpy.ops.render.render(write_still=True)
            rendered_paths.append(str(out_png))

            for o in hidden_restore:
                o.hide_render = False

        cursor_x += span_x + 22.0

    # Frame overview camera across all 5 pairs with comfortable horizontal margin
    bpy.context.view_layer.update()
    all_vis = list(raw_col.objects) + list(ksr_col.objects)
    omin, omax = _bounds_world(all_vis)
    oc = 0.5 * (omin + omax)
    od = (omax - omin).length
    _aim_camera(cam_obj, oc + Vector((0.0, -od * 1.12, od * 0.62)), oc)

    if render_dir is not None:
        bpy.context.scene.render.resolution_x = 1600
        bpy.context.scene.render.resolution_y = 800
        overview_png = render_dir / "ksr_cmp_0_overview.png"
        bpy.context.scene.render.filepath = str(overview_png)
        bpy.ops.render.render(write_still=True)
        rendered_paths.insert(0, str(overview_png))

    if save_blend:
        BLEND_OUT.parent.mkdir(parents=True, exist_ok=True)
        bpy.ops.wm.save_as_mainfile(filepath=str(BLEND_OUT), compress=True)
        print(f"[KSR_CMP] Saved side-by-side blend -> {BLEND_OUT}")

    summary = {"blend": str(BLEND_OUT), "count": len(placements), "renders": rendered_paths}
    print(f"[KSR_CMP] Done: {json.dumps(summary, indent=2)}")
    return summary


def main() -> None:
    args = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    render_dir = None
    if "--render-dir" in args:
        idx = args.index("--render-dir")
        if idx + 1 < len(args):
            render_dir = Path(args[idx + 1])
    save_blend = "--no-save" not in args
    build_and_render(render_dir=render_dir, save_blend=save_blend)


if __name__ == "__main__":
    main()
