"""Build the engine-neutral top-fuel dragster scenario asset.

Run from the project root with the shared Blender launcher::

    source tools/blender_env.sh
    racetral_blender -b --factory-startup --python-exit-code 1 \
        --python tools/blender/build_scenario_dragster.py

The editable source scene contains ``Body``, ``Wheel_Front``, and
``Wheel_Rear``.  A separate preview scene contains the ``Preview`` collection
and collection instances of those assets.  Thus the source meshes stay at
their physics origins and no preview geometry can leak into a runtime GLB.

All dimensions are metres.  Blender authors Z-up with -Y forward; the glTF
exporter performs the usual Y-up conversion, which Racetral presents as Y-up,
-Z forward.  The body origin is the chassis physics reference near the centre
of mass, not the ground.  The preview ground is at Blender Z=-0.62.

Only this script's five declared output paths are written.  No content
manifest, Rust code, or shared asset library is changed.
"""

from __future__ import annotations

import json
import math
from pathlib import Path

import bmesh
import bpy
from mathutils import Vector


ROOT = Path(__file__).resolve().parents[2]
BLEND_PATH = ROOT / "assets/blender/scenarios/top_fuel_dragster.blend"
BODY_GLB = ROOT / "assets/models/scenarios/top_fuel_dragster/body.glb"
FRONT_WHEEL_GLB = ROOT / "assets/models/scenarios/top_fuel_dragster/wheel_front.glb"
REAR_WHEEL_GLB = ROOT / "assets/models/scenarios/top_fuel_dragster/wheel_rear.glb"
PREVIEW_PNG = ROOT / "docs/renders/scenario_top_fuel_dragster.png"

# Preview layout and physical wheel dimensions, in Blender coordinates.
GROUND_Z = -0.62
FRONT_RADIUS = 0.23
FRONT_WIDTH = 0.12
REAR_RADIUS = 0.48
REAR_WIDTH = 0.42
FRONT_AXLE_Y = -1.90
REAR_AXLE_Y = 2.15
FRONT_WHEEL_X = 0.86
REAR_WHEEL_X = 1.11
FRONT_WHEEL_Z = GROUND_Z + FRONT_RADIUS
REAR_WHEEL_Z = GROUND_Z + REAR_RADIUS
TAU = math.tau
MATS: dict[str, bpy.types.Material] = {}

# The two nose pieces and two tail pieces are individually convex.  Keeping
# the joins explicit is preferable to making one concave hull for a long body.
NOSE_PROFILE = [
    (-3.85, 0.055, -0.10, 0.02),
    (-2.00, 0.230, -0.16, 0.20),
    (-0.85, 0.340, -0.18, 0.30),
]
TAIL_PROFILE = [
    (1.35, 0.300, -0.10, 0.32),
    (2.15, 0.240, -0.12, 0.25),
    (2.70, 0.180, -0.08, 0.18),
]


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
        # Blender 4.x and 5.x expose different transparency properties.
        if hasattr(result, "blend_method"):
            result.blend_method = "BLEND"
        if hasattr(result, "surface_render_method"):
            result.surface_render_method = "DITHERED"
    MATS[name] = result
    return result


def make_materials() -> None:
    make_material("Paint_Body", "#D94B32", roughness=0.48, metallic=0.08)
    make_material("Paint_Accent", "#18364B", roughness=0.55, metallic=0.15)
    make_material("Glass_Smoke", "#29434E", roughness=0.16, metallic=0.08, alpha=0.62)
    make_material("Wheel_Rubber", "#121719", roughness=0.96)
    make_material("Wheel_Rim", "#A7B0B2", roughness=0.28, metallic=0.65)
    make_material("Metal_Dark", "#283238", roughness=0.42, metallic=0.68)
    make_material("Metal_Steel", "#B4BEC0", roughness=0.25, metallic=0.80)
    make_material("Decal_White", "#F2E9D8", roughness=0.78)
    make_material("Decal_Ink", "#101820", roughness=0.82)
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
    make_material("Preview_Ground", "#C4CCCE", roughness=0.95)


def fresh_scene() -> bpy.types.Scene:
    # Make repeated invocation in one Blender process deterministic as well as
    # invocation from --factory-startup.  No source asset is read or modified.
    for scene in list(bpy.data.scenes)[1:]:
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
    scene = bpy.context.scene
    scene.name = "Scenario_Top_Fuel_Dragster_Source"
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
    bm.to_mesh(mesh)
    bm.free()
    mesh.update()


def subdivide_surface(obj, cuts: int) -> None:
    """Add a regular particle grid to a closed soft-body panel."""
    if cuts <= 0:
        return
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bmesh.ops.subdivide_edges(
        bm,
        edges=list(bm.edges),
        cuts=cuts,
        use_grid_fill=True,
    )
    bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces))
    bm.to_mesh(obj.data)
    bm.free()
    obj.data.update()


def mesh_object(
    name: str,
    vertices,
    faces,
    target: bpy.types.Collection,
    mat: bpy.types.Material,
    parent=None,
    *,
    location=(0.0, 0.0, 0.0),
    rotation=(0.0, 0.0, 0.0),
    collision: bool = True,
    soft_body: bool = False,
    subdivide: int = 0,
    bevel: float = 0.0,
    smooth: bool = False,
):
    mesh = bpy.data.meshes.new(name + "_Mesh")
    mesh.from_pydata(vertices, [], faces)
    mesh.update()
    recalc_normals(mesh)
    obj = bpy.data.objects.new(name, mesh)
    target.objects.link(obj)
    obj.parent = parent
    obj.location = location
    obj.rotation_euler = rotation
    mesh.materials.append(mat)
    physics_flags(obj, collision=collision, soft_body=soft_body)
    subdivide_surface(obj, subdivide)
    if bevel > 0.0:
        modifier = obj.modifiers.new("Small edge bevel", "BEVEL")
        modifier.width = bevel
        modifier.segments = 1
    for polygon in obj.data.polygons:
        polygon.use_smooth = smooth
    return obj


