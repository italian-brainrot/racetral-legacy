"""Build Racetral's editable Blender sources and runtime glTF assets.

Run through tools/build_blender_assets.sh, or directly with Blender:

    blender -b --factory-startup --python-use-system-env \
        --python tools/blender/build_assets.py -- /path/to/racetral

The modelling convention is Blender Z-up and -Y forward.  The glTF exporter
converts that to glTF Y-up; Bevy's glTF scene conversion then makes -Z forward.
All dimensions are metres. The shared wheel is a unit wheel (radius 1, width
1) so one asset can be scaled to different vehicles without editing its mesh.
Static rocks live in shared/rocks.blend and are exported as separate GLB scenes.
"""

from __future__ import annotations

import math
import os
import random
import shutil
from pathlib import Path
import sys

import bpy
from mathutils import Matrix, Vector


TAU = math.tau
ROOT = Path.cwd()
if "--" in sys.argv:
    args = sys.argv[sys.argv.index("--") + 1 :]
    if args:
        ROOT = Path(args[0]).resolve()
ASSETS = ROOT / "assets"
BLENDER = ASSETS / "blender"
MODELS = ASSETS / "models"
PREVIEWS = ASSETS / "previews"
RENDERS = ROOT / "docs" / "renders"
for directory in (
    BLENDER / "shared",
    BLENDER / "vehicles",
    MODELS / "shared" / "fixtures",
    MODELS / "shared" / "suspension",
    MODELS / "shared" / "rocks",
    MODELS / "vehicles",
    PREVIEWS / "vehicles",
    RENDERS,
):
    directory.mkdir(parents=True, exist_ok=True)

bpy.context.preferences.filepaths.save_version = 0


def fresh_scene() -> None:
    # Keep material datablocks alive across source builds. Removing
    # objects/collections instead of reading factory settings
    # also makes repeated builds in one Blender process deterministic.
    for obj in list(bpy.data.objects):
        bpy.data.objects.remove(obj, do_unlink=True)
    for old_collection in list(bpy.data.collections):
        bpy.data.collections.remove(old_collection)
    for blocks in (bpy.data.meshes, bpy.data.curves, bpy.data.cameras, bpy.data.lights):
        for block in list(blocks):
            if block.users == 0:
                blocks.remove(block)
    bpy.context.preferences.filepaths.save_version = 0
    scene = bpy.context.scene
    scene.unit_settings.system = "METRIC"
    scene.unit_settings.scale_length = 1.0
    scene.render.fps = 60


def collection(name: str):
    result = bpy.data.collections.new(name)
    bpy.context.scene.collection.children.link(result)
    return result


def move_to_collection(obj, target) -> None:
    for old in list(obj.users_collection):
        old.objects.unlink(obj)
    target.objects.link(obj)


def empty(name: str, target, location=(0.0, 0.0, 0.0)):
    obj = bpy.data.objects.new(name, None)
    target.objects.link(obj)
    obj.empty_display_type = "PLAIN_AXES"
    obj.empty_display_size = 0.25
    obj.location = location
    return obj


def linear_channel(value: float) -> float:
    return value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4


def rgba(hex_color: str, alpha: float = 1.0):
    value = hex_color.lstrip("#")
    channels = [int(value[index : index + 2], 16) / 255.0 for index in (0, 2, 4)]
    return tuple(linear_channel(channel) for channel in channels) + (alpha,)


def material(
    name: str,
    color: str,
    *,
    roughness: float = 0.72,
    metallic: float = 0.0,
    alpha: float = 1.0,
    emission: str | None = None,
    emission_strength: float = 0.0,
):
    result = bpy.data.materials.new(name)
    result.use_nodes = True
    result.diffuse_color = rgba(color, alpha)
    shader = result.node_tree.nodes.get("Principled BSDF")
    shader.inputs["Base Color"].default_value = rgba(color, alpha)
    shader.inputs["Roughness"].default_value = roughness
    shader.inputs["Metallic"].default_value = metallic
    shader.inputs["Alpha"].default_value = alpha
    if emission:
        shader.inputs["Emission Color"].default_value = rgba(emission)
        shader.inputs["Emission Strength"].default_value = emission_strength
    if alpha < 1.0:
        # Blender 4.x and 5.x use different names for this setting.  The glTF
        # exporter reads the alpha socket and the render method when available.
        if hasattr(result, "blend_method"):
            result.blend_method = "BLEND"
        if hasattr(result, "surface_render_method"):
            result.surface_render_method = "DITHERED"
    return result


# These names are part of the runtime modding contract.  The game replaces
# Paint_Body and Paint_Accent with the colours in the vehicle JSON.
PAINT_BODY = material("Paint_Body", "#D99A38", roughness=0.66)
PAINT_ACCENT = material("Paint_Accent", "#26343A", roughness=0.58, metallic=0.12)
RUBBER = material("Wheel_Rubber", "#151A1C", roughness=0.96)
RIM = material("Wheel_Rim", "#59666A", roughness=0.34, metallic=0.62)
METAL = material("Metal_Dark", "#303A3D", roughness=0.42, metallic=0.68)
STEEL = material("Metal_Steel", "#879294", roughness=0.30, metallic=0.78)
GLASS = material("Glass_Smoke", "#29464F", roughness=0.18, metallic=0.08, alpha=0.48)
WHITE = material("Decal_White", "#E8E2D2", roughness=0.78)
INK = material("Decal_Ink", "#172328", roughness=0.82)
HEADLIGHT = material(
    "Lamp_Headlight",
    "#FFE2A0",
    roughness=0.24,
    emission="#FFD58A",
    emission_strength=2.2,
)
TAILLIGHT = material(
    "Lamp_Taillight",
    "#D52D20",
    roughness=0.30,
    emission="#FF2418",
    emission_strength=1.4,
)
FABRIC = material("Seat_Fabric", "#202A2D", roughness=0.94)
GROUND = material("Preview_Ground", "#777065", roughness=0.95)
# Created only when build_rocks() runs, so vehicle/shared source files do not
# acquire unused rock materials as a side effect of the asset build.
ROCK_MATERIALS = []


def assign_material(obj, mat) -> None:
    if obj.data and hasattr(obj.data, "materials"):
        obj.data.materials.append(mat)


def physics_flags(obj, *, collision: bool = True, soft_body: bool = False) -> None:
    """Export the runtime physics contract with the glTF node extras.

    Body objects are switched to soft bodies explicitly by build_vehicle();
    shared fixtures and wheels remain rigid by default.
    """
    obj["racetral_collision"] = collision
    obj["racetral_soft_body"] = soft_body


