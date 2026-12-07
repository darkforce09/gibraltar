#!/usr/bin/env python3
"""
Stage 3 Visual Verification & Enterable Interior Cutaway Renderer (Blender 5.2 EEVEE).

Builds `blend/stage3_benchmark_5.blend` arranging all 5 Gibraltar benchmark buildings in a crisp
3-row architectural progression along +X:
  - `Row_1_Raw_Photogrammetry` (Y = 0)        : Raw cropped `bldg_<uuid>.glb`
  - `Row_2_Stage2_CGAL_KSR`    (Y = +s)       : Stage 2 watertight CGAL 6.2 KSR real-color shell
  - `Row_3_Stage3_Facades`     (Y = +2*s)     : Stage 3 hole-punched & 3D stamped building

Also renders:
  - `stage3_cmp_0_overview.png`               : Full 5-building 3-stage progression strip
  - `stage3_cmp_1..5_<name>.png`              : 3-way side-by-side per building (Raw | KSR | Stage 3)
  - `stage3_closeup_prior_park.png`           : Close-up facade shot of recessed windows & shutters
  - `stage3_cutaway_<name>.png`               : Roof-off architectural cutaway of `--interior-mode shell`
                                                showing floor slabs, stairwell cutouts, inner walls,
                                                through-punched openings, and swung-open `door_N` nodes!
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
BLEND_OUT = _CFG["blend_dir"] / "stage3_benchmark_5.blend"

BENCHMARK_IDS = [
    "cb7e8b0c-2698-4014-914f-4353e0af224a",  # Europa Mews
    "8c2a105e-78a2-4b7a-8427-faa6476181cc",  # Gibraltar Parliament
    "e47b2d4e-2804-41ed-b1b5-1771292f72e3",  # Ark Royal House
    "52b1fff5-6c67-4196-9e5f-f5bc299d2e22",  # Prior Park School
    "ac0e9a10-8e58-4169-ab56-c685d5ca7a93",  # Cathedral of the Holy Trinity
]


def _load_records() -> list[dict[str, Any]]:
    con = sqlite3.connect(str(WORLD_DB_PATH))
    con.row_factory = sqlite3.Row
    rows = []
    try:
        for uid in BENCHMARK_IDS:
            r = con.execute(
                """
                SELECT e.id_str, e.name, e.area_m2,
                       x.glb_path AS raw_glb_path, x.meta_path,
                       k.ksr_glb_path, k.output_tris AS ksr_tris,
                       f.facade_glb_path, f.facade_json_path,
                       f.windows_stamped, f.arches_stamped, f.doors_stamped,
                       f.shutters_stamped, f.stairs_stepped, f.output_tris AS facade_tris
                FROM entities e
                JOIN building_extractions x ON x.entity_id = e.entity_id
                JOIN building_reconstructions k ON k.entity_id = e.entity_id
                JOIN building_facades f ON f.entity_id = e.entity_id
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
        # Keep door_N names recognizable when present
        if not obj.name.startswith("door_"):
            obj.name = f"{name_prefix}_{idx}" if len(added) > 1 else name_prefix
        if obj.type == "MESH":
            meshes.append(obj)
    return meshes


def _wire_vertex_color_shader(obj: bpy.types.Object) -> None:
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

    # Warm Mediterranean key sun casting crisp shadows inside recessed window reveals
    sun_data = bpy.data.lights.new("Sun_Gibraltar", type="SUN")
    sun_data.energy = 2.0
    sun_data.color = (1.0, 0.96, 0.89)
    sun_data.angle = math.radians(1.2)
    sun_obj = bpy.data.objects.new("Sun_Gibraltar", sun_data)
    sun_obj.rotation_euler = (math.radians(52.0), math.radians(14.0), math.radians(-38.0))
    scene.collection.objects.link(sun_obj)

    fill_data = bpy.data.lights.new("Sun_Fill", type="SUN")
    fill_data.energy = 0.65
    fill_data.color = (0.82, 0.90, 1.0)
    fill_obj = bpy.data.objects.new("Sun_Fill", fill_data)
    fill_obj.rotation_euler = (math.radians(56.0), 0.0, math.radians(142.0))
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


