"""Build Racetral's engine-neutral main-battle-tank scenario assets.

Run from the project root through the shared Blender launcher::

    source tools/blender_env.sh
    racetral_blender --factory-startup --python-exit-code 1 \
        --python tools/blender/build_scenario_tank.py

The source scene contains ``Body``, ``Track_Left``, and ``Track_Right``.
A separate preview scene contains the ``Preview`` collection and collection
instances of those assets.  The track assets are authored around their own
local origins; only the preview instances are moved onto the hull.

All dimensions are metres.  Blender authors Z-up with -Y forward.  The glTF
exporter converts this to Y-up, with the track length along local Z, width
along X, and height along Y.  Racetral's existing scene-root conversion then
presents glTF +Z forward as game -Z forward.  No content manifest, Rust code,
or shared asset library is changed by this script.
"""

from __future__ import annotations

import json
import math
from pathlib import Path
import struct

import bmesh
import bpy
from mathutils import Vector


ROOT = Path(__file__).resolve().parents[2]
BLEND_PATH = ROOT / "assets/blender/scenarios/tank.blend"
MODEL_DIR = ROOT / "assets/models/scenarios/tank"
BODY_GLB = MODEL_DIR / "body.glb"
LEFT_GLB = MODEL_DIR / "track_left.glb"
RIGHT_GLB = MODEL_DIR / "track_right.glb"
PREVIEW_PNG = ROOT / "docs/renders/scenario_tank.png"

# The loop includes its raised tread blocks in these outer dimensions.  The
# belt itself is slightly smaller so the treads, rather than a solid box,
# establish the 0.42 m outer radius and the -0.42 m bottom.
TRACK_LENGTH = 3.40
TRACK_RADIUS = 0.42
TRACK_BELT_RADIUS = 0.36
TRACK_INNER_RADIUS = 0.26
TRACK_HALF_STRAIGHT = TRACK_LENGTH * 0.5 - TRACK_RADIUS
TRACK_BELT_WIDTH = 0.56
TRACK_TREAD_WIDTH = 0.60
TRACK_TREAD_HEIGHT = TRACK_RADIUS - TRACK_BELT_RADIUS
TRACK_CENTER_Z = -0.82
GROUND_Z = TRACK_CENTER_Z - TRACK_RADIUS
TRACK_X = 1.28
MATS: dict[str, bpy.types.Material] = {}


def linear_channel(value: float) -> float:
    return value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4


def rgba(hex_color: str, alpha: float = 1.0) -> tuple[float, float, float, float]:
    value = hex_color.lstrip("#")
    channels = [int(value[index : index + 2], 16) / 255.0 for index in (0, 2, 4)]
    return tuple(linear_channel(channel) for channel in channels) + (alpha,)


def make_material(
    name: str,
    color: str,
    *,
    roughness: float = 0.72,
    metallic: float = 0.0,
    alpha: float = 1.0,
    emission: str | None = None,
    emission_strength: float = 0.0,
) -> bpy.types.Material:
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
        if hasattr(result, "blend_method"):
            result.blend_method = "BLEND"
        if hasattr(result, "surface_render_method"):
            result.surface_render_method = "DITHERED"
    MATS[name] = result
    return result


def make_materials() -> None:
    # Paint_Body and Paint_Accent are the standard Racetral replacement names.
    make_material("Paint_Body", "#667052", roughness=0.58, metallic=0.08)
    make_material("Paint_Accent", "#34443A", roughness=0.62, metallic=0.12)
    make_material("Wheel_Rubber", "#151A1B", roughness=0.96)
    make_material("Wheel_Rim", "#778381", roughness=0.34, metallic=0.62)
    make_material("Metal_Dark", "#293234", roughness=0.44, metallic=0.68)
    make_material("Metal_Steel", "#9AA5A2", roughness=0.30, metallic=0.76)
    make_material("Glass_Smoke", "#29464F", roughness=0.18, metallic=0.08, alpha=0.48)
    make_material("Decal_White", "#E8E2D2", roughness=0.78)
    make_material("Decal_Ink", "#172328", roughness=0.82)
    make_material(
        "Lamp_Headlight",
        "#FFE2A0",
        roughness=0.24,
        emission="#FFD58A",
        emission_strength=2.2,
    )
    make_material(
        "Lamp_Taillight",
        "#D52D20",
        roughness=0.30,
        emission="#FF2418",
        emission_strength=1.4,
    )
    make_material("Preview_Ground", "#A7B0AC", roughness=0.95)


def fresh_scene() -> bpy.types.Scene:
    # Support both --factory-startup and repeated invocation in one process.
    keep = bpy.context.scene
    for scene in list(bpy.data.scenes):
        if scene != keep:
            bpy.data.scenes.remove(scene)
    for obj in list(bpy.data.objects):
        bpy.data.objects.remove(obj, do_unlink=True)
    for old_collection in list(bpy.data.collections):
        bpy.data.collections.remove(old_collection)
    for blocks in (
        bpy.data.meshes,
        bpy.data.curves,
        bpy.data.cameras,
        bpy.data.lights,
        bpy.data.materials,
        bpy.data.worlds,
    ):
        for block in list(blocks):
            if block.users == 0:
                blocks.remove(block)
    MATS.clear()
    bpy.context.preferences.filepaths.save_version = 0
    scene = keep
    scene.name = "Scenario_Tank_Source"
    scene.unit_settings.system = "METRIC"
    scene.unit_settings.scale_length = 1.0
    scene.unit_settings.length_unit = "METERS"
    scene.render.fps = 60
    return scene


def collection(name: str, scene: bpy.types.Scene | None = None) -> bpy.types.Collection:
    result = bpy.data.collections.new(name)
    if scene is not None:
        scene.collection.children.link(result)
    return result


def move_to_collection(obj, target: bpy.types.Collection) -> None:
    for old in list(obj.users_collection):
        old.objects.unlink(obj)
    target.objects.link(obj)