def box(
    name: str,
    dimensions,
    location,
    target: bpy.types.Collection,
    mat: bpy.types.Material,
    parent=None,
    *,
    rotation=(0.0, 0.0, 0.0),
    collision: bool = True,
    soft_body: bool = False,
    bevel: float = 0.0,
):
    x, y, z = (dimension * 0.5 for dimension in dimensions)
    vertices = [
        (-x, -y, -z),
        (x, -y, -z),
        (x, y, -z),
        (-x, y, -z),
        (-x, -y, z),
        (x, -y, z),
        (x, y, z),
        (-x, y, z),
    ]
    faces = [
        (0, 3, 2, 1),
        (4, 5, 6, 7),
        (0, 1, 5, 4),
        (1, 2, 6, 5),
        (2, 3, 7, 6),
        (3, 0, 4, 7),
    ]
    return mesh_object(
        name,
        vertices,
        faces,
        target,
        mat,
        parent,
        location=location,
        rotation=rotation,
        collision=collision,
        soft_body=soft_body,
        bevel=bevel,
    )


def ring_yz(y: float, half_width: float, z_bottom: float, z_top: float):
    """Eight-point chamfered rectangle in the XZ plane at a Y station."""
    height = z_top - z_bottom
    chamfer = min(half_width * 0.35, height * 0.25)
    return [
        (-half_width + chamfer, y, z_bottom),
        (half_width - chamfer, y, z_bottom),
        (half_width, y, z_bottom + chamfer),
        (half_width, y, z_top - chamfer),
        (half_width - chamfer, y, z_top),
        (-half_width + chamfer, y, z_top),
        (-half_width, y, z_top - chamfer),
        (-half_width, y, z_bottom + chamfer),
    ]


def loft_y(
    name: str,
    sections,
    target: bpy.types.Collection,
    mat: bpy.types.Material,
    parent,
    *,
    collision: bool = True,
    soft_body: bool = False,
    subdivide: int = 0,
):
    """Closed convex loft through chamfered rectangular Y stations."""
    if len(sections) < 2:
        raise ValueError(f"{name} needs at least two sections")
    vertices = []
    for y, half_width, z_bottom, z_top in sections:
        vertices.extend(ring_yz(y, half_width, z_bottom, z_top))
    count = 8
    faces = [
        tuple(reversed(range(count))),
        tuple(range((len(sections) - 1) * count, len(sections) * count)),
    ]
    for section in range(len(sections) - 1):
        for index in range(count):
            following = (index + 1) % count
            faces.append(
                (
                    section * count + index,
                    section * count + following,
                    (section + 1) * count + following,
                    (section + 1) * count + index,
                )
            )
    return mesh_object(
        name,
        vertices,
        faces,
        target,
        mat,
        parent,
        collision=collision,
        soft_body=soft_body,
        subdivide=subdivide,
    )


def side_prism(
    name: str,
    yz_points,
    x_center: float,
    thickness: float,
    target: bpy.types.Collection,
    mat: bpy.types.Material,
    parent,
    *,
    collision: bool = True,
    soft_body: bool = False,
    subdivide: int = 0,
):
    """Extrude one convex YZ polygon along X into a closed solid."""
    count = len(yz_points)
    x0, x1 = x_center - thickness * 0.5, x_center + thickness * 0.5
    vertices = [(x0, y, z) for y, z in yz_points] + [(x1, y, z) for y, z in yz_points]
    faces = [tuple(reversed(range(count))), tuple(range(count, count * 2))]
    for index in range(count):
        following = (index + 1) % count
        faces.append((index, following, count + following, count + index))
    return mesh_object(
        name,
        vertices,
        faces,
        target,
        mat,
        parent,
        collision=collision,
        soft_body=soft_body,
        subdivide=subdivide,
    )


def cylinder(
    name: str,
    radius: float,
    depth: float,
    location,
    target: bpy.types.Collection,
    mat: bpy.types.Material,
    parent=None,
    *,
    rotation=(0.0, 0.0, 0.0),
    vertices: int = 16,
    collision: bool = True,
    soft_body: bool = False,
    smooth: bool = False,
):
    vertices_list = []
    for z in (-depth * 0.5, depth * 0.5):
        for index in range(vertices):
            angle = TAU * index / vertices
            vertices_list.append((radius * math.cos(angle), radius * math.sin(angle), z))
    faces = [tuple(reversed(range(vertices))), tuple(range(vertices, vertices * 2))]
    for index in range(vertices):
        following = (index + 1) % vertices
        faces.append((index, following, vertices + following, vertices + index))
    return mesh_object(
        name,
        vertices_list,
        faces,
        target,
        mat,
        parent,
        location=location,
        rotation=rotation,
        collision=collision,
        soft_body=soft_body,
        smooth=smooth,
    )


def beam(
    name: str,
    start,
    end,
    radius: float,
    target: bpy.types.Collection,
    mat: bpy.types.Material,
    parent=None,
    *,
    vertices: int = 8,
    collision: bool = True,
    soft_body: bool = False,
):
    start, end = Vector(start), Vector(end)
    direction = end - start
    if direction.length < 1e-8:
        raise ValueError(f"Zero-length beam: {name}")
    obj = cylinder(
        name,
        radius,
        direction.length,
        (start + end) * 0.5,
        target,
        mat,
        parent,
        vertices=vertices,
        collision=collision,
        soft_body=soft_body,
        smooth=True,
    )
    obj.rotation_mode = "QUATERNION"
    obj.rotation_quaternion = Vector((0.0, 0.0, 1.0)).rotation_difference(direction.normalized())
    return obj