def _render_shell_cutaway(
    shell_glb: Path,
    out_png: Path,
    label: str,
) -> dict[str, Any]:
    """Renders a roof-off architectural cutaway of an `InteriorMode::Shell` GLB."""
    bpy.ops.wm.read_factory_settings(use_empty=True)
    _setup_lighting_and_world()
    col = _get_or_create_col("Shell_Cutaway")
    objs = _import_glb_into(shell_glb, col, f"Shell_{label}")

    door_count = 0
    for obj in objs:
        _wire_vertex_color_shader(obj)
        # Swing any hinged `door_N` nodes open by 55 deg to demonstrate live Arma 3 pivot axes!
        if obj.name.startswith("door_"):
            obj.rotation_mode = "XYZ"
            obj.rotation_euler.z += math.radians(55.0)
            door_count += 1
            continue

        # Strip roof materials so the interior floor slabs, stairwell cutouts, and inner wall
        # linings are completely visible in an architectural dollhouse cutaway!
        roof_mat_indices = {
            idx
            for idx, m in enumerate(obj.data.materials)
            if m and ("RoofPitched" in m.name or "RoofFlat" in m.name)
        }
        if roof_mat_indices:
            import bmesh

            bm = bmesh.new()
            bm.from_mesh(obj.data)
            del_faces = [f for f in bm.faces if f.material_index in roof_mat_indices]
            if del_faces:
                bmesh.ops.delete(bm, geom=del_faces, context="FACES")
                bm.to_mesh(obj.data)
                obj.data.update()
            bm.free()

    bpy.context.view_layer.update()
    bmin, bmax = _bounds_world(objs)
    center = 0.5 * (bmin + bmax)
    diag = (bmax - bmin).length

    cam_data = bpy.data.cameras.new("Cutaway_Cam")
    cam_data.lens = 38.0
    cam_data.clip_end = 5000.0
    cam_obj = bpy.data.objects.new("Cutaway_Cam", cam_data)
    bpy.context.scene.collection.objects.link(cam_obj)
    bpy.context.scene.camera = cam_obj

    # Steep isometric architectural dollhouse view from above-front
    eye = center + Vector((diag * 0.62, -diag * 0.68, diag * 0.68))
    _aim_camera(cam_obj, eye, center)
    bpy.context.scene.render.resolution_x = 1440
    bpy.context.scene.render.resolution_y = 900
    bpy.context.scene.render.filepath = str(out_png)
    bpy.ops.render.render(write_still=True)
    return {"label": label, "png": str(out_png), "swung_doors": door_count}