def empty(name: str, target: bpy.types.Collection, location=(0.0, 0.0, 0.0)):
    obj = bpy.data.objects.new(name, None)
    target.objects.link(obj)
    obj.empty_display_type = "PLAIN_AXES"
    obj.empty_display_size = 0.25
    obj.location = location
    return obj


def physics_flags(obj, *, collision: bool, soft_body: bool) -> None:
    obj["racetral_collision"] = bool(collision)
    obj["racetral_soft_body"] = bool(soft_body)


def recalc_normals(mesh: bpy.types.Mesh) -> None:
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces))
    if bm.calc_volume(signed=True) < 0.0:
        bmesh.ops.reverse_faces(bm, faces=list(bm.faces))
    bm.to_mesh(mesh)
    bm.free()
    mesh.update()


def finish(
    obj,
    target: bpy.types.Collection,
    mat: bpy.types.Material,
    parent=None,
    bevel: float = 0.0,
    *,
    collision: bool = True,
    soft_body: bool = False,
):
    move_to_collection(obj, target)
    if obj.type == "MESH":
        obj.data.materials.append(mat)
    physics_flags(obj, collision=collision, soft_body=soft_body)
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
    target: bpy.types.Collection,
    mat: bpy.types.Material,
    parent=None,
    rotation=(0.0, 0.0, 0.0),
    bevel: float = 0.0,
    *,
    collision: bool = True,
    soft_body: bool = False,
):
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=location)
    obj = bpy.context.object
    obj.name = name
    obj.dimensions = dimensions
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    obj.rotation_euler = rotation
    return finish(
        obj,
        target,
        mat,
        parent,
        bevel,
        collision=collision,
        soft_body=soft_body,
    )