def finish(obj, target, mat, parent=None, bevel: float = 0.0):
    move_to_collection(obj, target)
    assign_material(obj, mat)
    physics_flags(obj)
    if parent is not None:
        obj.parent = parent
    if bevel > 0.0 and obj.type == "MESH":
        modifier = obj.modifiers.new("Small edge bevel", "BEVEL")
        modifier.width = bevel
        modifier.segments = 1
    return obj


def box(
    name: str,
    dimensions,
    location,
    target,
    mat,
    parent=None,
    rotation=(0.0, 0.0, 0.0),
    bevel: float = 0.0,
):
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=location)
    obj = bpy.context.object
    obj.name = name
    obj.dimensions = dimensions
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    obj.rotation_euler = rotation
    return finish(obj, target, mat, parent, bevel)


def cylinder(
    name: str,
    radius: float,
    depth: float,
    location,
    target,
    mat,
    parent=None,
    rotation=(0.0, 0.0, 0.0),
    vertices: int = 16,
    bevel: float = 0.0,
):
    bpy.ops.mesh.primitive_cylinder_add(
        vertices=vertices,
        radius=radius,
        depth=depth,
        end_fill_type="NGON",
        location=location,
    )
    obj = bpy.context.object
    obj.name = name
    obj.rotation_euler = rotation
    return finish(obj, target, mat, parent, bevel)


def torus(
    name: str,
    major_radius: float,
    minor_radius: float,
    location,
    target,
    mat,
    parent=None,
    rotation=(0.0, math.pi / 2.0, 0.0),
):
    bpy.ops.mesh.primitive_torus_add(
        major_segments=24,
        minor_segments=6,
        location=location,
        major_radius=major_radius,
        minor_radius=minor_radius,
    )
    obj = bpy.context.object
    obj.name = name
    obj.rotation_euler = rotation
    return finish(obj, target, mat, parent)


def mesh_object(name: str, vertices, faces, target, mat, parent=None, bevel: float = 0.0):
    mesh = bpy.data.meshes.new(name + "_Mesh")
    mesh.from_pydata(vertices, [], faces)
    mesh.update()
    # Consistent outward normals matter for glTF and for Bevy's lighting.
    import bmesh

    bm = bmesh.new()
    bm.from_mesh(mesh)
    bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces))
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    target.objects.link(obj)
    assign_material(obj, mat)
    physics_flags(obj)
    if parent is not None:
        obj.parent = parent
    if bevel > 0.0:
        modifier = obj.modifiers.new("Small edge bevel", "BEVEL")
        modifier.width = bevel
        modifier.segments = 1
    return obj


def wedge_hood(target, parent):
    # A broad, slightly sloping hood with a crisp low-poly silhouette.
    w = 0.72
    front, rear = -1.72, -0.58
    vertices = [
        (-w, front, 0.10),
        (w, front, 0.10),
        (w, rear, 0.10),
        (-w, rear, 0.10),
        (-w, front, 0.36),
        (w, front, 0.36),
        (w, rear, 0.50),
        (-w, rear, 0.50),
    ]
    faces = [
        (0, 3, 2, 1),
        (4, 5, 6, 7),
        (0, 1, 5, 4),
        (1, 2, 6, 5),
        (2, 3, 7, 6),
        (3, 0, 4, 7),
    ]
    return mesh_object("Hood_Angular", vertices, faces, target, PAINT_BODY, parent, 0.025)


def beam(
    name: str,
    start,
    end,
    radius: float,
    target,
    mat,
    parent=None,
    vertices: int = 8,
):
    start, end = Vector(start), Vector(end)
    direction = end - start
    obj = cylinder(
        name,
        radius,
        direction.length,
        (start + end) * 0.5,
        target,
        mat,
        vertices=vertices,
    )
    obj.rotation_mode = "QUATERNION"
    obj.rotation_quaternion = Vector((0.0, 0.0, 1.0)).rotation_difference(direction.normalized())
    if parent is not None:
        obj.parent = parent
    return obj


def text_mesh(
    name: str,
    body: str,
    location,
    size: float,
    target,
    mat,
    parent=None,
    rotation=None,
):
    curve = bpy.data.curves.new(name + "_Font", type="FONT")
    curve.body = body
    curve.align_x = "CENTER"
    curve.align_y = "CENTER"
    curve.size = size
    curve.extrude = 0.001
    curve.resolution_u = 2
    obj = bpy.data.objects.new(name, curve)
    target.objects.link(obj)
    obj.location = location
    if rotation is not None:
        obj.rotation_euler = rotation.to_euler()
    curve.materials.append(mat)
    if parent is not None:
        obj.parent = parent
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.object.convert(target="MESH")
    result = bpy.context.object
    physics_flags(result)
    return result


def mark_collection(target, description: str) -> None:
    target.asset_mark()
    target.asset_data.description = description
    target.asset_data.author = "Racetral"
    target.asset_data.tags.new("racetral")


def deselect_all() -> None:
    # Clear selections in every scene, including optional preview scenes, so
    # use_selection=True can never export an unrelated preview object.
    for scene in bpy.data.scenes:
        for view_layer in scene.view_layers:
            for obj in scene.objects:
                obj.select_set(False, view_layer=view_layer)


def select_collection(target) -> None:
    deselect_all()
    objects = list(target.all_objects)
    for obj in objects:
        obj.select_set(True)
    if objects:
        bpy.context.view_layer.objects.active = objects[0]


def export_collection(target, path: Path) -> None:
    select_collection(target)
    bpy.ops.export_scene.gltf(
        filepath=str(path),
        export_format="GLB",
        use_selection=True,
        # Keep optional preview scenes out of the runtime glTF scene list.
        use_active_scene=True,
        export_yup=True,
        export_apply=True,
        export_animations=False,
        export_cameras=False,
        export_lights=False,
        export_extras=True,
        export_draco_mesh_compression_enable=False,
    )
    print(f"EXPORTED {path.relative_to(ROOT)}")


def save_blend(path: Path) -> None:
    # Save once to establish the file path, then make linked-library paths
    # relative and save again.  This avoids Blender's unsaved-file warning on
    # the first shared library while keeping the .blend files portable.
    bpy.ops.wm.save_as_mainfile(filepath=str(path))
    bpy.ops.file.make_paths_relative()
    bpy.ops.wm.save_as_mainfile(filepath=str(path))
    print(f"SAVED {path.relative_to(ROOT)}")