def torus(
    name: str,
    major_radius: float,
    minor_radius: float,
    location,
    target: bpy.types.Collection,
    mat: bpy.types.Material,
    parent=None,
    *,
    rotation=(0.0, math.pi * 0.5, 0.0),
    major_segments: int = 32,
    minor_segments: int = 6,
    collision: bool = False,
    soft_body: bool = False,
):
    vertices = []
    for major_index in range(major_segments):
        major_angle = TAU * major_index / major_segments
        for minor_index in range(minor_segments):
            minor_angle = TAU * minor_index / minor_segments
            radial = major_radius + minor_radius * math.cos(minor_angle)
            vertices.append(
                (
                    radial * math.cos(major_angle),
                    radial * math.sin(major_angle),
                    minor_radius * math.sin(minor_angle),
                )
            )
    faces = []
    for major_index in range(major_segments):
        next_major = (major_index + 1) % major_segments
        for minor_index in range(minor_segments):
            next_minor = (minor_index + 1) % minor_segments
            faces.append(
                (
                    major_index * minor_segments + minor_index,
                    next_major * minor_segments + minor_index,
                    next_major * minor_segments + next_minor,
                    major_index * minor_segments + next_minor,
                )
            )
    return mesh_object(
        name,
        vertices,
        faces,
        target,
        mat,
        parent,
        location=location,
        rotation=rotation,
        collision=collision,
        soft_body=soft_body,
        smooth=True,
    )


def pane(
    name: str,
    quad,
    thickness: float,
    target: bpy.types.Collection,
    parent,
):
    points = [Vector(point) for point in quad]
    normal = (points[1] - points[0]).cross(points[2] - points[0])
    if normal.length < 1e-8:
        raise RuntimeError(f"Degenerate glass pane: {name}")
    normal.normalize()
    vertices = [tuple(point + normal * thickness * 0.5) for point in points]
    vertices += [tuple(point - normal * thickness * 0.5) for point in points]
    faces = [
        (0, 1, 2, 3),
        (7, 6, 5, 4),
        (0, 4, 5, 1),
        (1, 5, 6, 2),
        (2, 6, 7, 3),
        (3, 7, 4, 0),
    ]
    return mesh_object(
        name,
        vertices,
        faces,
        target,
        MATS["Glass_Smoke"],
        parent,
        collision=False,
        soft_body=False,
    )


def profile_at(profile, y: float):
    """Linearly interpolate (half_width, bottom, top) along a body profile."""
    if y <= profile[0][0]:
        _, width, bottom, top = profile[0]
        return width, bottom, top
    if y >= profile[-1][0]:
        _, width, bottom, top = profile[-1]
        return width, bottom, top
    for first, second in zip(profile, profile[1:]):
        if first[0] <= y <= second[0]:
            factor = (y - first[0]) / (second[0] - first[0])
            return tuple(
                first[index] + factor * (second[index] - first[index])
                for index in range(1, 4)
            )
    raise RuntimeError(f"Y station outside profile: {y}")


def top_ribbon(
    name: str,
    stations,
    half_width: float,
    target: bpy.types.Collection,
    parent,
    mat: bpy.types.Material,
):
    """Thin visual-only ribbon following the nose's changing top height."""
    vertices = []
    for y, z in stations:
        vertices.extend([(-half_width, y, z), (half_width, y, z)])
    faces = []
    for index in range(len(stations) - 1):
        faces.append((index * 2, index * 2 + 1, index * 2 + 3, index * 2 + 2))
    obj = mesh_object(
        name,
        vertices,
        faces,
        target,
        mat,
        parent,
        collision=False,
        soft_body=False,
    )
    modifier = obj.modifiers.new("Visual ribbon thickness", "SOLIDIFY")
    modifier.thickness = 0.004
    modifier.offset = 0.0
    return obj


def side_ribbon(
    name: str,
    stations,
    half_height: float,
    target: bpy.types.Collection,
    parent,
    mat: bpy.types.Material,
):
    """Thin visual-only side stripe; stations are (x, y, z_center)."""
    vertices = []
    for x, y, z in stations:
        vertices.extend([(x, y, z - half_height), (x, y, z + half_height)])
    faces = []
    for index in range(len(stations) - 1):
        faces.append((index * 2, index * 2 + 1, index * 2 + 3, index * 2 + 2))
    obj = mesh_object(
        name,
        vertices,
        faces,
        target,
        mat,
        parent,
        collision=False,
        soft_body=False,
    )
    modifier = obj.modifiers.new("Visual ribbon thickness", "SOLIDIFY")
    modifier.thickness = 0.004
    modifier.offset = 0.0
    return obj