def cylinder(
    name: str,
    radius: float,
    depth: float,
    location,
    target: bpy.types.Collection,
    mat: bpy.types.Material,
    parent=None,
    rotation=(0.0, 0.0, 0.0),
    vertices: int = 16,
    bevel: float = 0.0,
    *,
    collision: bool = True,
    soft_body: bool = False,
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
    return finish(
        obj,
        target,
        mat,
        parent,
        bevel,
        collision=collision,
        soft_body=soft_body,
    )


def mesh_object(
    name: str,
    vertices,
    faces,
    target: bpy.types.Collection,
    mat: bpy.types.Material,
    parent=None,
    bevel: float = 0.0,
    *,
    collision: bool = True,
    soft_body: bool = False,
):
    mesh = bpy.data.meshes.new(name + "_Mesh")
    mesh.from_pydata(vertices, [], faces)
    recalc_normals(mesh)
    obj = bpy.data.objects.new(name, mesh)
    target.objects.link(obj)
    mesh.materials.append(mat)
    physics_flags(obj, collision=collision, soft_body=soft_body)
    if parent is not None:
        obj.parent = parent
    if bevel > 0.0:
        modifier = obj.modifiers.new("Small edge bevel", "BEVEL")
        modifier.width = bevel
        modifier.segments = 1
    return obj


def section_object(
    name: str,
    sections,
    target: bpy.types.Collection,
    mat: bpy.types.Material,
    parent,
    bevel: float = 0.0,
):
    """Make a closed, faceted hull/turret from (Y, half-width, bottom, top)."""
    vertices = []
    for y, half_width, bottom, top in sections:
        vertices.extend(
            [
                (-half_width, y, bottom),
                (half_width, y, bottom),
                (half_width, y, top),
                (-half_width, y, top),
            ]
        )
    faces = []
    for index in range(len(sections) - 1):
        a = index * 4
        b = (index + 1) * 4
        faces.extend(
            [
                (a, a + 1, b + 1, b),
                (a + 3, b + 3, b + 2, a + 2),
                (a, a + 3, b + 3, b),
                (a + 1, b + 1, b + 2, a + 2),
            ]
        )
    last = (len(sections) - 1) * 4
    faces.extend([(0, 3, 2, 1), (last, last + 1, last + 2, last + 3)])
    return mesh_object(
        name,
        vertices,
        faces,
        target,
        mat,
        parent,
        bevel,
        collision=True,
        soft_body=False,
    )


def make_body(body: bpy.types.Collection) -> None:
    root = empty("Tank_Body_Root", body)
    root["physics_reference"] = "hull centre-of-mass reference; not the ground"
    root["forward_blender"] = "-Y"

    # Separate convex-ish pieces keep the generated rigid colliders useful.
    box(
        "Hull_Lower",
        (1.92, 3.88, 0.62),
        (0.0, 0.0, -0.02),
        body,
        MATS["Paint_Body"],
        root,
        bevel=0.07,
    )
    section_object(
        "Hull_Upper",
        [
            (-2.02, 0.78, -0.30, -0.04),
            (-1.32, 1.00, -0.40, 0.28),
            (1.25, 1.00, -0.40, 0.38),
            (2.00, 0.88, -0.32, 0.22),
        ],
        body,
        MATS["Paint_Body"],
        root,
        bevel=0.025,
    )
    box(
        "Hull_Glacis",
        (1.62, 1.12, 0.07),
        (0.0, -1.47, 0.20),
        body,
        MATS["Paint_Accent"],
        root,
        rotation=(math.radians(24.0), 0.0, 0.0),
        bevel=0.018,
    )
    for side, label in ((-1, "Left"), (1, "Right")):
        box(
            f"Hull_Side_Armor_{label}",
            (0.10, 2.45, 0.42),
            (side * 1.00, 0.15, 0.02),
            body,
            MATS["Paint_Body"],
            root,
            bevel=0.025,
        )
        # The guards sit just above the independent track loops.
        box(
            f"Track_Guard_{label}",
            (0.72, 3.62, 0.10),
            (side * 1.27, 0.0, -0.32),
            body,
            MATS["Paint_Accent"],
            root,
            bevel=0.025,
        )
        box(
            f"Track_Guard_Outer_Lip_{label}",
            (0.06, 3.62, 0.16),
            (side * 1.61, 0.0, -0.27),
            body,
            MATS["Paint_Body"],
            root,
            bevel=0.012,
        )
        for end, y in (("Front", -1.78), ("Rear", 1.78)):
            box(
                f"Mud_Flap_{end}_{label}",
                (0.68, 0.08, 0.30),
                (side * 1.27, y, -0.48),
                body,
                MATS["Metal_Dark"],
                root,
                rotation=(math.radians(-12.0 if end == "Front" else 12.0), 0.0, 0.0),
                bevel=0.012,
            )
        box(
            f"Guard_Support_Front_{label}",
            (0.12, 0.18, 0.28),
            (side * 1.25, -1.43, -0.47),
            body,
            MATS["Metal_Dark"],
            root,
            bevel=0.012,
        )
        box(
            f"Guard_Support_Rear_{label}",
            (0.12, 0.18, 0.28),
            (side * 1.25, 1.43, -0.47),
            body,
            MATS["Metal_Dark"],
            root,
            bevel=0.012,
        )

    box(
        "Front_Bumper",
        (2.00, 0.14, 0.16),
        (0.0, -2.06, -0.20),
        body,
        MATS["Metal_Dark"],
        root,
        bevel=0.025,
    )
    box(
        "Rear_Plate",
        (1.85, 0.12, 0.48),
        (0.0, 2.02, 0.02),
        body,
        MATS["Paint_Accent"],
        root,
        bevel=0.025,
    )
    box(
        "Engine_Deck",
        (1.55, 1.00, 0.10),
        (0.0, 1.25, 0.40),
        body,
        MATS["Paint_Accent"],
        root,
        bevel=0.025,
    )
    for index in range(7):
        box(
            f"Engine_Grille_{index:02d}",
            (1.25, 0.035, 0.025),
            (0.0, 0.88 + index * 0.12, 0.465),
            body,
            MATS["Metal_Dark"],
            root,
            collision=False,
        )

    # Angular turret, rear bustle, roof, and two distinct hatches.
    cylinder(
        "Turret_Ring",
        0.86,
        0.16,
        (0.0, 0.25, 0.45),
        body,
        MATS["Paint_Accent"],
        root,
        vertices=16,
        bevel=0.015,
    )
    section_object(
        "Turret_Shell",
        [
            (-1.12, 0.48, 0.50, 0.80),
            (-0.62, 0.90, 0.48, 1.08),
            (0.72, 0.92, 0.48, 1.10),
            (1.38, 0.70, 0.50, 0.90),
        ],
        body,
        MATS["Paint_Body"],
        root,
        bevel=0.035,
    )
    box(
        "Turret_Bustle",
        (1.30, 0.72, 0.46),
        (0.0, 1.28, 0.76),
        body,
        MATS["Paint_Body"],
        root,
        bevel=0.055,
    )
    box(
        "Turret_Rear_Stowage",
        (1.05, 0.35, 0.28),
        (0.0, 1.68, 0.72),
        body,
        MATS["Paint_Accent"],
        root,
        bevel=0.035,
    )
    box(
        "Turret_Roof",
        (1.28, 1.50, 0.07),
        (0.0, 0.20, 1.12),
        body,
        MATS["Paint_Body"],
        root,
        bevel=0.025,
    )
    cylinder(
        "Commander_Cupola",
        0.31,
        0.16,
        (-0.40, 0.58, 1.18),
        body,
        MATS["Paint_Accent"],
        root,
        vertices=12,
        bevel=0.015,
    )
    cylinder(
        "Commander_Hatch",
        0.25,
        0.045,
        (-0.40, 0.58, 1.28),
        body,
        MATS["Paint_Body"],
        root,
        vertices=12,
        bevel=0.012,
    )
    box(
        "Commander_Hatch_Handle",
        (0.22, 0.035, 0.035),
        (-0.40, 0.58, 1.32),
        body,
        MATS["Metal_Steel"],
        root,
        collision=False,
    )
    cylinder(
        "Gunner_Hatch",
        0.22,
        0.07,
        (0.43, 0.05, 1.18),
        body,
        MATS["Paint_Accent"],
        root,
        vertices=12,
        bevel=0.012,
    )
    cylinder(
        "Gunner_Hatch_Lid",
        0.18,
        0.035,
        (0.43, 0.05, 1.23),
        body,
        MATS["Paint_Body"],
        root,
        vertices=12,
        bevel=0.010,
    )

    # Main gun points along Blender -Y.  The muzzle brake and bore evacuator
    # make the silhouette readable even at thumbnail size.
    cylinder(
        "Cannon_Mantlet",
        0.23,
        0.36,
        (0.0, -1.10, 0.78),
        body,
        MATS["Paint_Body"],
        root,
        rotation=(math.pi * 0.5, 0.0, 0.0),
        vertices=12,
        bevel=0.015,
    )
    cylinder(
        "Cannon_Barrel",
        0.095,
        3.15,
        (0.0, -2.70, 0.78),
        body,
        MATS["Metal_Dark"],
        root,
        rotation=(math.pi * 0.5, 0.0, 0.0),
        vertices=12,
    )
    cylinder(
        "Cannon_Bore_Evacuator",
        0.14,
        0.58,
        (0.0, -2.55, 0.78),
        body,
        MATS["Metal_Dark"],
        root,
        rotation=(math.pi * 0.5, 0.0, 0.0),
        vertices=12,
        bevel=0.010,
    )
    cylinder(
        "Cannon_Muzzle",
        0.14,
        0.30,
        (0.0, -4.34, 0.78),
        body,
        MATS["Metal_Dark"],
        root,
        rotation=(math.pi * 0.5, 0.0, 0.0),
        vertices=12,
        bevel=0.012,
    )
    box(
        "Cannon_Muzzle_Brake",
        (0.32, 0.38, 0.22),
        (0.0, -4.45, 0.78),
        body,
        MATS["Metal_Dark"],
        root,
        bevel=0.025,
    )
    cylinder(
        "Coaxial_Gun",
        0.035,
        0.50,
        (0.30, -1.40, 0.82),
        body,
        MATS["Metal_Dark"],
        root,
        rotation=(math.pi * 0.5, 0.0, 0.0),
        vertices=8,
        collision=False,
    )

    # Headlights and tail lights are visual-only, as in the shared assets.
    for side, label in ((-1, "Left"), (1, "Right")):
        box(
            f"Headlight_Housing_{label}",
            (0.24, 0.12, 0.20),
            (side * 0.67, -1.98, 0.04),
            body,
            MATS["Paint_Accent"],
            root,
            bevel=0.018,
        )
        cylinder(
            f"Headlight_{label}",
            0.075,
            0.06,
            (side * 0.67, -2.05, 0.06),
            body,
            MATS["Lamp_Headlight"],
            root,
            rotation=(math.pi * 0.5, 0.0, 0.0),
            vertices=12,
            collision=False,
        )
        cylinder(
            f"Taillight_{label}",
            0.065,
            0.055,
            (side * 0.70, 2.09, 0.16),
            body,
            MATS["Lamp_Taillight"],
            root,
            rotation=(-math.pi * 0.5, 0.0, 0.0),
            vertices=12,
            collision=False,
        )
        # Small smoke launchers are separate rigid visual details, not
        # duplicate collision hulls.
        for index in range(4):
            cylinder(
                f"Smoke_Launcher_{label}_{index:02d}",
                0.045,
                0.25,
                (side * 0.82, -0.65 + index * 0.17, 1.00),
                body,
                MATS["Metal_Dark"],
                root,
                rotation=(math.radians(65.0), 0.0, side * math.radians(15.0)),
                vertices=8,
                collision=False,
            )
        box(
            f"Turret_Mark_{label}",
            (0.015, 0.52, 0.13),
            (side * 0.925, 0.25, 0.80),
            body,
            MATS["Decal_White"],
            root,
            collision=False,
        )

    cylinder(
        "Antenna_Base",
        0.06,
        0.08,
        (-0.62, 1.05, 1.18),
        body,
        MATS["Metal_Dark"],
        root,
        vertices=8,
        collision=False,
    )
    cylinder(
        "Antenna",
        0.012,
        0.85,
        (-0.62, 1.05, 1.65),
        body,
        MATS["Metal_Dark"],
        root,
        vertices=8,
        collision=False,
    )


# --- Continuous capsule track loop -----------------------------------------


def segment_lengths(radius: float = TRACK_BELT_RADIUS) -> tuple[float, float, float, float]:
    straight = 2.0 * TRACK_HALF_STRAIGHT
    arc = math.pi * radius
    return straight, arc, straight, arc


def segment_point(segment: str, u: float, radius: float):
    """Return point, tangent, and outward normal in Blender Y/Z coordinates."""
    a = TRACK_HALF_STRAIGHT
    if segment == "top":
        return Vector((0.0, -a + 2.0 * a * u, radius)), Vector((0.0, 1.0, 0.0)), Vector((0.0, 0.0, 1.0))
    if segment == "rear":
        theta = math.pi * 0.5 - math.pi * u
        point = Vector((0.0, a + radius * math.cos(theta), radius * math.sin(theta)))
        tangent = Vector((0.0, math.sin(theta), -math.cos(theta)))
        normal = Vector((0.0, math.cos(theta), math.sin(theta)))
        return point, tangent, normal
    if segment == "bottom":
        return Vector((0.0, a - 2.0 * a * u, -radius)), Vector((0.0, -1.0, 0.0)), Vector((0.0, 0.0, -1.0))
    if segment == "front":
        theta = -math.pi * 0.5 - math.pi * u
        point = Vector((0.0, -a + radius * math.cos(theta), radius * math.sin(theta)))
        tangent = Vector((0.0, math.sin(theta), -math.cos(theta)))
        normal = Vector((0.0, math.cos(theta), math.sin(theta)))
        return point, tangent, normal
    raise ValueError(segment)


def path_at_distance(distance: float, point_radius: float = TRACK_BELT_RADIUS):
    lengths = segment_lengths(TRACK_BELT_RADIUS)
    perimeter = sum(lengths)
    d = distance % perimeter
    start = 0.0
    for segment, length in zip(("top", "rear", "bottom", "front"), lengths):
        if d <= start + length or segment == "front":
            return segment_point(segment, (d - start) / length, point_radius)
        start += length
    raise AssertionError("unreachable track path distance")


def circular_distance(a: float, b: float, perimeter: float) -> float:
    return abs((a - b + perimeter * 0.5) % perimeter - perimeter * 0.5)


def tread_distances() -> list[float]:
    """Evenly spaced treads plus exact cardinal treads for exact bounds."""
    lengths = segment_lengths(TRACK_BELT_RADIUS)
    perimeter = sum(lengths)
    straight, arc, _, _ = lengths
    count = 48
    distances = [perimeter * index / count for index in range(count)]
    cardinals = [
        TRACK_HALF_STRAIGHT,  # top centre
        straight + arc * 0.5,  # rear centre
        straight + arc + TRACK_HALF_STRAIGHT,  # bottom centre
        straight + arc + straight + arc * 0.5,  # front centre
    ]
    # Remove a neighbouring regular tread where it would overlap a cardinal
    # tread, then insert the cardinal block itself.
    for cardinal in cardinals:
        distances = [
            d for d in distances if circular_distance(d, cardinal, perimeter) > 0.14
        ]
        distances.append(cardinal)
    return sorted(d % perimeter for d in distances)


def append_oriented_box(
    vertices: list[Vector],
    faces: list[tuple[int, ...]],
    face_materials: list[int],
    center: Vector,
    tangent: Vector,
    normal: Vector,
    width: float,
    tangent_length: float,
    radial_height: float,
    material_index: int,
) -> None:
    """Append a closed rectangular tread/guide block to the loop mesh."""
    x_axis = Vector((1.0, 0.0, 0.0))
    start = len(vertices)
    for sx, st, sn in (
        (-1, -1, -1),
        (1, -1, -1),
        (1, 1, -1),
        (-1, 1, -1),
        (-1, -1, 1),
        (1, -1, 1),
        (1, 1, 1),
        (-1, 1, 1),
    ):
        vertices.append(
            center
            + x_axis * (sx * width * 0.5)
            + tangent * (st * tangent_length * 0.5)
            + normal * (sn * radial_height * 0.5)
        )
    local_faces = (
        (0, 3, 2, 1),
        (4, 5, 6, 7),
        (0, 1, 5, 4),
        (1, 2, 6, 5),
        (2, 3, 7, 6),
        (3, 0, 4, 7),
    )
    for face in local_faces:
        faces.append(tuple(start + index for index in face))
        face_materials.append(material_index)


def make_track_loop_mesh(label: str, target: bpy.types.Collection, root):
    vertices: list[Vector] = []
    faces: list[tuple[int, ...]] = []
    face_materials: list[int] = []

    # Four vertices per path sample form a rectangular cross-section.  The
    # outer/inner contours and both side walls close into one continuous
    # manifold belt; there are no caps across the loop.
    samples = []
    for segment, count in (("top", 24), ("rear", 16), ("bottom", 24), ("front", 16)):
        for index in range(count):
            u = index / count
            outer = segment_point(segment, u, TRACK_BELT_RADIUS)[0]
            inner = segment_point(segment, u, TRACK_INNER_RADIUS)[0]
            samples.append((outer, inner))
    half_width = TRACK_BELT_WIDTH * 0.5
    for outer, inner in samples:
        vertices.extend(
            [
                Vector((-half_width, outer.y, outer.z)),
                Vector((half_width, outer.y, outer.z)),
                Vector((half_width, inner.y, inner.z)),
                Vector((-half_width, inner.y, inner.z)),
            ]
        )
    for index in range(len(samples)):
        following = (index + 1) % len(samples)
        a = index * 4
        b = following * 4
        faces.extend(
            [
                (a, a + 1, b + 1, b),  # outer belt
                (a + 3, b + 3, b + 2, a + 2),  # inner belt
                (a, a + 3, b + 3, b),  # left side wall
                (a + 1, b + 1, b + 2, a + 2),  # right side wall
            ]
        )
        face_materials.extend([0, 0, 0, 0])

    distances = tread_distances()
    for index, distance in enumerate(distances):
        outer, tangent, normal = path_at_distance(distance)
        # The inner face of each tread touches the belt; its outer face is
        # exactly TRACK_BELT_RADIUS + TRACK_TREAD_HEIGHT = 0.42 m.
        center = outer + normal * (TRACK_TREAD_HEIGHT * 0.5)
        material_index = 1 if index % 4 == 0 else 0
        append_oriented_box(
            vertices,
            faces,
            face_materials,
            center,
            tangent,
            normal,
            TRACK_TREAD_WIDTH,
            0.14,
            TRACK_TREAD_HEIGHT,
            material_index,
        )
        # A few inner guide horns add useful silhouette detail without
        # changing the outer envelope.  They remain part of the same mesh.
        if index % 5 == 0:
            inner, _, _ = path_at_distance(distance, TRACK_INNER_RADIUS)
            append_oriented_box(
                vertices,
                faces,
                face_materials,
                inner - normal * 0.04,
                tangent,
                normal,
                0.10,
                0.10,
                0.08,
                1,
            )

    # Finite tread-block corners near the curved ends can project a few
    # millimetres beyond the nominal radial envelope.  Clamp only those
    # corner vertices (the continuous belt is already inside the envelope)
    # so the independent asset has exact, predictable physics bounds.
    for vertex in vertices:
        vertex.y = max(-TRACK_LENGTH * 0.5, min(TRACK_LENGTH * 0.5, vertex.y))
        vertex.z = max(-TRACK_RADIUS, min(TRACK_RADIUS, vertex.z))

    mesh = bpy.data.meshes.new(f"Track_{label}_Loop_Mesh")
    mesh.from_pydata(vertices, [], faces)
    recalc_normals(mesh)
    mesh.materials.append(MATS["Metal_Dark"])
    mesh.materials.append(MATS["Metal_Steel"])
    for polygon, material_index in zip(mesh.polygons, face_materials):
        polygon.material_index = material_index
    mesh.update()
    obj = bpy.data.objects.new(f"Track_{label}_Loop", mesh)
    target.objects.link(obj)
    obj.parent = root
    physics_flags(obj, collision=False, soft_body=False)
    obj["racetral_track_loop"] = True
    obj["track_length_m"] = TRACK_LENGTH
    obj["track_radius_m"] = TRACK_RADIUS
    return obj


def make_track(target: bpy.types.Collection, side: int) -> None:
    label = "Left" if side < 0 else "Right"
    root = empty(f"Track_{label}_Root", target)
    root["local_axes"] = "X width, game Z length, game Y up"
    root["track_length_m"] = TRACK_LENGTH
    root["track_radius_m"] = TRACK_RADIUS
    loop = make_track_loop_mesh(label, target, root)

    # Road wheels and sprockets are visual submeshes of the independent track
    # assembly.  Their flags deliberately match the loop: an engine adapter
    # must define their motion/collision rather than Racetral assuming wheel
    # physics.  The outer hub is mirrored for left and right assemblies.
    for index, y in enumerate((-0.90, -0.54, -0.18, 0.18, 0.54, 0.90), start=1):
        prefix = f"Track_{label}_Roadwheel_{index:02d}"
        cylinder(
            prefix + "_Tire",
            0.18,
            0.42,
            (0.0, y, 0.0),
            target,
            MATS["Wheel_Rubber"],
            root,
            rotation=(0.0, math.pi * 0.5, 0.0),
            vertices=12,
            collision=False,
        )
        cylinder(
            prefix + "_Rim",
            0.115,
            0.025,
            (side * 0.222, y, 0.0),
            target,
            MATS["Wheel_Rim"],
            root,
            rotation=(0.0, math.pi * 0.5, 0.0),
            vertices=12,
            collision=False,
        )
        cylinder(
            prefix + "_Hub",
            0.055,
            0.035,
            (side * 0.240, y, 0.0),
            target,
            MATS["Metal_Steel"],
            root,
            rotation=(0.0, math.pi * 0.5, 0.0),
            vertices=10,
            collision=False,
        )
    for end, y in (("Front", -TRACK_HALF_STRAIGHT), ("Rear", TRACK_HALF_STRAIGHT)):
        prefix = f"Track_{label}_Sprocket_{end}"
        cylinder(
            prefix + "_Wheel",
            0.20,
            0.44,
            (0.0, y, 0.0),
            target,
            MATS["Metal_Dark"],
            root,
            rotation=(0.0, math.pi * 0.5, 0.0),
            vertices=12,
            collision=False,
        )
        cylinder(
            prefix + "_Rim",
            0.135,
            0.025,
            (side * 0.222, y, 0.0),
            target,
            MATS["Wheel_Rim"],
            root,
            rotation=(0.0, math.pi * 0.5, 0.0),
            vertices=12,
            collision=False,
        )
        cylinder(
            prefix + "_Hub",
            0.055,
            0.035,
            (side * 0.240, y, 0.0),
            target,
            MATS["Metal_Steel"],
            root,
            rotation=(0.0, math.pi * 0.5, 0.0),
            vertices=10,
            collision=False,
        )
    assert loop.parent == root


def deselect_all() -> None:
    for scene in bpy.data.scenes:
        for view_layer in scene.view_layers:
            for obj in scene.objects:
                obj.select_set(False, view_layer=view_layer)


def export_collection(target: bpy.types.Collection, path: Path) -> None:
    deselect_all()
    objects = list(target.all_objects)
    if not objects:
        raise RuntimeError(f"Collection {target.name} has no objects")
    for obj in objects:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = objects[0]
    path.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.export_scene.gltf(
        filepath=str(path),
        export_format="GLB",
        use_selection=True,
        use_active_scene=True,
        export_yup=True,
        export_apply=True,
        # These assets use flat materials, not image textures.  Omitting
        # bevel-interpolated UVs also makes repeated GLB builds byte-stable.
        export_texcoords=False,
        export_animations=False,
        export_cameras=False,
        export_lights=False,
        export_extras=True,
        export_draco_mesh_compression_enable=False,
    )
    if not path.is_file() or path.stat().st_size == 0:
        raise RuntimeError(f"Exporter did not create a nonempty {path}")
    print(f"EXPORTED {path.relative_to(ROOT)} ({path.stat().st_size} bytes)")


def strip_png_metadata(path: Path) -> None:
    """Remove Blender's timestamp/render-time chunks for repeatable PNGs."""
    data = path.read_bytes()
    if not data.startswith(b"\x89PNG\r\n\x1a\n"):
        raise RuntimeError(f"Workbench output is not a PNG: {path}")
    output = bytearray(data[:8])
    offset = 8
    critical = {b"IHDR", b"PLTE", b"IDAT", b"IEND"}
    while offset < len(data):
        if offset + 12 > len(data):
            raise RuntimeError(f"Truncated PNG chunk in {path}")
        length = struct.unpack_from(">I", data, offset)[0]
        chunk_type = data[offset + 4 : offset + 8]
        end = offset + 12 + length
        if end > len(data):
            raise RuntimeError(f"Truncated PNG payload in {path}")
        if chunk_type in critical:
            output.extend(data[offset:end])
        offset = end
    path.write_bytes(output)


def make_preview_collection() -> bpy.types.Collection:
    preview = collection("Preview")
    box(
        "Preview_Ground",
        (200.0, 200.0, 0.05),
        (0.0, 0.0, GROUND_Z - 0.025),
        preview,
        MATS["Preview_Ground"],
        collision=False,
        soft_body=False,
    )
    camera_data = bpy.data.cameras.new("Preview_Camera")
    camera = bpy.data.objects.new("Preview_Camera", camera_data)
    preview.objects.link(camera)
    camera.location = (7.8, -9.5, 4.4)
    target = Vector((0.0, -0.55, -0.10))
    camera.rotation_euler = (target - camera.location).to_track_quat("-Z", "Y").to_euler()
    camera_data.type = "ORTHO"
    camera_data.ortho_scale = 9.2
    camera_data.clip_end = 500.0
    return preview


def make_preview_scene(
    source_scene: bpy.types.Scene,
    preview: bpy.types.Collection,
    body: bpy.types.Collection,
    left: bpy.types.Collection,
    right: bpy.types.Collection,
):
    preview_scene = bpy.data.scenes.new("Scenario_Tank_Preview")
    preview_scene.unit_settings.system = "METRIC"
    preview_scene.unit_settings.scale_length = 1.0
    preview_scene.unit_settings.length_unit = "METERS"
    preview_scene.collection.children.link(preview)

    body_instance = empty("Preview_Body", preview)
    body_instance.instance_type = "COLLECTION"
    body_instance.instance_collection = body
    for label, x, target in (("Left", -TRACK_X, left), ("Right", TRACK_X, right)):
        instance = empty(f"Preview_Track_{label}", preview, (x, 0.0, TRACK_CENTER_Z))
        instance.instance_type = "COLLECTION"
        instance.instance_collection = target

    preview_scene.camera = bpy.data.objects["Preview_Camera"]
    world = bpy.data.worlds.new("Preview_World")
    world.use_nodes = True
    world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.12, 0.15, 0.17, 1.0)
    world.node_tree.nodes["Background"].inputs["Strength"].default_value = 0.5
    preview_scene.world = world
    preview_scene.render.engine = "BLENDER_WORKBENCH"
    # Disable stochastic multi-sample anti-aliasing for repeatable renders.
    preview_scene.display.render_aa = "OFF"
    preview_scene.display.shading.light = "STUDIO"
    preview_scene.display.shading.color_type = "MATERIAL"
    preview_scene.display.shading.show_shadows = True
    preview_scene.display.shading.show_cavity = True
    preview_scene.display.shading.cavity_type = "BOTH"
    preview_scene.display.shading.show_specular_highlight = True
    preview_scene.display.shading.background_type = "VIEWPORT"
    preview_scene.display.shading.background_color = (0.055, 0.075, 0.09)
    preview_scene.display.shading.studiolight_intensity = 1.15
    preview_scene.view_settings.view_transform = "Standard"
    preview_scene.view_settings.look = "None"
    preview_scene.view_settings.exposure = 0.0
    preview_scene.render.resolution_x = 1500
    preview_scene.render.resolution_y = 1000
    preview_scene.render.resolution_percentage = 100
    preview_scene.render.image_settings.file_format = "PNG"
    preview_scene.render.image_settings.color_mode = "RGB"
    preview_scene.render.image_settings.color_depth = "8"
    preview_scene.render.filepath = str(PREVIEW_PNG)
    preview_scene.render.film_transparent = False
    # Disable random 8-bit dithering so the preview is as repeatable as the
    # procedural geometry.
    preview_scene.render.dither_intensity = 0.0
    bpy.context.window.scene = preview_scene
    PREVIEW_PNG.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.render.render(write_still=True, scene=preview_scene.name)
    strip_png_metadata(PREVIEW_PNG)
    if not PREVIEW_PNG.is_file() or PREVIEW_PNG.stat().st_size == 0:
        raise RuntimeError(f"Workbench render did not create {PREVIEW_PNG}")
    print(f"RENDERED {PREVIEW_PNG.relative_to(ROOT)} ({PREVIEW_PNG.stat().st_size} bytes)")
    return preview_scene


