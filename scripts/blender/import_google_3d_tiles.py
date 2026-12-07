#!/usr/bin/env python3
"""
Import local-UTM aligned Google Photorealistic 3D Tiles into Blender 5.2 under a toggleable
`Reference_Google_3D` collection, grouped into spatial sub-collections matching the 8 HD
Gibraltar sub-tiles (`Google3D_hd_r3_c11` .. `Google3D_hd_r6_c12`).

Usage (headless against blend/gibraltar_24km.blend):
    blender --background blend/gibraltar_24km.blend --python scripts/import_google_3d_tiles.py

Usage (inside a live Blender 5.2 session / MCP):
    exec(open("scripts/import_google_3d_tiles.py").read(), {"__name__": "__main__"})
"""

from __future__ import annotations

import json
import sys
import time
from pathlib import Path

import bpy

_SCRIPT_DIR = str(Path(__file__).resolve().parent)
if _SCRIPT_DIR not in sys.path:
    sys.path.insert(0, _SCRIPT_DIR)
from _config import load_config

_CFG = load_config()
PROJECT_ROOT = _CFG["workspace_root"]
MANIFEST_PATH = _CFG["aligned_manifest_json"]
BLEND_PATH = _CFG["blend_dir"] / "gibraltar_24km.blend"
ROOT_COLLECTION_NAME = "Reference_Google_3D"


def find_layer_collection(layer_col: bpy.types.LayerCollection, target_name: str) -> bpy.types.LayerCollection | None:
    if layer_col.collection.name == target_name:
        return layer_col
    for child in layer_col.children:
        found = find_layer_collection(child, target_name)
        if found is not None:
            return found
    return None


def clear_collection_recursive(col: bpy.types.Collection) -> None:
    for child in list(col.children):
        clear_collection_recursive(child)
        col.children.unlink(child)
        if child.users == 0:
            bpy.data.collections.remove(child)
    for obj in list(col.objects):
        col.objects.unlink(obj)
        if obj.users == 0:
            bpy.data.objects.remove(obj, do_unlink=True)


def get_or_reset_root_collection(name: str) -> bpy.types.Collection:
    scene_root = bpy.context.scene.collection
    if name in bpy.data.collections:
        col = bpy.data.collections[name]
        clear_collection_recursive(col)
        if col.name not in scene_root.children:
            scene_root.children.link(col)
        return col
    col = bpy.data.collections.new(name)
    scene_root.children.link(col)
    return col


def import_google_3d_tiles(
    manifest_path: Path = MANIFEST_PATH,
    save_blend: bool = True,
    max_tiles: int | None = None,
    buckets_filter: set[str] | None = None,
    exclude_by_default: bool = False,
) -> dict[str, int]:
    if not manifest_path.is_file():
        raise FileNotFoundError(f"Aligned tiles manifest not found: {manifest_path}")

    t0 = time.time()
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    chunks = manifest.get("blender_chunks") or []
    use_chunks = len(chunks) > 0
    items = chunks if use_chunks else manifest.get("tiles", [])
    if buckets_filter:
        items = [t for t in items if t.get("sub_tile_bucket") in buckets_filter]
    if max_tiles is not None:
        items = items[:max_tiles]

    root_col = get_or_reset_root_collection(ROOT_COLLECTION_NAME)
    sub_cols: dict[str, bpy.types.Collection] = {}
    view_layer = bpy.context.view_layer
    orig_active_lc = view_layer.active_layer_collection

    # Group chunks/tiles by HD sub-tile bucket so we switch active LayerCollection once per bucket.
    grouped: dict[str, list[dict]] = {}
    for entry in items:
        bucket = entry.get("sub_tile_bucket", "other")
        grouped.setdefault(bucket, []).append(entry)

    imported_items = 0
    imported_objects = 0
    failed_items = 0
    kind_label = "512m merged chunks" if use_chunks else "individual tiles"

    for bucket in sorted(grouped.keys()):
        col_name = f"Google3D_{bucket}"
        sub_col = bpy.data.collections.new(col_name)
        root_col.children.link(sub_col)
        sub_cols[bucket] = sub_col

        lc = find_layer_collection(view_layer.layer_collection, col_name)
        if lc is not None:
            view_layer.active_layer_collection = lc

        bucket_items = grouped[bucket]
        print(f"[GOOGLE3D] Importing {len(bucket_items)} {kind_label} into {col_name}...")
        for idx, entry in enumerate(bucket_items, start=1):
            glb_path = Path(entry["chunk_glb_path"] if use_chunks else entry["aligned_glb_path"])
            if not glb_path.is_file():
                failed_items += 1
                continue

            item_id = entry["chunk_id"] if use_chunks else entry["tile_id"]
            before_count = len(sub_col.objects)
            try:
                bpy.ops.import_scene.gltf(filepath=str(glb_path))
                added = len(sub_col.objects) - before_count
                imported_objects += max(added, 0)
                for obj in list(sub_col.objects)[before_count:]:
                    if not obj.name.startswith("G3D_"):
                        obj.name = f"G3D_{item_id}"
                imported_items += 1
            except Exception as exc:
                failed_items += 1
                print(f"[GOOGLE3D] WARN failed to import {glb_path.name}: {exc}")

            if idx % 10 == 0 or idx == len(bucket_items):
                elapsed = time.time() - t0
                print(
                    f"[GOOGLE3D]   {col_name}: {idx}/{len(bucket_items)} "
                    f"(total={imported_items}/{len(items)}, {elapsed:.1f}s)"
                )

    view_layer.active_layer_collection = orig_active_lc

    if exclude_by_default:
        root_lc = find_layer_collection(view_layer.layer_collection, ROOT_COLLECTION_NAME)
        if root_lc is not None:
            for child_lc in root_lc.children:
                child_lc.exclude = True

    # Purge orphaned meshes/materials/images from any previous Reference_Google_3D import.
    for db in (bpy.data.meshes, bpy.data.materials, bpy.data.images):
        for item in list(db):
            if item.users == 0:
                db.remove(item)

    if save_blend:
        bpy.ops.wm.save_as_mainfile(filepath=str(BLEND_PATH), compress=True)
        print(f"[GOOGLE3D] Saved updated blend -> {BLEND_PATH}")

    elapsed = time.time() - t0
    stats = {
        "mode": kind_label,
        "imported_items": imported_items,
        "imported_objects": imported_objects,
        "failed_items": failed_items,
        "sub_collections": len(sub_cols),
        "total_materials": len(bpy.data.materials),
        "total_images": len(bpy.data.images),
        "elapsed_s": int(round(elapsed)),
    }
    print(f"[GOOGLE3D] Done: {stats}")
    return stats


def main() -> None:
    save_blend = "--no-save" not in sys.argv
    exclude_by_default = "--exclude-by-default" in sys.argv
    import_google_3d_tiles(save_blend=save_blend, exclude_by_default=exclude_by_default)


if __name__ == "__main__":
    main()