def make_body(body: bpy.types.Collection) -> None:
    root = empty("Body_Root", body)
    root["physics_reference"] = "chassis centre of mass"
    root["forward_axis_blender"] = "-Y"

    # Long, narrow chassis and explicitly convex crossmembers.
    for side, label in ((-1.0, "L"), (1.0, "R")):
        box(
            f"Chassis_Rail_{label}",
            (0.065, 5.60, 0.10),
            (side * 0.22, -0.35, -0.20),
            body,
            MATS["Metal_Dark"],
            root,
        )
    for index, y in enumerate((-2.60, -1.90, -0.80, 0.35, 1.35, 2.15)):
        box(
            f"Chassis_Crossmember_{index:02d}",
            (0.52, 0.075, 0.10),
            (0.0, y, -0.20),
            body,
            MATS["Metal_Dark"],
            root,
        )

    # Two convex shell pieces make the pointed, tapered nose.  These are the
    # selected soft body panels; the underlying rails remain rigid.
    loft_y(
        "Nose_Shell_Front",
        NOSE_PROFILE[:2],
        body,
        MATS["Paint_Body"],
        root,
        soft_body=True,
        subdivide=1,
    )
    loft_y(
        "Nose_Shell_Rear",
        NOSE_PROFILE[1:],
        body,
        MATS["Paint_Body"],
        root,
        soft_body=True,
        subdivide=1,
    )
    box(
        "Nose_Underside",
        (0.38, 2.55, 0.06),
        (0.0, -2.25, -0.19),
        body,
        MATS["Metal_Dark"],
        root,
    )
    box(
        "Nose_Front_Bumper",
        (0.16, 0.10, 0.08),
        (0.0, -3.88, -0.07),
        body,
        MATS["Metal_Dark"],
        root,
        bevel=0.008,
    )

    # White racing ribbons are visual-only and follow the tapered shell.
    top_stations = []
    for y in (-3.55, -2.00, -0.95):
        _, _, top = profile_at(NOSE_PROFILE, y)
        top_stations.append((y, top + 0.008))
    top_ribbon("Nose_Racing_Stripe", top_stations, 0.050, body, root, MATS["Decal_White"])
    for side, label in ((-1.0, "L"), (1.0, "R")):
        stations = []
        for y in (-2.65, -2.00, -0.95):
            width, bottom, top = profile_at(NOSE_PROFILE, y)
            stations.append((side * (width + 0.008), y, (bottom + top) * 0.5))
        side_ribbon(f"Nose_Side_Stripe_{label}", stations, 0.035, body, root, MATS["Decal_White"])

    # Open cockpit: separate floor, bulkheads, and soft outer side panels.
    box(
        "Cockpit_Floor",
        (0.62, 0.95, 0.08),
        (0.0, -0.30, -0.12),
        body,
        MATS["Metal_Dark"],
        root,
    )
    cockpit_points = [(-0.92, -0.14), (0.34, -0.14), (0.34, 0.18), (-0.72, 0.34)]
    accent_points = [(-0.78, -0.07), (0.23, -0.07), (0.23, 0.12), (-0.60, 0.25)]
    for side, label in ((-1.0, "L"), (1.0, "R")):
        side_prism(
            f"Cockpit_Side_{label}",
            cockpit_points,
            side * 0.36,
            0.08,
            body,
            MATS["Paint_Body"],
            root,
            soft_body=True,
            subdivide=1,
        )
        side_prism(
            f"Cockpit_Accent_{label}",
            accent_points,
            side * 0.405,
            0.008,
            body,
            MATS["Paint_Accent"],
            root,
            collision=False,
            soft_body=False,
        )
    box(
        "Cockpit_Front_Bulkhead",
        (0.66, 0.10, 0.26),
        (0.0, -0.91, 0.10),
        body,
        MATS["Paint_Accent"],
        root,
    )
    box(
        "Cockpit_Rear_Bulkhead",
        (0.66, 0.08, 0.24),
        (0.0, 0.34, 0.10),
        body,
        MATS["Paint_Accent"],
        root,
    )
    box(
        "Seat_Base",
        (0.42, 0.40, 0.08),
        (0.0, 0.02, -0.04),
        body,
        MATS["Metal_Dark"],
        root,
        bevel=0.015,
    )
    box(
        "Seat_Back",
        (0.42, 0.08, 0.40),
        (0.0, 0.23, 0.18),
        body,
        MATS["Paint_Accent"],
        root,
        rotation=(math.radians(-10.0), 0.0, 0.0),
        bevel=0.015,
    )
    box(
        "Dashboard",
        (0.56, 0.10, 0.10),
        (0.0, -0.78, 0.28),
        body,
        MATS["Paint_Accent"],
        root,
    )
    for index, x in enumerate((-0.16, 0.0, 0.16)):
        cylinder(
            f"Dashboard_Gauge_{index:02d}",
            0.035,
            0.008,
            (x, -0.838, 0.30),
            body,
            MATS["Decal_White"],
            root,
            rotation=(math.pi * 0.5, 0.0, 0.0),
            vertices=16,
            collision=False,
            soft_body=False,
        )
    beam(
        "Steering_Column",
        (0.0, -0.48, 0.10),
        (0.0, -0.68, 0.38),
        0.025,
        body,
        MATS["Metal_Steel"],
        root,
    )
    torus(
        "Steering_Wheel",
        0.12,
        0.016,
        (0.0, -0.70, 0.42),
        body,
        MATS["Metal_Dark"],
        root,
        rotation=(math.pi * 0.5, 0.0, 0.0),
        major_segments=24,
        minor_segments=6,
        collision=False,
        soft_body=False,
    )
    cylinder(
        "Steering_Hub",
        0.035,
        0.05,
        (0.0, -0.70, 0.42),
        body,
        MATS["Metal_Steel"],
        root,
        rotation=(math.pi * 0.5, 0.0, 0.0),
        vertices=12,
        collision=False,
        soft_body=False,
    )
    pane(
        "Windshield",
        [
            (-0.29, -0.98, 0.29),
            (0.29, -0.98, 0.29),
            (0.29, -0.84, 0.56),
            (-0.29, -0.84, 0.56),
        ],
        0.012,
        body,
        root,
    )

    # Separate roll-hoop beams avoid a concave collision hull around the
    # open cockpit.
    for side, label in ((-1.0, "L"), (1.0, "R")):
        beam(
            f"Roll_Hoop_Upright_{label}",
            (side * 0.30, 0.30, 0.05),
            (side * 0.30, 0.38, 0.66),
            0.035,
            body,
            MATS["Metal_Steel"],
            root,
        )
    beam(
        "Roll_Hoop_Top",
        (-0.30, 0.38, 0.66),
        (0.30, 0.38, 0.66),
        0.035,
        body,
        MATS["Metal_Steel"],
        root,
    )

    # Exposed V8, cylinder heads, blower, and intake scoop.
    box(
        "Engine_Block",
        (0.58, 0.72, 0.42),
        (0.0, 0.85, 0.20),
        body,
        MATS["Metal_Dark"],
        root,
        bevel=0.015,
    )
    box(
        "Engine_Belly",
        (0.46, 0.58, 0.16),
        (0.0, 0.85, -0.08),
        body,
        MATS["Metal_Dark"],
        root,
    )
    for side, label in ((-1.0, "L"), (1.0, "R")):
        box(
            f"Cylinder_Head_{label}",
            (0.22, 0.72, 0.24),
            (side * 0.37, 0.85, 0.28),
            body,
            MATS["Metal_Steel"],
            root,
            bevel=0.012,
        )
        box(
            f"Valve_Cover_{label}",
            (0.20, 0.62, 0.08),
            (side * 0.38, 0.85, 0.43),
            body,
            MATS["Paint_Accent"],
            root,
            bevel=0.012,
        )
    box(
        "Supercharger_Case",
        (0.52, 0.48, 0.24),
        (0.0, 0.85, 0.65),
        body,
        MATS["Metal_Steel"],
        root,
        bevel=0.018,
    )
    box(
        "Intake_Scoop",
        (0.42, 0.36, 0.16),
        (0.0, 0.72, 0.86),
        body,
        MATS["Paint_Accent"],
        root,
        bevel=0.018,
    )
    box(
        "Intake_Mouth",
        (0.30, 0.025, 0.10),
        (0.0, 0.525, 0.86),
        body,
        MATS["Decal_Ink"],
        root,
        collision=False,
        soft_body=False,
    )
    cylinder(
        "Engine_Front_Pulley",
        0.12,
        0.08,
        (0.0, 0.43, 0.25),
        body,
        MATS["Metal_Dark"],
        root,
        rotation=(math.pi * 0.5, 0.0, 0.0),
        vertices=20,
    )

    # Four headers per bank, each made from convex tube segments.
    for side, label in ((-1.0, "L"), (1.0, "R")):
        for index in range(4):
            y = 0.58 + index * 0.18
            start = (side * 0.48, y, 0.28)
            middle = (side * 0.68, y + 0.05, 0.12)
            end = (side * 0.72, y + 0.35, -0.08)
            beam(
                f"Exhaust_{label}_{index:02d}_A",
                start,
                middle,
                0.035,
                body,
                MATS["Metal_Steel"],
                root,
            )
            beam(
                f"Exhaust_{label}_{index:02d}_B",
                middle,
                end,
                0.035,
                body,
                MATS["Metal_Steel"],
                root,
            )

    # Narrow rear body and fuel tank behind the exposed engine.
    loft_y(
        "Tail_Shell_Front",
        TAIL_PROFILE[:2],
        body,
        MATS["Paint_Body"],
        root,
        soft_body=True,
        subdivide=1,
    )
    loft_y(
        "Tail_Shell_Rear",
        TAIL_PROFILE[1:],
        body,
        MATS["Paint_Body"],
        root,
        soft_body=True,
        subdivide=1,
    )
    box(
        "Fuel_Tank",
        (0.38, 0.58, 0.20),
        (0.0, 1.52, 0.38),
        body,
        MATS["Paint_Accent"],
        root,
        bevel=0.025,
    )

    # Axles and suspension links are body structure, not driving-wheel GLBs.
    cylinder(
        "Front_Axle",
        0.045,
        1.45,
        (0.0, FRONT_AXLE_Y, FRONT_WHEEL_Z),
        body,
        MATS["Metal_Dark"],
        root,
        rotation=(0.0, math.pi * 0.5, 0.0),
        vertices=12,
    )
    cylinder(
        "Rear_Axle",
        0.09,
        1.75,
        (0.0, REAR_AXLE_Y, REAR_WHEEL_Z),
        body,
        MATS["Metal_Dark"],
        root,
        rotation=(0.0, math.pi * 0.5, 0.0),
        vertices=16,
    )
    box(
        "Differential",
        (0.34, 0.32, 0.28),
        (0.0, REAR_AXLE_Y, REAR_WHEEL_Z),
        body,
        MATS["Metal_Dark"],
        root,
        bevel=0.02,
    )
    for side, label in ((-1.0, "L"), (1.0, "R")):
        for index, y in enumerate((FRONT_AXLE_Y - 0.20, FRONT_AXLE_Y + 0.20)):
            beam(
                f"Front_Suspension_{label}_{index}",
                (side * 0.22, y, -0.18),
                (side * FRONT_WHEEL_X, FRONT_AXLE_Y, FRONT_WHEEL_Z),
                0.035,
                body,
                MATS["Metal_Steel"],
                root,
            )
        for index, y in enumerate((1.65, 2.45)):
            beam(
                f"Rear_Suspension_{label}_{index}",
                (side * 0.25, y, -0.18),
                (side * 1.05, REAR_AXLE_Y, REAR_WHEEL_Z),
                0.04,
                body,
                MATS["Metal_Steel"],
                root,
            )

    # Rear wing: supports are rigid structure, while the wing and endplates
    # are deliberately visual-only for the engine-neutral harness.
    for side, label in ((-1.0, "L"), (1.0, "R")):
        beam(
            f"Rear_Wing_Support_{label}",
            (side * 0.30, 1.72, 0.30),
            (side * 0.30, 2.34, 0.94),
            0.035,
            body,
            MATS["Metal_Steel"],
            root,
        )
    wing_rotation = (math.radians(-8.0), 0.0, 0.0)
    box(
        "Rear_Wing_Main",
        (2.15, 0.62, 0.055),
        (0.0, 2.35, 1.02),
        body,
        MATS["Paint_Accent"],
        root,
        rotation=wing_rotation,
        collision=False,
        soft_body=False,
        bevel=0.012,
    )
    for side, label in ((-1.0, "L"), (1.0, "R")):
        box(
            f"Rear_Wing_Endplate_{label}",
            (0.045, 0.68, 0.36),
            (side * 1.075, 2.35, 1.02),
            body,
            MATS["Paint_Body"],
            root,
            collision=False,
            soft_body=False,
            bevel=0.008,
        )
    box(
        "Rear_Wing_Stripe",
        (1.85, 0.07, 0.008),
        (0.0, 2.35, 1.055),
        body,
        MATS["Decal_White"],
        root,
        rotation=wing_rotation,
        collision=False,
        soft_body=False,
    )

    # Small visual lamps and grille details.
    for side, label in ((-1.0, "L"), (1.0, "R")):
        cylinder(
            f"Headlamp_{label}",
            0.022,
            0.018,
            (side * 0.035, -3.865, -0.02),
            body,
            MATS["Lamp_Headlight"],
            root,
            rotation=(math.pi * 0.5, 0.0, 0.0),
            vertices=12,
            collision=False,
            soft_body=False,
        )
        box(
            f"Taillight_{label}",
            (0.10, 0.025, 0.07),
            (side * 0.09, 2.715, 0.12),
            body,
            MATS["Lamp_Taillight"],
            root,
            collision=False,
            soft_body=False,
        )
    box(
        "Nose_Grille",
        (0.08, 0.015, 0.05),
        (0.0, -3.865, -0.06),
        body,
        MATS["Decal_Ink"],
        root,
        collision=False,
        soft_body=False,
    )