def collection_bounds(target: bpy.types.Collection):
    bpy.context.view_layer.update()
    depsgraph = bpy.context.evaluated_depsgraph_get()
    points = []
    for obj in target.all_objects:
        if obj.type != "MESH":
            continue
        evaluated = obj.evaluated_get(depsgraph)
        mesh = evaluated.to_mesh()
        for vertex in mesh.vertices:
            points.append(evaluated.matrix_world @ vertex.co)
        evaluated.to_mesh_clear()
    if not points:
        raise RuntimeError(f"No mesh bounds in {target.name}")
    minimum = [min(point[axis] for point in points) for axis in range(3)]
    maximum = [max(point[axis] for point in points) for axis in range(3)]
    return minimum, maximum


def object_bounds(obj) -> tuple[list[float], list[float]]:
    points = [obj.matrix_world @ vertex.co for vertex in obj.data.vertices]
    minimum = [min(point[axis] for point in points) for axis in range(3)]
    maximum = [max(point[axis] for point in points) for axis in range(3)]
    return minimum, maximum


def assert_flags(obj, collision: bool, soft_body: bool) -> None:
    assert obj["racetral_collision"] == collision, obj.name
    assert obj["racetral_soft_body"] == soft_body, obj.name


def assert_closed_mesh(obj) -> None:
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bad_edges = [edge for edge in bm.edges if not edge.is_manifold]
    bm.free()
    if bad_edges:
        raise RuntimeError(f"{obj.name} has {len(bad_edges)} non-manifold edges")