def make_wheel(
    target,
    prefix: str = "OffroadWheel",
    *,
    root_scale=(1.0, 1.0, 1.0),
    root_rotation=(0.0, 0.0, 0.0),
):
    """Make a unit off-road wheel with its axle on local X.

    The tread reaches radius 1 and the complete tread width is one unit.  A
    spare can reuse exactly the same construction with a transformed root.
    """
    root = empty(prefix + "_Root", target)
    root.scale = root_scale
    root.rotation_euler = root_rotation
    root["asset_type"] = "wheel"
    root["canonical_radius"] = 1.0
    root["canonical_width"] = 1.0
    root["axle_axis"] = "X"

    cylinder(
        prefix + "_TireCarcass",
        0.91,
        0.88,
        (0.0, 0.0, 0.0),
        target,
        RUBBER,
        root,
        rotation=(0.0, math.pi / 2.0, 0.0),
        vertices=24,
    )
    for side in (-1.0, 1.0):
        torus(
            prefix + ("_Sidewall_L" if side < 0 else "_Sidewall_R"),
            0.77,
            0.14,
            (side * 0.44, 0.0, 0.0),
            target,
            RUBBER,
            root,
        )
    # Individual tread blocks give the tire a readable silhouette without a
    # normal map or a high-poly tire.  The outer radius is exactly one unit.
    for index in range(20):
        angle = TAU * index / 20.0
        box(
            f"{prefix}_Tread_{index:02d}",
            (1.0, 0.12, 0.22),
            (0.0, 0.94 * math.cos(angle), 0.94 * math.sin(angle)),
            target,
            RUBBER,
            root,
            rotation=(angle, 0.0, 0.0),
            bevel=0.012,
        )
    cylinder(
        prefix + "_Rim",
        0.56,
        0.90,
        (0.0, 0.0, 0.0),
        target,
        RIM,
        root,
        rotation=(0.0, math.pi / 2.0, 0.0),
        vertices=16,
    )
    for side in (-1.0, 1.0):
        torus(
            prefix + ("_RimLip_L" if side < 0 else "_RimLip_R"),
            0.51,
            0.045,
            (side * 0.46, 0.0, 0.0),
            target,
            STEEL,
            root,
        )
        for index in range(6):
            angle = TAU * index / 6.0
            box(
                f"{prefix}_Spoke_{'L' if side < 0 else 'R'}_{index}",
                (0.055, 0.40, 0.075),
                (side * 0.475, 0.30 * math.cos(angle), 0.30 * math.sin(angle)),
                target,
                PAINT_ACCENT,
                root,
                rotation=(angle, 0.0, 0.0),
                bevel=0.008,
            )
        cylinder(
            prefix + ("_HubCap_L" if side < 0 else "_HubCap_R"),
            0.11,
            0.025,
            (side * 0.515, 0.0, 0.0),
            target,
            PAINT_ACCENT,
            root,
            rotation=(0.0, math.pi / 2.0, 0.0),
            vertices=12,
        )
    cylinder(
        prefix + "_Hub",
        0.18,
        1.02,
        (0.0, 0.0, 0.0),
        target,
        METAL,
        root,
        rotation=(0.0, math.pi / 2.0, 0.0),
        vertices=12,
    )
    return root


def make_roll_cage(target):
    root = empty("RollCage_Root", target)
    root["asset_type"] = "fixture"
    root["fixture"] = "roll_cage"
    # Local origin is the centre of the cage's lower frame.  The vehicle
    # places it at Blender Z=0.25.
    front_lower = [(-0.70, -0.55, 0.0), (0.70, -0.55, 0.0)]
    front_upper = [(-0.66, -0.42, 0.88), (0.66, -0.42, 0.88)]
    rear_lower = [(-0.70, 0.85, 0.0), (0.70, 0.85, 0.0)]
    rear_upper = [(-0.66, 0.85, 0.93), (0.66, 0.85, 0.93)]
    for index in range(2):
        beam(f"Cage_FrontUpright_{index}", front_lower[index], front_upper[index], 0.045, target, PAINT_ACCENT, root)
        beam(f"Cage_RearUpright_{index}", rear_lower[index], rear_upper[index], 0.045, target, PAINT_ACCENT, root)
        beam(f"Cage_SideLower_{index}", front_lower[index], rear_lower[index], 0.045, target, PAINT_ACCENT, root)
        beam(f"Cage_SideUpper_{index}", front_upper[index], rear_upper[index], 0.045, target, PAINT_ACCENT, root)
        beam(f"Cage_RearBrace_{index}", rear_lower[index], front_upper[index], 0.035, target, METAL, root)
    for pair in ((front_lower, front_upper), (rear_lower, rear_upper)):
        lower, upper = pair
        beam("Cage_LowerCross", lower[0], lower[1], 0.045, target, PAINT_ACCENT, root)
        beam("Cage_UpperCross", upper[0], upper[1], 0.045, target, PAINT_ACCENT, root)
    beam("Cage_FrontHeader", front_upper[0], front_upper[1], 0.05, target, PAINT_ACCENT, root)
    beam("Cage_RearHeader", rear_upper[0], rear_upper[1], 0.05, target, PAINT_ACCENT, root)
    beam("Cage_RoofCross", (-0.66, 0.20, 0.91), (0.66, 0.20, 0.91), 0.04, target, METAL, root)
    return root


def make_light_bar(target):
    root = empty("LightBar_Root", target)
    root["asset_type"] = "fixture"
    root["fixture"] = "light_bar"
    beam("LightBar_Bar", (-0.56, 0.0, 0.0), (0.56, 0.0, 0.0), 0.035, target, METAL, root)
    for index, x in enumerate((-0.42, -0.14, 0.14, 0.42)):
        cylinder(
            f"LightBar_Housing_{index}",
            0.105,
            0.12,
            (x, -0.015, 0.10),
            target,
            METAL,
            root,
            rotation=(math.pi / 2.0, 0.0, 0.0),
            vertices=12,
        )
        cylinder(
            f"LightBar_Lens_{index}",
            0.078,
            0.025,
            (x, -0.085, 0.10),
            target,
            HEADLIGHT,
            root,
            rotation=(math.pi / 2.0, 0.0, 0.0),
            vertices=12,
        )
    return root


def make_seat(target):
    root = empty("Seat_Root", target)
    root["asset_type"] = "fixture"
    root["fixture"] = "seat"
    box("Seat_Bottom", (0.46, 0.48, 0.12), (0.0, 0.0, 0.10), target, FABRIC, root, bevel=0.035)
    box(
        "Seat_Back",
        (0.46, 0.12, 0.55),
        (0.0, 0.20, 0.38),
        target,
        FABRIC,
        root,
        rotation=(-0.12, 0.0, 0.0),
        bevel=0.035,
    )
    box("Seat_Headrest", (0.30, 0.12, 0.18), (0.0, 0.23, 0.72), target, PAINT_ACCENT, root, bevel=0.025)
    box("Seat_Frame", (0.34, 0.34, 0.06), (0.0, 0.0, 0.025), target, METAL, root, bevel=0.01)
    return root


def suspension_visual_flags(target):
    """Suspension GLBs are articulated visuals, not chassis soft bodies.

    The tire cylinder and prismatic joints are the physical suspension contract;
    marking these parts non-solid also prevents accidental duplicate colliders
    if a modder reuses one as a fixture.
    """
    for obj in target.all_objects:
        if obj.type == "MESH":
            physics_flags(obj, collision=False, soft_body=False)