def make_tire(
    wheel: bpy.types.Collection,
    root,
    label: str,
    radius: float,
    width: float,
    rim_radius: float,
    segments: int,
):
    """Revolved slick with a flat tread and an exact outer radius/width."""
    half_width = width * 0.5
    # Cross-section in (axial X, radial) coordinates.  The last-to-first
    # connection forms the inner cylindrical surface around the rim.
    profile = [
        (-half_width, rim_radius),
        (-half_width, radius * 0.88),
        (-width * 0.38, radius),
        (width * 0.38, radius),
        (half_width, radius * 0.88),
        (half_width, rim_radius),
    ]
    vertices = []
    for axial, radial in profile:
        for index in range(segments):
            angle = TAU * index / segments
            vertices.append((axial, radial * math.cos(angle), radial * math.sin(angle)))
    faces = []
    profile_count = len(profile)
    for profile_index in range(profile_count):
        next_profile = (profile_index + 1) % profile_count
        for index in range(segments):
            following = (index + 1) % segments
            faces.append(
                (
                    profile_index * segments + index,
                    profile_index * segments + following,
                    next_profile * segments + following,
                    next_profile * segments + index,
                )
            )
    return mesh_object(
        f"Tire_{label}",
        vertices,
        faces,
        wheel,
        MATS["Wheel_Rubber"],
        root,
        collision=False,
        soft_body=True,
        smooth=True,
    )