def read_glb_json(path: Path) -> dict:
    data = path.read_bytes()
    if len(data) < 20:
        raise RuntimeError(f"GLB is too short: {path}")
    magic, version, declared_length = struct.unpack_from("<4sII", data, 0)
    if magic != b"glTF" or version != 2 or declared_length != len(data):
        raise RuntimeError(f"Invalid GLB header: {path}")
    chunk_length, chunk_type = struct.unpack_from("<I4s", data, 12)
    if chunk_type != b"JSON":
        raise RuntimeError(f"GLB has no JSON chunk: {path}")
    return json.loads(data[20 : 20 + chunk_length].decode("utf-8").rstrip("\x00 "))


def node_with_name(document: dict, name: str) -> dict:
    for node in document.get("nodes", []):
        if node.get("name") == name:
            return node
    raise RuntimeError(f"GLB has no node named {name}")


def validate_glb(path: Path, kind: str) -> None:
    document = read_glb_json(path)
    if not document.get("meshes") or not document.get("nodes"):
        raise RuntimeError(f"GLB has no mesh nodes: {path}")
    node_names = {node.get("name", "") for node in document["nodes"]}
    if kind == "body":
        if any(name.startswith(("Track_Left_", "Track_Right_")) for name in node_names):
            raise RuntimeError("Body GLB contains a track asset node")
        for name in ("Hull_Lower", "Hull_Upper", "Turret_Shell"):
            node = node_with_name(document, name)
            extras = node.get("extras", {})
            if extras.get("racetral_collision") is not True or extras.get("racetral_soft_body") is not False:
                raise RuntimeError(f"Incorrect rigid body flags in {path}: {name}")
    else:
        label = "Left" if kind == "left" else "Right"
        loop = node_with_name(document, f"Track_{label}_Loop")
        extras = loop.get("extras", {})
        if extras.get("racetral_collision") is not False or extras.get("racetral_soft_body") is not False:
            raise RuntimeError(f"Incorrect track flags in {path}: {label}")
        for node in document["nodes"]:
            if "mesh" in node and node.get("name", "").startswith(f"Track_{label}_"):
                node_extras = node.get("extras", {})
                if node_extras.get("racetral_collision") is not False or node_extras.get("racetral_soft_body") is not False:
                    raise RuntimeError(f"Incorrect track submesh flags in {path}: {node.get('name')}")
    print(f"VALIDATED_GLB {path.relative_to(ROOT)} ({len(document['meshes'])} meshes)")