def build_and_render(
    render_dir: Path | None = None,
    shell_cutaways: list[tuple[str, Path]] | None = None,
    save_blend: bool = True,
) -> dict[str, Any]:
    records = _load_records()
    if not records:
        raise RuntimeError("No Stage 3 facade benchmark records found in gibraltar_world.db")

    bpy.ops.wm.read_factory_settings(use_empty=True)
    _setup_lighting_and_world()

    raw_col = _get_or_create_col("Row_1_Raw_Photogrammetry")
    ksr_col = _get_or_create_col("Row_2_Stage2_CGAL_KSR")
    fac_col = _get_or_create_col("Row_3_Stage3_Facades")

    cam_data = bpy.data.cameras.new("QA_Camera")
    cam_data.lens = 42.0
    cam_data.clip_end = 5000.0
    cam_obj = bpy.data.objects.new("QA_Camera", cam_data)
    bpy.context.scene.collection.objects.link(cam_obj)
    bpy.context.scene.camera = cam_obj

    cursor_x = 0.0
    rendered_paths: list[str] = []

    if render_dir is not None:
        render_dir.mkdir(parents=True, exist_ok=True)

    prior_park_fac_objs: list[bpy.types.Object] = []

    for idx, rec in enumerate(records, start=1):
        uid = rec["id_str"]
        name = rec["name"] or uid[:8]
        safe_slug = "".join(c if c.isalnum() else "_" for c in name).strip("_").lower()
        raw_glb = PROJECT_ROOT / rec["raw_glb_path"]
        ksr_glb = PROJECT_ROOT / rec["ksr_glb_path"]
        fac_glb = PROJECT_ROOT / rec["facade_glb_path"]
        meta = json.loads((PROJECT_ROOT / rec["meta_path"]).read_text(encoding="utf-8"))
        wt = meta["world_transform"]

        span_x = max(float(wt["length_m"]) + 6.0, 20.0)
        span_y = max(float(wt["width_m"]) + 6.0, 18.0)
        slot_cx = cursor_x + span_x * 0.5
        step_y = span_y + 7.5

        raw_objs = _import_glb_into(raw_glb, raw_col, f"Raw_{idx}_{safe_slug}")
        for o in raw_objs:
            o.location = (slot_cx, 0.0, 0.0)

        ksr_objs = _import_glb_into(ksr_glb, ksr_col, f"KSR_{idx}_{safe_slug}")
        for o in ksr_objs:
            o.location = (slot_cx, step_y, 0.0)
            _wire_vertex_color_shader(o)

        fac_objs = _import_glb_into(fac_glb, fac_col, f"Stage3_{idx}_{safe_slug}")
        for o in fac_objs:
            if o.parent is None:
                o.location = (slot_cx, step_y * 2.0, 0.0)
            _wire_vertex_color_shader(o)

        if uid.startswith("52b1fff5"):
            prior_park_fac_objs = fac_objs

        bpy.context.view_layer.update()
        all_trio = raw_objs + ksr_objs + fac_objs
        tmin, tmax = _bounds_world(all_trio)
        tcenter = 0.5 * (tmin + tmax)
        tdiag = (tmax - tmin).length

        if render_dir is not None:
            trio_set = set(all_trio)
            hidden_restore = []
            for o in list(raw_col.objects) + list(ksr_col.objects) + list(fac_col.objects):
                if o not in trio_set and not o.hide_render:
                    o.hide_render = True
                    hidden_restore.append(o)

            # Side-by-side camera looking from +X so Raw=Left, Stage2 KSR=Center, Stage3 Facades=Right!
            # Generous pull-back so all 3 stages sit cleanly inside frame with comfortable margins.
            dist = max(tdiag * 1.18, 34.0)
            if uid.startswith("52b1fff5") or uid.startswith("ac0e9a10"):
                eye = tcenter + Vector((dist * 0.82, -dist * 0.28, dist * 0.38))
            else:
                eye = tcenter + Vector((dist * 0.84, -dist * 0.18, dist * 0.44))
            _aim_camera(cam_obj, eye, tcenter)
            bpy.context.scene.render.resolution_x = 1600
            bpy.context.scene.render.resolution_y = 760
            out_png = render_dir / f"stage3_cmp_{idx}_{safe_slug}.png"
            bpy.context.scene.render.filepath = str(out_png)
            bpy.ops.render.render(write_still=True)
            rendered_paths.append(str(out_png))

            # Extra hero close-up of Stage 3 Prior Park School facade showing 3D window depth & maroon shutters!
            if uid.startswith("52b1fff5"):
                for o in raw_objs + ksr_objs:
                    o.hide_render = True
                fmin, fmax = _bounds_world(fac_objs)
                fc = 0.5 * (fmin + fmax)
                fd = (fmax - fmin).length
                # View both front chapels & back 54 m colonial classroom facade cleanly
                _aim_camera(cam_obj, fc + Vector((-fd * 0.48, fd * 0.55, fd * 0.24)), fc)
                bpy.context.scene.render.resolution_x = 1440
                bpy.context.scene.render.resolution_y = 820
                cu_png = render_dir / "stage3_closeup_prior_park_rear_facade.png"
                bpy.context.scene.render.filepath = str(cu_png)
                bpy.ops.render.render(write_still=True)
                rendered_paths.append(str(cu_png))
                for o in raw_objs + ksr_objs:
                    o.hide_render = False

            for o in hidden_restore:
                o.hide_render = False

        cursor_x += span_x + 22.0

    # Overview strip across all 5 buildings x 3 stages
    bpy.context.view_layer.update()
    all_vis = list(raw_col.objects) + list(ksr_col.objects) + list(fac_col.objects)
    omin, omax = _bounds_world(all_vis)
    oc = 0.5 * (omin + omax)
    od = (omax - omin).length
    _aim_camera(cam_obj, oc + Vector((0.0, -od * 1.15, od * 0.65)), oc)

    if render_dir is not None:
        bpy.context.scene.render.resolution_x = 1600
        bpy.context.scene.render.resolution_y = 840
        overview_png = render_dir / "stage3_cmp_0_overview.png"
        bpy.context.scene.render.filepath = str(overview_png)
        bpy.ops.render.render(write_still=True)
        rendered_paths.insert(0, str(overview_png))

    if save_blend:
        BLEND_OUT.parent.mkdir(parents=True, exist_ok=True)
        bpy.ops.wm.save_as_mainfile(filepath=str(BLEND_OUT), compress=True)
        print(f"[STAGE3_CMP] Saved 3-way comparison blend -> {BLEND_OUT}")

    cutaway_results = []
    if render_dir is not None and shell_cutaways:
        for lbl, spath in shell_cutaways:
            if spath.is_file():
                out_c = render_dir / f"stage3_cutaway_{lbl}.png"
                res = _render_shell_cutaway(spath, out_c, lbl)
                cutaway_results.append(res)
                rendered_paths.append(str(out_c))

    summary = {
        "blend": str(BLEND_OUT),
        "count": len(records),
        "renders": rendered_paths,
        "cutaways": cutaway_results,
    }
    print(f"[STAGE3_CMP] Done: {json.dumps(summary, indent=2)}")
    return summary


def main() -> None:
    args = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    render_dir = None
    shell_cutaways: list[tuple[str, Path]] = []
    i = 0
    while i < len(args):
        if args[i] == "--render-dir" and i + 1 < len(args):
            render_dir = Path(args[i + 1])
            i += 2
        elif args[i] == "--shell-cutaway" and i + 1 < len(args):
            # Format: label=path/to/shell.glb
            spec = args[i + 1]
            if "=" in spec:
                lbl, p = spec.split("=", 1)
                shell_cutaways.append((lbl, Path(p)))
            i += 2
        else:
            i += 1
    build_and_render(render_dir=render_dir, shell_cutaways=shell_cutaways)


if __name__ == "__main__":
    main()