def make_suspension_hub(target):
    """Unit hub carrier: axle X, radius/width 1 like the shared tire."""
    root = empty("SuspensionHub_Root", target)
    root["asset_type"] = "suspension_hub"
    root["axle_axis"] = "X"
    root["canonical_radius"] = 1.0
    root["canonical_width"] = 1.0
    cylinder("Hub_Carrier", 0.22, 1.04, (0.0, 0.0, 0.0), target, METAL, root,
             rotation=(0.0, math.pi / 2.0, 0.0), vertices=12)
    cylinder("Brake_Disc", 0.58, 0.065, (-0.16, 0.0, 0.0), target, STEEL, root,
             rotation=(0.0, math.pi / 2.0, 0.0), vertices=24)
    box("Hub_Upright", (0.22, 0.30, 0.92), (0.0, 0.20, 0.08), target, METAL, root, bevel=0.035)
    for z in (-0.40, 0.40):
        cylinder(f"Ball_Joint_{z}", 0.105, 0.28, (0.0, 0.20, z), target, STEEL, root,
                 rotation=(0.0, math.pi / 2.0, 0.0), vertices=10)
    box("Brake_Caliper", (0.18, 0.20, 0.30), (0.02, -0.48, 0.10), target,
        PAINT_ACCENT, root, bevel=0.025)
    cylinder("Hub_Cap", 0.13, 0.045, (0.54, 0.0, 0.0), target, PAINT_ACCENT, root,
             rotation=(0.0, math.pi / 2.0, 0.0), vertices=12)
    suspension_visual_flags(target)
    return root


def make_suspension_link(target):
    """Unit low-poly wishbone rod along X, length 1 metre."""
    root = empty("SuspensionLink_Root", target)
    root["asset_type"] = "suspension_link"
    root["axis"] = "X"
    root["canonical_length"] = 1.0
    cylinder("Wishbone_Rod", 0.055, 1.0, (0.0, 0.0, 0.0), target, METAL, root,
             rotation=(0.0, math.pi / 2.0, 0.0), vertices=8)
    for x in (-0.46, 0.46):
        cylinder(f"Rod_End_{x}", 0.085, 0.12, (x, 0.0, 0.0), target, STEEL, root,
                 rotation=(0.0, math.pi / 2.0, 0.0), vertices=8)
    suspension_visual_flags(target)
    return root


def helix_tube(name, target, mat, parent, *, turns=6, steps=72, radius=0.085, wire=0.012):
    """Make a low-poly tubular helical spring around the local X axis."""
    points = []
    for index in range(steps + 1):
        t = index / steps
        angle = TAU * turns * t
        points.append(Vector((-0.42 + 0.84 * t,
                              radius * math.cos(angle),
                              radius * math.sin(angle))))
    sides = 6
    vertices = []
    for index, point in enumerate(points):
        tangent = (points[min(index + 1, steps)] - points[max(index - 1, 0)]).normalized()
        radial = Vector((0.0, point.y, point.z)).normalized()
        binormal = tangent.cross(radial).normalized()
        for side in range(sides):
            angle = TAU * side / sides
            offset = radial * math.cos(angle) + binormal * math.sin(angle)
            vertices.append(tuple(point + offset * wire))
    faces = []
    for index in range(steps):
        for side in range(sides):
            a = index * sides + side
            b = index * sides + (side + 1) % sides
            c = (index + 1) * sides + (side + 1) % sides
            d = (index + 1) * sides + side
            faces.append((a, b, c, d))
    faces.append(tuple(reversed(range(sides))))
    faces.append(tuple(steps * sides + side for side in range(sides)))
    return mesh_object(name, vertices, faces, target, mat, parent)


def make_coilover(target):
    """Unit coilover along X with a real modeled spring and damper body."""
    root = empty("Coilover_Root", target)
    root["asset_type"] = "suspension_coilover"
    root["axis"] = "X"
    root["canonical_length"] = 1.0
    cylinder("Damper_Shaft", 0.022, 1.0, (0.0, 0.0, 0.0), target, STEEL, root,
             rotation=(0.0, math.pi / 2.0, 0.0), vertices=10)
    cylinder("Damper_Body", 0.047, 0.66, (-0.08, 0.0, 0.0), target, METAL, root,
             rotation=(0.0, math.pi / 2.0, 0.0), vertices=12)
    helix_tube("Coil_Spring", target, PAINT_ACCENT, root)
    for x in (-0.50, 0.50):
        cylinder(f"Coilover_Eye_{x}", 0.10, 0.10, (x, 0.0, 0.0), target, METAL, root,
                 rotation=(0.0, math.pi / 2.0, 0.0), vertices=10)
    suspension_visual_flags(target)
    return root


def make_axle(target):
    """Unit rear half-shaft with low-poly CV joints and rubber boots."""
    root = empty("Axle_Root", target)
    root["asset_type"] = "suspension_axle"
    root["axis"] = "X"
    root["canonical_length"] = 1.0
    cylinder("Axle_Shaft", 0.040, 1.0, (0.0, 0.0, 0.0), target, STEEL, root,
             rotation=(0.0, math.pi / 2.0, 0.0), vertices=10)
    cylinder("Axle_Core", 0.065, 0.62, (0.0, 0.0, 0.0), target, METAL, root,
             rotation=(0.0, math.pi / 2.0, 0.0), vertices=10)
    for x in (-0.43, 0.43):
        cylinder(f"CV_Joint_{x}", 0.11, 0.16, (x, 0.0, 0.0), target, METAL, root,
                 rotation=(0.0, math.pi / 2.0, 0.0), vertices=10)
        cylinder(f"CV_Boot_{x}", 0.085, 0.18, (x * 0.72, 0.0, 0.0), target, RUBBER, root,
                 rotation=(0.0, math.pi / 2.0, 0.0), vertices=10)
    suspension_visual_flags(target)
    return root


def build_suspension_library():
    fresh_scene()
    collections = {
        "hub": collection("SuspensionHub"),
        "link": collection("SuspensionLink"),
        "coilover": collection("SuspensionCoilover"),
        "axle": collection("SuspensionAxle"),
    }
    make_suspension_hub(collections["hub"])
    make_suspension_link(collections["link"])
    make_coilover(collections["coilover"])
    make_axle(collections["axle"])
    for name, target in collections.items():
        mark_collection(target, f"Reusable articulated Racetral {name} suspension part.")
    path = BLENDER / "shared" / "suspension.blend"
    save_blend(path)
    for name, target in collections.items():
        export_collection(target, MODELS / "shared" / "suspension" / f"{name}.glb")