def validate_asset(body, left, right) -> None:
    for obj in body.all_objects:
        if obj.type == "MESH":
            assert "racetral_collision" in obj and "racetral_soft_body" in obj, obj.name
    for name in ("Hull_Lower", "Hull_Upper", "Turret_Shell", "Cannon_Barrel"):
        assert_flags(body.objects[name], collision=True, soft_body=False)
    for track, label in ((left, "Left"), (right, "Right")):
        loop = track.objects[f"Track_{label}_Loop"]
        assert_flags(loop, collision=False, soft_body=False)
        assert_closed_mesh(loop)
        for obj in track.all_objects:
            if obj.type == "MESH":
                assert_flags(obj, collision=False, soft_body=False)
        minimum, maximum = object_bounds(loop)
        dimensions = [maximum[index] - minimum[index] for index in range(3)]
        expected = [TRACK_TREAD_WIDTH, TRACK_LENGTH, TRACK_RADIUS * 2.0]
        for actual, wanted in zip(dimensions, expected):
            if abs(actual - wanted) > 1.0e-5:
                raise RuntimeError(f"Track {label} dimensions {dimensions}, expected {expected}")
        if abs(minimum[2] + TRACK_RADIUS) > 1.0e-5:
            raise RuntimeError(f"Track {label} bottom is {minimum[2]}, expected {-TRACK_RADIUS}")
        if abs(minimum[0] + maximum[0]) > 1.0e-5 or abs(minimum[1] + maximum[1]) > 1.0e-5:
            raise RuntimeError(f"Track {label} loop is not centred at its local origin")