def make_wheel(
    wheel: bpy.types.Collection,
    label: str,
    radius: float,
    width: float,
    rim_radius: float,
    segments: int,
    spoke_count: int,
):
    root = empty(f"Wheel_{label}_Root", wheel)
    root["axle_axis"] = "local X"
    root["radius_m"] = radius
    root["width_m"] = width
    make_tire(wheel, root, label, radius, width, rim_radius, segments)

    # The barrel and hub are convex rigid pieces.  Thin torus lips and visual
    # details are non-soft; no concave torus is used as a collision proxy.
    cylinder(
        f"Rim_Barrel_{label}",
        rim_radius * 0.96,
        width * 0.70,
        (0.0, 0.0, 0.0),
        wheel,
        MATS["Wheel_Rim"],
        root,
        rotation=(0.0, math.pi * 0.5, 0.0),
        vertices=segments,
        collision=True,
        soft_body=False,
        smooth=True,
    )
    cylinder(
        f"Wheel_Hub_{label}",
        rim_radius * 0.34,
        width * 0.82,
        (0.0, 0.0, 0.0),
        wheel,
        MATS["Metal_Dark"],
        root,
        rotation=(0.0, math.pi * 0.5, 0.0),
        vertices=16,
        collision=True,
        soft_body=False,
    )
    for side, side_label in ((-1.0, "L"), (1.0, "R")):
        torus(
            f"Rim_Lip_{label}_{side_label}",
            rim_radius * 0.91,
            0.012 if label == "Front" else 0.025,
            (side * width * 0.40, 0.0, 0.0),
            wheel,
            MATS["Wheel_Rim"],
            root,
            major_segments=segments,
            minor_segments=6,
            collision=False,
            soft_body=False,
        )
        cap_depth = 0.018
        cylinder(
            f"HubCap_{label}_{side_label}",
            rim_radius * 0.22,
            cap_depth,
            (side * (width * 0.5 - cap_depth * 0.5), 0.0, 0.0),
            wheel,
            MATS["Metal_Steel"],
            root,
            rotation=(0.0, math.pi * 0.5, 0.0),
            vertices=16,
            collision=True,
            soft_body=False,
        )
        for index in range(spoke_count):
            angle = TAU * index / spoke_count
            radial_center = rim_radius * 0.50
            box(
                f"Rim_Spoke_{label}_{side_label}_{index:02d}",
                (0.018 if label == "Front" else 0.024, rim_radius, 0.028 if label == "Front" else 0.045),
                (
                    side * width * 0.36,
                    radial_center * math.cos(angle),
                    radial_center * math.sin(angle),
                ),
                wheel,
                MATS["Wheel_Rim"] if index % 2 == 0 else MATS["Metal_Steel"],
                root,
                rotation=(angle, 0.0, 0.0),
                collision=True,
                soft_body=False,
                bevel=0.003,
            )
    return root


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
        export_animations=False,
        export_cameras=False,
        export_lights=False,
        export_extras=True,
        export_draco_mesh_compression_enable=False,
    )
    if not path.is_file() or path.stat().st_size == 0:
        raise RuntimeError(f"Exporter did not create a nonempty {path}")
    print(f"EXPORTED {path.relative_to(ROOT)} ({path.stat().st_size} bytes)")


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
    target = Vector((0.0, 0.0, 0.10))
    camera.rotation_euler = (target - camera.location).to_track_quat("-Z", "Y").to_euler()
    camera_data.type = "ORTHO"
    camera_data.ortho_scale = 8.6
    camera_data.clip_end = 500.0
    return preview