def build_shared_libraries() -> None:
    fresh_scene()
    wheel_collection = collection("Wheel_Offroad")
    make_wheel(wheel_collection)
    mark_collection(wheel_collection, "Unit off-road wheel; axle X, radius and width 1 metre.")
    wheel_path = BLENDER / "shared" / "offroad_wheel.blend"
    save_blend(wheel_path)
    export_collection(wheel_collection, MODELS / "shared" / "offroad_wheel.glb")

    fresh_scene()
    fixture_collections = [
        collection("RollCage"),
        collection("LightBar"),
        collection("Seat"),
    ]
    make_roll_cage(fixture_collections[0])
    make_light_bar(fixture_collections[1])
    make_seat(fixture_collections[2])
    fixture_files = {
        "RollCage": "roll_cage",
        "LightBar": "light_bar",
        "Seat": "seat",
    }
    for target in fixture_collections:
        mark_collection(target, f"Reusable Racetral fixture: {target.name}.")
    fixture_path = BLENDER / "shared" / "fixtures.blend"
    save_blend(fixture_path)
    for target in fixture_collections:
        export_collection(
            target,
            MODELS / "shared" / "fixtures" / f"{fixture_files[target.name]}.glb",
        )

    build_suspension_library()


def append_collection(library: Path, name: str):
    with bpy.data.libraries.load(str(library), link=True) as (source, destination):
        if name not in source.collections:
            raise RuntimeError(f"{name} is missing from {library}")
        destination.collections = [name]
    result = destination.collections[0]
    if result is None:
        raise RuntimeError(f"Could not append {name} from {library}")
    return result


def collection_instance(name: str, source, target, location=(0.0, 0.0, 0.0), scale=(1.0, 1.0, 1.0)):
    obj = empty(name, target, location)
    obj.instance_type = "COLLECTION"
    obj.instance_collection = source
    obj.scale = scale
    return obj