def print_summary(body, left, right) -> None:
    body_min, body_max = collection_bounds(body)
    left_loop = left.objects["Track_Left_Loop"]
    right_loop = right.objects["Track_Right_Loop"]
    left_min, left_max = object_bounds(left_loop)
    right_min, right_max = object_bounds(right_loop)

    def game_bounds(minimum, maximum):
        # glTF stores Blender (X, Y, Z) as (X, Z, -Y).  Racetral's final
        # scene-root rotation makes +Z forward become game -Z forward; these
        # symmetric track bounds are unchanged by that additional rotation.
        return [
            [minimum[0], minimum[2], -maximum[1]],
            [maximum[0], maximum[2], -minimum[1]],
        ]

    summary = {
        "units": "metres",
        "blender_coordinates": "Z up, -Y forward",
        "gltf_coordinates": "Y up, length along Z, width along X",
        "body_origin_blender": [0.0, 0.0, 0.0],
        "body_bounds_blender": [body_min, body_max],
        "body_dimensions_blender": [body_max[i] - body_min[i] for i in range(3)],
        "preview_ground_z": GROUND_Z,
        "track_left": {
            "local_origin_blender": [0.0, 0.0, 0.0],
            "loop_bounds_blender": [left_min, left_max],
            "loop_dimensions_blender_xyz": [left_max[i] - left_min[i] for i in range(3)],
            "loop_bounds_game_xyz": game_bounds(left_min, left_max),
            "mesh_names": sorted(obj.name for obj in left.all_objects if obj.type == "MESH"),
        },
        "track_right": {
            "local_origin_blender": [0.0, 0.0, 0.0],
            "loop_bounds_blender": [right_min, right_max],
            "loop_dimensions_blender_xyz": [right_max[i] - right_min[i] for i in range(3)],
            "loop_bounds_game_xyz": game_bounds(right_min, right_max),
            "mesh_names": sorted(obj.name for obj in right.all_objects if obj.type == "MESH"),
        },
        "body_mesh_names": sorted(obj.name for obj in body.all_objects if obj.type == "MESH"),
    }
    print("SCENARIO_TANK_SUMMARY " + json.dumps(summary, sort_keys=True))