def make_preview_scene(
    source_scene: bpy.types.Scene,
    preview: bpy.types.Collection,
    body: bpy.types.Collection,
    front_wheel: bpy.types.Collection,
    rear_wheel: bpy.types.Collection,
):
    preview_scene = bpy.data.scenes.new("Scenario_Top_Fuel_Dragster_Preview")
    preview_scene.unit_settings.system = "METRIC"
    preview_scene.unit_settings.scale_length = 1.0
    preview_scene.unit_settings.length_unit = "METERS"
    preview_scene.collection.children.link(preview)

    body_instance = empty("Preview_Body", preview)
    body_instance.instance_type = "COLLECTION"
    body_instance.instance_collection = body
    for label, x, y, z, wheel in (
        ("Front_L", -FRONT_WHEEL_X, FRONT_AXLE_Y, FRONT_WHEEL_Z, front_wheel),
        ("Front_R", FRONT_WHEEL_X, FRONT_AXLE_Y, FRONT_WHEEL_Z, front_wheel),
        ("Rear_L", -REAR_WHEEL_X, REAR_AXLE_Y, REAR_WHEEL_Z, rear_wheel),
        ("Rear_R", REAR_WHEEL_X, REAR_AXLE_Y, REAR_WHEEL_Z, rear_wheel),
    ):
        instance = empty(f"PreviewWheel_{label}", preview, (x, y, z))
        instance.instance_type = "COLLECTION"
        instance.instance_collection = wheel

    preview_scene.camera = bpy.data.objects["Preview_Camera"]
    world = bpy.data.worlds.new("Preview_World")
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
    preview_scene.display.shading.show_specular_highlight = True
    preview_scene.display.shading.background_type = "VIEWPORT"
    preview_scene.display.shading.background_color = (0.055, 0.075, 0.09)
    preview_scene.display.shading.studiolight_intensity = 1.15
    preview_scene.view_settings.view_transform = "Standard"
    preview_scene.view_settings.look = "None"
    preview_scene.view_settings.exposure = 0.0
    preview_scene.render.resolution_x = 1400
    preview_scene.render.resolution_y = 900
    preview_scene.render.resolution_percentage = 100
    preview_scene.render.image_settings.file_format = "PNG"
    preview_scene.render.image_settings.color_mode = "RGB"
    preview_scene.render.image_settings.color_depth = "8"
    preview_scene.render.filepath = str(PREVIEW_PNG)
    preview_scene.render.film_transparent = False
    bpy.context.window.scene = preview_scene
    PREVIEW_PNG.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.render.render(write_still=True, scene=preview_scene.name)
    if not PREVIEW_PNG.is_file() or PREVIEW_PNG.stat().st_size == 0:
        raise RuntimeError(f"Workbench render did not create {PREVIEW_PNG}")
    print(f"RENDERED {PREVIEW_PNG.relative_to(ROOT)} ({PREVIEW_PNG.stat().st_size} bytes)")
    return preview_scene


def collection_bounds(target: bpy.types.Collection):
    bpy.context.view_layer.update()
    points = []
    for obj in target.all_objects:
        if obj.type != "MESH":
            continue
        for vertex in obj.data.vertices:
            points.append(obj.matrix_world @ vertex.co)
    if not points:
        raise RuntimeError(f"No mesh bounds in {target.name}")
    minimum = [min(point[axis] for point in points) for axis in range(3)]
    maximum = [max(point[axis] for point in points) for axis in range(3)]
    return minimum, maximum


def assert_flags(obj, collision: bool, soft_body: bool) -> None:
    assert obj["racetral_collision"] == collision, obj.name
    assert obj["racetral_soft_body"] == soft_body, obj.name