def build_vehicle() -> None:
    fresh_scene()
    # Blender refuses to append from the file that is currently open.  Give the
    # vehicle its own path before linking the shared libraries into it.
    vehicle_path = BLENDER / "vehicles" / "dune_rattler.blend"
    bpy.ops.wm.save_as_mainfile(filepath=str(vehicle_path))
    body = collection("Body")
    body_root = empty("DuneRattler_Body_Root", body)
    body_root["asset_type"] = "vehicle_body"
    body_root["forward_axis"] = "-Y"
    body_root["up_axis"] = "Z"
    body_root["units"] = "metres"
    physics_flags(body_root, collision=True, soft_body=True)

    # Ladder frame and lower tub remain visible below the body panels.
    box("Underbody", (1.18, 3.10, 0.16), (0.0, 0.0, -0.25), body, METAL, body_root, bevel=0.025)
    for side in (-1.0, 1.0):
        box(
            f"Frame_Rail_{side}",
            (0.10, 3.25, 0.12),
            (side * 0.52, 0.0, -0.28),
            body,
            METAL,
            body_root,
            bevel=0.015,
        )
    for y in (-1.35, -0.45, 0.55, 1.40):
        box(f"Frame_Crossmember_{y}", (1.15, 0.10, 0.10), (0.0, y, -0.28), body, METAL, body_root, bevel=0.01)
    box("Lower_Tub", (1.42, 2.75, 0.34), (0.0, 0.05, -0.05), body, PAINT_BODY, body_root, bevel=0.055)
    box("Cabin_Floor", (1.34, 1.35, 0.12), (0.0, 0.15, 0.15), body, METAL, body_root, bevel=0.025)
    wedge_hood(body, body_root)

    # Front fascia, grille, skid plate, and bumpers.
    box("Front_Grille", (1.12, 0.08, 0.30), (0.0, -1.79, 0.20), body, METAL, body_root, bevel=0.025)
    for index in range(5):
        box(
            f"Grille_Slat_{index}",
            (0.88, 0.025, 0.025),
            (0.0, -1.845, 0.09 + index * 0.055),
            body,
            STEEL,
            body_root,
            bevel=0.005,
        )
    box("Front_Bumper", (1.82, 0.16, 0.16), (0.0, -1.93, -0.10), body, METAL, body_root, bevel=0.035)
    box("Rear_Bumper", (1.78, 0.15, 0.15), (0.0, 1.82, -0.10), body, METAL, body_root, bevel=0.03)
    box("Front_SkidPlate", (1.10, 0.08, 0.42), (0.0, -1.77, -0.30), body, STEEL, body_root, rotation=(0.20, 0.0, 0.0), bevel=0.02)
    beam("BullBar_Left", (-0.62, -1.99, -0.10), (-0.62, -1.99, 0.43), 0.035, body, METAL, body_root)
    beam("BullBar_Right", (0.62, -1.99, -0.10), (0.62, -1.99, 0.43), 0.035, body, METAL, body_root)
    beam("BullBar_Top", (-0.62, -1.99, 0.43), (0.62, -1.99, 0.43), 0.035, body, METAL, body_root)

    # Angular side panels, open cabin, and the rear pickup bed.
    for side in (-1.0, 1.0):
        box(
            f"SidePanel_{side}",
            (0.10, 2.00, 0.55),
            (side * 0.73, 0.50, 0.20),
            body,
            PAINT_BODY,
            body_root,
            bevel=0.035,
        )
        box(
            f"DoorInset_{side}",
            (0.025, 0.88, 0.32),
            (side * 0.792, 0.20, 0.20),
            body,
            PAINT_ACCENT,
            body_root,
            bevel=0.018,
        )
        box(
            f"NumberPanel_{side}",
            (0.018, 0.88, 0.46),
            (side * 0.812, 0.38, 0.31),
            body,
            WHITE,
            body_root,
            bevel=0.012,
        )
        box(
            f"RearBedSide_{side}",
            (0.10, 1.00, 0.48),
            (side * 0.73, 1.25, 0.25),
            body,
            PAINT_BODY,
            body_root,
            bevel=0.025,
        )
        box(
            f"Fender_Front_{side}",
            (0.20, 0.86, 0.16),
            (side * 0.77, -1.32, -0.08),
            body,
            PAINT_BODY,
            body_root,
            bevel=0.025,
        )
        box(
            f"Fender_Rear_{side}",
            (0.20, 0.86, 0.16),
            (side * 0.77, 1.32, -0.08),
            body,
            PAINT_BODY,
            body_root,
            bevel=0.025,
        )
        # Small side markers and a dark rub strip tie the silhouette together.
        box(f"RubStrip_{side}", (0.025, 1.85, 0.055), (side * 0.795, 0.45, -0.04), body, METAL, body_root, bevel=0.008)
        cylinder(
            f"SideMarker_{side}",
            0.055,
            0.025,
            (side * 0.815, -0.48, 0.30),
            body,
            HEADLIGHT,
            body_root,
            rotation=(0.0, math.pi / 2.0, 0.0),
            vertices=12,
        )
    box("Bed_Floor", (1.36, 1.00, 0.10), (0.0, 1.25, 0.02), body, METAL, body_root, bevel=0.015)
    box("Tailgate", (1.48, 0.10, 0.45), (0.0, 1.75, 0.22), body, PAINT_ACCENT, body_root, bevel=0.025)
    cylinder(
        "SpareWheel_Mount",
        0.12,
        0.38,
        (0.0, 1.93, 0.35),
        body,
        METAL,
        body_root,
        rotation=(math.pi / 2.0, 0.0, 0.0),
        vertices=12,
    )
    box("SpareWheel_Bracket", (0.12, 0.18, 0.65), (0.0, 2.05, 0.35), body, METAL, body_root, bevel=0.015)
    box("Dashboard", (1.25, 0.20, 0.22), (0.0, -0.48, 0.42), body, PAINT_ACCENT, body_root, bevel=0.025)
    box("Roof_Panel", (1.40, 1.27, 0.08), (0.0, 0.20, 1.16), body, PAINT_BODY, body_root, bevel=0.035)

    # Windshield is a thin solid pane, not a solid cabin block; the cage remains
    # open.  Giving it thickness lets the same mesh produce a reliable convex
    # collider instead of relying on a hollow dynamic triangle mesh.
    windshield_vertices = [
        Vector((-0.64, -0.55, 0.43)),
        Vector((0.64, -0.55, 0.43)),
        Vector((0.64, -0.43, 1.10)),
        Vector((-0.64, -0.43, 1.10)),
    ]
    windshield_normal = Vector((0.0, -0.67, 0.12)).normalized()
    windshield_vertices = [
        vertex + windshield_normal * 0.015 for vertex in windshield_vertices
    ] + [vertex - windshield_normal * 0.015 for vertex in windshield_vertices]
    mesh_object(
        "Windshield",
        windshield_vertices,
        [
            (0, 3, 2, 1),
            (4, 5, 6, 7),
            (0, 1, 5, 4),
            (1, 2, 6, 5),
            (2, 3, 7, 6),
            (3, 0, 4, 7),
        ],
        body,
        GLASS,
        body_root,
    )

    # Lamps are geometry so they survive glTF export without custom shaders.
    for side in (-1.0, 1.0):
        for offset in (-0.10, 0.10):
            cylinder(
                f"Headlamp_{side}_{offset}",
                0.095,
                0.065,
                (side * 0.48 + offset, -1.86, 0.30),
                body,
                HEADLIGHT,
                body_root,
                rotation=(math.pi / 2.0, 0.0, 0.0),
                vertices=12,
            )
        box(
            f"Taillight_{side}",
            (0.24, 0.055, 0.16),
            (side * 0.56, 1.84, 0.20),
            body,
            TAILLIGHT,
            body_root,
            bevel=0.015,
        )

    # Racing decals are actual mesh geometry, so no external texture files are
    # needed and the low-poly look survives export.
    right_basis = Matrix(((0.0, 0.0, 1.0), (1.0, 0.0, 0.0), (0.0, 1.0, 0.0)))
    left_basis = Matrix(((0.0, 0.0, -1.0), (-1.0, 0.0, 0.0), (0.0, 1.0, 0.0)))
    for side, basis in ((1.0, right_basis), (-1.0, left_basis)):
        text_mesh(
            f"Number_{side}",
            "07",
            (side * 0.827, 0.38, 0.34),
            0.34,
            body,
            INK,
            body_root,
            basis,
        )
        text_mesh(
            f"SideLabel_{side}",
            "RACETRAL",
            (side * 0.829, 0.38, 0.12),
            0.072,
            body,
            INK,
            body_root,
            basis,
        )
    hood_basis = Matrix.Rotation(math.pi, 3, "Z")
    text_mesh("HoodNumber", "07", (0.30, -0.88, 0.515), 0.25, body, INK, body_root, hood_basis)
    text_mesh("HoodLabel", "RACETRAL", (0.30, -1.30, 0.435), 0.070, body, WHITE, body_root, hood_basis)

    # Keep the racing stripe clear of the hood number.
    box("Hood_Stripe", (0.12, 0.92, 0.018), (-0.42, -1.15, 0.465), body, PAINT_ACCENT, body_root, rotation=(0.12, 0.0, 0.0), bevel=0.005)

    # Physics metadata is part of the asset, not a vehicle-specific Rust
    # special case.  Small decals/lamps stay rigid and non-solid; structural
    # panels use the welded soft-body solver and also contribute convex collision.
    rigid_details = (
        "Number_",
        "NumberPanel_",
        "SideLabel_",
        "HoodNumber",
        "HoodLabel",
        "Hood_Stripe",
        "Grille_Slat_",
        "Headlamp_",
        "Taillight_",
        "SideMarker_",
    )
    for obj in body.all_objects:
        if obj.type != "MESH":
            continue
        if obj.name == "Windshield":
            physics_flags(obj, collision=True, soft_body=False)
            continue
        is_detail = obj.name.startswith(rigid_details)
        physics_flags(
            obj,
            collision=not is_detail,
            soft_body=not is_detail,
        )

    # Linked collection instances keep the source vehicle assembly reusable.
    fixtures_collection = collection("Fixtures")
    fixture_library = BLENDER / "shared" / "fixtures.blend"
    fixture_specs = [
        ("RollCage", (0.0, 0.0, 0.25)),
        ("LightBar", (0.0, -0.42, 1.25)),
        ("Seat_L", (-0.36, 0.15, 0.22)),
        ("Seat_R", (0.36, 0.15, 0.22)),
    ]
    for name, location in fixture_specs:
        source_name = "Seat" if name.startswith("Seat") else name
        source = append_collection(fixture_library, source_name)
        collection_instance(f"Fixture_{name}", source, fixtures_collection, location)

    # Rest-pose linked suspension assembly for the editable vehicle file and
    # modelling render. Runtime exports Body separately and instances these
    # same shared GLBs at the four moving wheel corners.
    suspension_library = BLENDER / "shared" / "suspension.blend"
    suspension_sources = {
        name: append_collection(suspension_library, collection_name)
        for name, collection_name in (
            ("hub", "SuspensionHub"),
            ("link", "SuspensionLink"),
            ("coilover", "SuspensionCoilover"),
            ("axle", "SuspensionAxle"),
        )
    }
    preview_suspension = collection("Preview_Suspension")

    def game_point(point):
        # Game (x, y, z) -> Blender (x, z, y): Blender -Y is game -Z.
        return Vector((point[0], point[2], point[1]))

    def preview_rod(name, source, start, end):
        a = game_point(start)
        b = game_point(end)
        delta = b - a
        obj = collection_instance(
            name,
            source,
            preview_suspension,
            (a + b) * 0.5,
            (delta.length, 1.0, 1.0),
        )
        obj.rotation_mode = "QUATERNION"
        obj.rotation_quaternion = Vector((1.0, 0.0, 0.0)).rotation_difference(delta.normalized())
        return obj

    half_track, half_wheelbase = 0.93, 1.325
    rest_length = 0.58
    for index, (x, z) in enumerate(
        ((-half_track, -half_wheelbase), (half_track, -half_wheelbase),
         (-half_track, half_wheelbase), (half_track, half_wheelbase))
    ):
        side = -1.0 if x < 0.0 else 1.0
        axle_direction = -1.0 if index < 2 else 1.0
        mount = Vector((x, -0.12, z))
        center = mount + Vector((0.0, -rest_length, 0.0))
        collection_instance(
            f"PreviewHub_{index}", suspension_sources["hub"], preview_suspension,
            game_point(center), (0.34, 0.43, 0.43),
        )

        def inner_mount(upper, front):
            return Vector((
                side * (half_track - 0.43),
                0.22 if upper else -0.04,
                z + (-0.24 if front else 0.24),
            ))

        def outer_mount(upper):
            return center + Vector((-side * 0.10, 0.34 if upper else 0.10, 0.0))

        for part, upper, front in (
            ("UpperFront", True, True), ("UpperRear", True, False),
            ("LowerFront", False, True), ("LowerRear", False, False),
        ):
            preview_rod(
                f"Preview_{part}_{index}", suspension_sources["link"],
                inner_mount(upper, front), outer_mount(upper),
            )
        coil_top = Vector((side * (half_track - 0.40), 0.46, z - axle_direction * 0.10))
        coil_bottom = center + Vector((-side * 0.08, 0.20, 0.0))
        preview_rod(
            f"Preview_Coilover_{index}", suspension_sources["coilover"],
            coil_top, coil_bottom,
        )
        if index >= 2:
            preview_rod(
                f"Preview_HalfShaft_{index}", suspension_sources["axle"],
                Vector((0.0, -0.12, z)), center + Vector((-side * 0.12, 0.0, 0.0)),
            )

    # Add the four driving wheels as linked preview instances too. They are
    # deliberately not part of Body: the game instances and animates the
    # shared wheel GLB separately.
    wheel_library = BLENDER / "shared" / "offroad_wheel.blend"
    wheel_source = append_collection(wheel_library, "Wheel_Offroad")
    # The spare is the same linked wheel asset as the driving wheels. Its
    # Blender transform becomes a fixture transform in the vehicle JSON.
    spare = collection_instance(
        "Fixture_SpareWheel", wheel_source, fixtures_collection,
        (0.0, 1.93, 0.35), (0.28, 0.40, 0.40),
    )
    spare.rotation_euler = (0.0, 0.0, math.pi / 2.0)
    preview_wheels = collection("Preview_Wheels")
    for index, (x, z) in enumerate(
        ((-half_track, -half_wheelbase), (half_track, -half_wheelbase),
         (-half_track, half_wheelbase), (half_track, half_wheelbase))
    ):
        collection_instance(
            f"PreviewWheel_{index}", wheel_source, preview_wheels,
            game_point((x, -0.12 - rest_length, z)), (0.34, 0.43, 0.43),
        )

    # A camera and softboxes make the .blend useful as a modelling file, not
    # just as an export container.  They are excluded from the body GLB.
    preview = collection("Preview")
    box("Preview_Ground", (200.0, 200.0, 0.05), (0.0, 0.0, -1.12), preview, GROUND)
    camera_data = bpy.data.cameras.new("Preview_Camera")
    camera = bpy.data.objects.new("Preview_Camera", camera_data)
    preview.objects.link(camera)
    camera.location = (4.2, -6.2, 2.8)
    direction = Vector((0.0, 0.0, 0.0)) - camera.location
    camera.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    camera_data.lens = 52
    bpy.context.scene.camera = camera
    for name, location, energy, size in (
        ("Key", (2.0, -4.0, 6.0), 1100.0, 5.0),
        ("Fill", (-4.0, -1.0, 3.0), 700.0, 4.0),
        ("Rim", (1.0, 4.0, 5.0), 900.0, 3.0),
    ):
        light_data = bpy.data.lights.new(name, type="AREA")
        light_data.energy = energy
        light_data.shape = "DISK"
        light_data.size = size
        light = bpy.data.objects.new(name, light_data)
        preview.objects.link(light)
        light.location = location
        light.rotation_euler = (Vector((0.0, 0.0, 0.0)) - light.location).to_track_quat("-Z", "Y").to_euler()
    world = bpy.data.worlds.new("Preview_World")
    world.use_nodes = True
    world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.12, 0.15, 0.17, 1.0)
    world.node_tree.nodes["Background"].inputs["Strength"].default_value = 0.5
    bpy.context.scene.world = world

    save_blend(vehicle_path)
    export_collection(body, MODELS / "vehicles" / "dune_rattler.glb")

    # Render a small modelling preview.  Workbench is intentionally used here:
    # it works headless on machines without a Blender GPU context and still
    # shows the material colours and silhouette.
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_WORKBENCH"
    scene.display.shading.light = "STUDIO"
    scene.display.shading.color_type = "MATERIAL"
    scene.display.shading.show_shadows = True
    scene.display.shading.show_cavity = True
    scene.display.shading.cavity_type = "BOTH"
    scene.render.resolution_x = 1000
    scene.render.resolution_y = 700
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "PNG"
    scene.render.filepath = str(RENDERS / "dune_rattler.png")
    bpy.ops.render.render(write_still=True)
    print(f"RENDERED {(RENDERS / 'dune_rattler.png').relative_to(ROOT)}")
    preview_path = PREVIEWS / "vehicles" / "dune_rattler.png"
    shutil.copyfile(RENDERS / "dune_rattler.png", preview_path)
    print(f"COPIED {preview_path.relative_to(ROOT)} to the menu previews")