def main() -> None:
    source_scene = fresh_scene()
    make_materials()
    body = collection("Body", source_scene)
    left = collection("Track_Left", source_scene)
    right = collection("Track_Right", source_scene)
    make_body(body)
    make_track(left, -1)
    make_track(right, 1)

    # Export before adding preview instances so no preview geometry can leak.
    bpy.context.window.scene = source_scene
    export_collection(body, BODY_GLB)
    export_collection(left, LEFT_GLB)
    export_collection(right, RIGHT_GLB)
    validate_asset(body, left, right)
    for path, kind in ((BODY_GLB, "body"), (LEFT_GLB, "left"), (RIGHT_GLB, "right")):
        validate_glb(path, kind)
    print_summary(body, left, right)

    preview = make_preview_collection()
    preview_scene = make_preview_scene(source_scene, preview, body, left, right)
    bpy.context.window.scene = preview_scene
    BLEND_PATH.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.wm.save_as_mainfile(filepath=str(BLEND_PATH))
    bpy.ops.file.make_paths_relative()
    bpy.ops.wm.save_as_mainfile(filepath=str(BLEND_PATH))
    if not BLEND_PATH.is_file() or BLEND_PATH.stat().st_size == 0:
        raise RuntimeError(f"Blender did not save {BLEND_PATH}")
    print(f"SAVED {BLEND_PATH.relative_to(ROOT)} ({BLEND_PATH.stat().st_size} bytes)")
    print("SCENARIO_TANK_BUILD_OK")


if __name__ == "__main__":
    main()