def validate_asset(
    body: bpy.types.Collection,
    front_wheel: bpy.types.Collection,
    rear_wheel: bpy.types.Collection,
) -> None:
    body_meshes = {obj.name: obj for obj in body.all_objects if obj.type == "MESH"}
    soft_panels = {
        "Nose_Shell_Front",
        "Nose_Shell_Rear",
        "Cockpit_Side_L",
        "Cockpit_Side_R",
        "Tail_Shell_Front",
        "Tail_Shell_Rear",
    }
    for name in soft_panels:
        assert_flags(body_meshes[name], True, True)
    rigid_parts = {
        "Chassis_Rail_L",
        "Chassis_Rail_R",
        "Engine_Block",
        "Supercharger_Case",
        "Rear_Wing_Support_L",
        "Rear_Wing_Support_R",
        "Front_Axle",
        "Rear_Axle",
    }
    for name in rigid_parts:
        assert_flags(body_meshes[name], True, False)
    visual_only = {
        "Nose_Racing_Stripe",
        "Nose_Side_Stripe_L",
        "Nose_Side_Stripe_R",
        "Windshield",
        "Rear_Wing_Main",
        "Rear_Wing_Endplate_L",
        "Rear_Wing_Endplate_R",
        "Rear_Wing_Stripe",
        "Headlamp_L",
        "Headlamp_R",
        "Taillight_L",
        "Taillight_R",
    }
    for name in visual_only:
        assert_flags(body_meshes[name], False, False)
    for obj in body_meshes.values():
        assert "racetral_collision" in obj and "racetral_soft_body" in obj, obj.name
        assert not obj.name.startswith(("Tire_", "Rim_", "Wheel_", "HubCap_")), obj.name

    for wheel, label, radius, width in (
        (front_wheel, "Front", FRONT_RADIUS, FRONT_WIDTH),
        (rear_wheel, "Rear", REAR_RADIUS, REAR_WIDTH),
    ):
        meshes = [obj for obj in wheel.all_objects if obj.type == "MESH"]
        tire = next(obj for obj in meshes if obj.name == f"Tire_{label}")
        assert_flags(tire, False, True)
        for obj in meshes:
            assert "racetral_collision" in obj and "racetral_soft_body" in obj, obj.name
            if obj != tire:
                assert obj["racetral_soft_body"] == False, obj.name
        points = [vertex.co for vertex in tire.data.vertices]
        minimum = [min(point[axis] for point in points) for axis in range(3)]
        maximum = [max(point[axis] for point in points) for axis in range(3)]
        assert abs((maximum[0] - minimum[0]) - width) < 1e-6, label
        assert abs((maximum[1] - minimum[1]) - radius * 2.0) < 1e-6, label
        assert abs((maximum[2] - minimum[2]) - radius * 2.0) < 1e-6, label
        root = wheel.objects.get(f"Wheel_{label}_Root")
        assert root is not None and root.location.length < 1e-8


def print_summary(
    body: bpy.types.Collection,
    front_wheel: bpy.types.Collection,
    rear_wheel: bpy.types.Collection,
) -> None:
    body_min, body_max = collection_bounds(body)
    front_min, front_max = collection_bounds(front_wheel)
    rear_min, rear_max = collection_bounds(rear_wheel)
    summary = {
        "units": "metres",
        "blender_coordinates": "Z up, -Y forward",
        "gltf_coordinates": "Y up, -Z forward",
        "body_origin": "chassis physics reference near centre of mass at (0, 0, 0)",
        "preview_ground_z": GROUND_Z,
        "wheelbase_m": REAR_AXLE_Y - FRONT_AXLE_Y,
        "front_wheel": {
            "radius_m": FRONT_RADIUS,
            "width_m": FRONT_WIDTH,
            "center_blender": [FRONT_WHEEL_X, FRONT_AXLE_Y, FRONT_WHEEL_Z],
            "bounds_blender": [front_min, front_max],
        },
        "rear_wheel": {
            "radius_m": REAR_RADIUS,
            "width_m": REAR_WIDTH,
            "center_blender": [REAR_WHEEL_X, REAR_AXLE_Y, REAR_WHEEL_Z],
            "bounds_blender": [rear_min, rear_max],
        },
        "body_bounds_blender": [body_min, body_max],
        "body_mesh_names": sorted(obj.name for obj in body.all_objects if obj.type == "MESH"),
        "front_wheel_mesh_names": sorted(obj.name for obj in front_wheel.all_objects if obj.type == "MESH"),
        "rear_wheel_mesh_names": sorted(obj.name for obj in rear_wheel.all_objects if obj.type == "MESH"),
    }
    print("SCENARIO_ASSET_SUMMARY " + json.dumps(summary, sort_keys=True))


def main() -> None:
    source_scene = fresh_scene()
    make_materials()
    body = collection("Body", source_scene)
    front_wheel = collection("Wheel_Front", source_scene)
    rear_wheel = collection("Wheel_Rear", source_scene)
    make_body(body)
    make_wheel(front_wheel, "Front", FRONT_RADIUS, FRONT_WIDTH, 0.135, 32, 8)
    make_wheel(rear_wheel, "Rear", REAR_RADIUS, REAR_WIDTH, 0.275, 48, 6)

    # Export from the source scene before creating the preview scene.
    bpy.context.window.scene = source_scene
    export_collection(body, BODY_GLB)
    export_collection(front_wheel, FRONT_WHEEL_GLB)
    export_collection(rear_wheel, REAR_WHEEL_GLB)
    validate_asset(body, front_wheel, rear_wheel)
    print_summary(body, front_wheel, rear_wheel)

    preview = make_preview_collection()
    preview_scene = make_preview_scene(source_scene, preview, body, front_wheel, rear_wheel)
    # Leave the editable file opening on the assembled preview.  The source
    # scene remains available for editing and repeatable collection exports.
    bpy.context.window.scene = preview_scene
    BLEND_PATH.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.wm.save_as_mainfile(filepath=str(BLEND_PATH))
    bpy.ops.file.make_paths_relative()
    bpy.ops.wm.save_as_mainfile(filepath=str(BLEND_PATH))
    if not BLEND_PATH.is_file() or BLEND_PATH.stat().st_size == 0:
        raise RuntimeError(f"Blender did not save {BLEND_PATH}")
    print(f"SAVED {BLEND_PATH.relative_to(ROOT)} ({BLEND_PATH.stat().st_size} bytes)")
    print("SCENARIO_DRAGSTER_BUILD_OK")


if __name__ == "__main__":
    main()