def make_rock(
    name: str,
    target,
    radius_x: float,
    radius_y: float,
    height: float,
    seed: int,
    notch: int,
):
    """Make a closed, flat-based, faceted boulder at the collection origin.

    The radial rings deliberately include an inward notch.  This is useful as
    a regression asset: a convex hull would bridge that notch, while the
    runtime's static triangle-mesh collider follows the actual surface.
    """
    rng = random.Random(seed)
    segments = 11 if seed % 2 else 9
    ring_specs = (
        (0.00, 0.64),
        (0.10, 0.94),
        (0.38, 1.00),
        (0.68, 0.80),
        (0.88, 0.46),
    )
    vertices = []
    for ring_index, (z_fraction, ring_radius) in enumerate(ring_specs):
        angle_offset = (ring_index % 2) * math.pi / segments + rng.uniform(-0.045, 0.045)
        for segment in range(segments):
            angle = TAU * segment / segments + angle_offset
            radial_noise = rng.uniform(0.82, 1.14)
            if ring_index in (1, 2) and segment == notch:
                radial_noise *= 0.58
            x = radius_x * ring_radius * radial_noise * math.cos(angle)
            y = radius_y * ring_radius * radial_noise * math.sin(angle)
            z = height * z_fraction
            if ring_index > 0:
                z += rng.uniform(-0.022, 0.022) * height
            vertices.append((x, y, z))

    top = len(vertices)
    vertices.append((radius_x * 0.10, -radius_y * 0.08, height))
    faces = []
    for ring_index in range(len(ring_specs) - 1):
        for segment in range(segments):
            next_segment = (segment + 1) % segments
            a = ring_index * segments + segment
            b = ring_index * segments + next_segment
            c = (ring_index + 1) * segments + next_segment
            d = (ring_index + 1) * segments + segment
            faces.append((a, b, c, d))
    faces.append(tuple(reversed(range(segments))))
    top_ring = (len(ring_specs) - 1) * segments
    for segment in range(segments):
        faces.append((top_ring + segment, top_ring + (segment + 1) % segments, top))

    root = empty(name + "_Root", target)
    root["asset_type"] = "static_prop"
    physics_flags(root, collision=True, soft_body=False)
    obj = mesh_object(name, vertices, faces, target, ROCK_MATERIALS[0], root)
    for mat in ROCK_MATERIALS[1:]:
        assign_material(obj, mat)
    for polygon in obj.data.polygons:
        polygon.use_smooth = False
        roll = rng.random()
        polygon.material_index = (
            0 if roll < 0.24 else 1 if roll < 0.64 else 2 if roll < 0.90 else 3
        )
    obj["asset_type"] = "static_prop"
    obj["collision_shape"] = "triangle_mesh"
    return obj


