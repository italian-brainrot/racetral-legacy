"""Export one Blender collection as a Racetral-compatible GLB.

Example (from the repository root):

    tools/export_blender_glb.sh assets/blender/vehicles/my_car.blend \
        --collection Body --output assets/models/vehicles/my_car.glb

The collection's objects are selected from the active asset scene and exported
with Y-up conversion, extras, and no animation/camera/light data. Other scenes,
such as a preview scene in a shared asset library, are excluded. This is
intentionally a small utility; the supplied asset build script contains the
shared-library workflow.
"""

from __future__ import annotations

import argparse
from pathlib import Path
import sys

import bpy


def main() -> None:
    args = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--collection", default="Body", help="Collection to export")
    parser.add_argument("--output", required=True, help="Destination .glb path")
    options = parser.parse_args(args)

    target = bpy.data.collections.get(options.collection)
    if target is None:
        parser.error(f"collection {options.collection!r} does not exist")
    objects = list(target.all_objects)
    if not objects:
        parser.error(f"collection {options.collection!r} has no objects")

    # A .blend may contain a separate preview scene with its own selection.
    # Clear every object, not just the active view layer, so preview geometry
    # can never leak into a collection export.
    for scene in bpy.data.scenes:
        for view_layer in scene.view_layers:
            for obj in scene.objects:
                obj.select_set(False, view_layer=view_layer)
    for obj in objects:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = objects[0]
    output = Path(options.output).resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.export_scene.gltf(
        filepath=str(output),
        export_format="GLB",
        use_selection=True,
        # Asset libraries may also contain a preview scene. Export only the
        # active asset scene so Scene(0) is the collection being requested.
        use_active_scene=True,
        export_yup=True,
        export_apply=True,
        export_animations=False,
        export_cameras=False,
        export_lights=False,
        export_extras=True,
        export_draco_mesh_compression_enable=False,
    )
    print(f"Exported {options.collection} to {output}")


if __name__ == "__main__":
    main()