def build_rocks() -> None:
    """Build the editable rock library, runtime GLBs, and a preview scene."""
    fresh_scene()
    ROCK_MATERIALS.clear()
    ROCK_MATERIALS.extend(
        [
            material("Rock_Slate", "#51493F", roughness=0.97),
            material("Rock_Warm", "#71604E", roughness=0.96),
            material("Rock_Light", "#897157", roughness=0.95),
            material("Rock_Dust", "#9A8264", roughness=0.98),
        ]
    )
    source_scene = bpy.context.scene
    source_scene.render.filepath = "//../../../docs/renders/rocks.png"
    specs = (
        ("Rock_A", "rock_a", 2.20, 1.90, 3.40, 101, 2),
        ("Rock_B", "rock_b", 1.50, 1.35, 2.40, 202, 5),
        ("Rock_C", "rock_c", 3.00, 2.60, 4.80, 303, 1),
        ("Rock_D", "rock_d", 2.00, 1.80, 3.10, 404, 6),
    )
    rock_collections = []
    for name, file_name, radius_x, radius_y, height, seed, notch in specs:
        target = collection(name)
        make_rock(name, target, radius_x, radius_y, height, seed, notch)
        mark_collection(target, f"Racetral static boulder: {file_name}. Flat base at Z=0.")
        rock_collections.append((target, file_name))

    rock_path = BLENDER / "shared" / "rocks.blend"
    save_blend(rock_path)
    for target, file_name in rock_collections:
        export_collection(target, MODELS / "shared" / "rocks" / f"{file_name}.glb")

    # Keep a separate preview scene so the asset collections remain at the
    # origin for clean exports while the .blend includes a useful preview.
    preview_scene = bpy.data.scenes.new("Rock_Preview")
    bpy.context.window.scene = preview_scene
    preview_scene.unit_settings.system = "METRIC"
    preview_scene.unit_settings.scale_length = 1.0
    preview = collection("Preview")
    box("Preview_Ground", (30.0, 30.0, 0.05), (0.0, 0.0, -0.06), preview, GROUND)
    positions = ((-3.5, -2.0, 0.0), (3.5, -2.0, 0.0), (-3.5, 3.0, 0.0), (3.5, 3.0, 0.0))
    for index, ((target, _file_name), position) in enumerate(zip(rock_collections, positions)):
        instance = collection_instance(
            f"Preview_{target.name}", target, preview, position
        )
        instance.rotation_euler = (0.0, 0.0, index * 0.37)

    camera_data = bpy.data.cameras.new("Rock_Preview_Camera")
    camera = bpy.data.objects.new("Rock_Preview_Camera", camera_data)
    preview.objects.link(camera)
    camera.location = (10.0, -14.0, 9.0)
    camera.rotation_euler = (Vector((0.0, 0.0, 1.4)) - camera.location).to_track_quat("-Z", "Y").to_euler()
    camera_data.lens = 48
    preview_scene.camera = camera
    for name, location, energy, size in (
        ("Key", (2.0, -6.0, 10.0), 1500.0, 7.0),
        ("Fill", (-6.0, -1.0, 6.0), 900.0, 6.0),
        ("Rim", (3.0, 7.0, 8.0), 1200.0, 5.0),
    ):
        light_data = bpy.data.lights.new(name, type="AREA")
        light_data.energy = energy
        light_data.shape = "DISK"
        light_data.size = size
        light = bpy.data.objects.new(name, light_data)
        preview.objects.link(light)
        light.location = location
        light.rotation_euler = (Vector((0.0, 0.0, 1.0)) - light.location).to_track_quat("-Z", "Y").to_euler()
    world = bpy.data.worlds.new("Rock_Preview_World")
    world.use_nodes = True
    world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.12, 0.15, 0.17, 1.0)
    world.node_tree.nodes["Background"].inputs["Strength"].default_value = 0.5
    preview_scene.world = world
    preview_scene.render.engine = "BLENDER_WORKBENCH"
    preview_scene.display.shading.light = "STUDIO"
    preview_scene.display.shading.color_type = "MATERIAL"
    preview_scene.display.shading.show_shadows = True
    preview_scene.display.shading.show_cavity = True
    preview_scene.display.shading.cavity_type = "BOTH"
    preview_scene.render.resolution_x = 1200
    preview_scene.render.resolution_y = 750
    preview_scene.render.resolution_percentage = 100
    preview_scene.render.image_settings.file_format = "PNG"
    # rocks.blend is three directories below the project root.
    preview_scene.render.filepath = "//../../../docs/renders/rocks.png"
    bpy.ops.render.render(write_still=True)
    print(f"RENDERED {(RENDERS / 'rocks.png').relative_to(ROOT)}")

    bpy.context.window.scene = source_scene
    deselect_all()
    save_blend(rock_path)


def main() -> None:
    print(f"Building Blender assets in {ROOT}")
    build_shared_libraries()
    build_vehicle()
    build_rocks()
    print("Blender asset build complete")


if __name__ == "__main__":
    main()
