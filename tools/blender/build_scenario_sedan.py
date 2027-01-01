"""Build the engine-neutral 1970s sedan scenario asset.

Run from the project root through the shared Blender launcher::

    source tools/blender_env.sh
    racetral_blender -b --factory-startup --python-exit-code 1 \
        --python tools/blender/build_scenario_sedan.py

The source scene is named ``Scenario_Sedan_Source`` and contains the editable
``Body`` and ``Wheel`` collections.  ``Scenario_Sedan_Preview`` contains a
``Preview`` collection and collection instances of those two assets, so the
source meshes remain at their physics origins and are never duplicated into
the runtime GLBs.  All dimensions are metres.  Blender authors Z-up with -Y
forward; the glTF exporter performs the usual Y-up conversion.

The body origin is the chassis centre-of-mass reference, not the ground.  In
this asset the preview ground is at Blender Z=-0.72 and the wheel centres are
at Z=-0.36.  The wheel collection is centred at its own origin, with its axle
on local X, a 0.36 m outer radius, and a 0.24 m overall width.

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
BLEND_PATH = ROOT / "assets/blender/scenarios/sedan_1970s.blend"
BODY_GLB = ROOT / "assets/models/scenarios/sedan_1970s/body.glb"
WHEEL_GLB = ROOT / "assets/models/scenarios/sedan_1970s/wheel.glb"
PREVIEW_PNG = ROOT / "docs/renders/scenario_sedan_1970s.png"

# Body/chassis reference and preview layout, in Blender coordinates.
GROUND_Z = -0.72
WHEEL_RADIUS = 0.36
WHEEL_WIDTH = 0.24
WHEEL_Z = -0.36
WHEEL_X = 0.89
WHEEL_Y = 1.50
TAU = math.tau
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
        # Blender 4.x and 5.x expose different transparency properties.
        if hasattr(result, "blend_method"):
            result.blend_method = "BLEND"
        if hasattr(result, "surface_render_method"):
            result.surface_render_method = "DITHERED"
    MATS[name] = result
    return result


def make_materials() -> None:
    make_material("Paint_Body", "#82B0B5", roughness=0.52, metallic=0.08)
    make_material("Paint_Accent", "#3E565B", roughness=0.58, metallic=0.12)
    make_material("Glass_Smoke", "#29464F", roughness=0.16, metallic=0.08, alpha=0.62)
    make_material("Wheel_Rubber", "#151A1C", roughness=0.96)
    make_material("Wheel_Rim", "#9AA3A0", roughness=0.28, metallic=0.65)
    make_material("Metal_Dark", "#303A3D", roughness=0.42, metallic=0.68)
    make_material("Metal_Steel", "#A0AAA8", roughness=0.25, metallic=0.80)
    make_material("Decal_White", "#E9E2D0", roughness=0.78)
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
    scene.name = "Scenario_Sedan_Source"
    scene.unit_settings.system = "METRIC"
    scene.unit_settings.scale_length = 1.0
    scene.render.fps = 60
    return scene


def collection(name: str, scene: bpy.types.Scene) -> bpy.types.Collection:
    result = bpy.data.collections.new(name)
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
    """Subdivide a closed panel surface without joining any panel objects."""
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
    obj.location = location
    obj.rotation_euler = rotation
    if parent is not None:
        obj.parent = parent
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
    subdivide: int = 0,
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
        subdivide=subdivide,
        bevel=bevel,
    )


def slab(
    name: str,
    half_width: float,
    y_front: float,
    y_rear: float,
    bottom_front: float,
    bottom_rear: float,
    top_front: float,
    top_rear: float,
    target: bpy.types.Collection,
    mat: bpy.types.Material,
    parent,
    *,
    soft_body: bool = True,
    subdivide: int = 2,
):
    """A closed, slightly tapered horizontal panel with a convex hull."""
    vertices = [
        (-half_width, y_front, bottom_front),
        (half_width, y_front, bottom_front),
        (half_width, y_rear, bottom_rear),
        (-half_width, y_rear, bottom_rear),
        (-half_width, y_front, top_front),
        (half_width, y_front, top_front),
        (half_width, y_rear, top_rear),
        (-half_width, y_rear, top_rear),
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
        collision=True,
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
    soft_body: bool = True,
    subdivide: int = 1,
):
    """Extrude one convex YZ panel polygon along X into a closed solid."""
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
        collision=True,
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
    bevel: float = 0.0,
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
        bevel=bevel,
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
    major_segments: int = 24,
    minor_segments: int = 6,
    collision: bool = True,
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
    normal = (points[1] - points[0]).cross(points[2] - points[0]).normalized()
    if normal.length < 0.5:
        raise RuntimeError(f"Degenerate glass pane: {name}")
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


def arch_trim(
    name: str,
    side: float,
    center_y: float,
    target: bpy.types.Collection,
    parent,
):
    """One non-collision curved trim mesh around a wheel opening."""
    x = side * 0.925
    rings = []
    for index in range(9):
        angle = math.pi * index / 8.0
        radial_y, radial_z = math.cos(angle), math.sin(angle)
        y = center_y + 0.43 * radial_y
        z = WHEEL_Z + 0.43 * radial_z
        ring = []
        for x_offset, radial_offset in (
            (-0.014, -0.014),
            (0.014, -0.014),
            (0.014, 0.014),
            (-0.014, 0.014),
        ):
            ring.append((x + x_offset, y + radial_offset * radial_y, z + radial_offset * radial_z))
        rings.append(ring)
    vertices = [vertex for ring in rings for vertex in ring]
    faces = []
    for index in range(8):
        for corner in range(4):
            following = (corner + 1) % 4
            faces.append(
                (
                    index * 4 + corner,
                    index * 4 + following,
                    (index + 1) * 4 + following,
                    (index + 1) * 4 + corner,
                )
            )
    faces.extend([(3, 2, 1, 0), (32, 33, 34, 35)])
    return mesh_object(
        name,
        vertices,
        faces,
        target,
        MATS["Metal_Dark"],
        parent,
        collision=False,
        soft_body=False,
    )


def make_body(body: bpy.types.Collection):
    root = empty("Sedan1970s_Body_Root", body)
    root["asset_type"] = "vehicle_body"
    root["forward_axis"] = "-Y"
    root["up_axis"] = "Z"
    root["game_forward_axis"] = "-Z"
    root["game_up_axis"] = "Y"
    root["units"] = "metres"
    root["origin_reference"] = "chassis centre of mass"
    root["ground_z"] = GROUND_Z
    root["wheel_radius"] = WHEEL_RADIUS
    root["wheel_width"] = WHEEL_WIDTH
    root["wheelbase"] = WHEEL_Y * 2.0
    root["track_width"] = WHEEL_X * 2.0
    root["collision_layout"] = "separate convex panels; wheel arches split into convex pieces"

    # Rigid ladder structure.  These pieces deliberately remain rigid while
    # the visible body skins below are independent deformable panels.
    box("Chassis_Floor", (1.58, 4.55, 0.14), (0.0, 0.0, -0.43), body, MATS["Metal_Dark"], root, bevel=0.015)
    for side, label in ((-1.0, "L"), (1.0, "R")):
        box(f"Frame_Rail_{label}", (0.10, 4.65, 0.12), (side * 0.62, 0.0, -0.50), body, MATS["Metal_Dark"], root, bevel=0.010)
    for index, y in enumerate((-WHEEL_Y, 0.0, WHEEL_Y)):
        box(f"Frame_Crossmember_{index}", (1.30, 0.10, 0.10), (0.0, y, -0.50), body, MATS["Metal_Dark"], root, bevel=0.008)
    box("Cabin_Floor", (1.40, 1.90, 0.10), (0.0, 0.10, -0.31), body, MATS["Metal_Dark"], root, bevel=0.012)

    # Each side is assembled from convex pieces.  In particular, the wheel
    # openings are not concave collision meshes: the upper arch and its two
    # shoulders are separate panels, leaving the opening empty.
    for side, label in ((-1.0, "L"), (1.0, "R")):
        x_center = side * 0.86
        side_prism(
            f"Front_Fender_Nose_{label}",
            [(-2.46, -0.34), (-1.98, -0.34), (-1.98, 0.24), (-2.46, 0.20)],
            x_center,
            0.10,
            body,
            MATS["Paint_Body"],
            root,
        )
        side_prism(
            f"Front_Fender_Arch_{label}",
            [(-1.98, 0.08), (-1.02, 0.08), (-1.02, 0.24), (-1.98, 0.24)],
            x_center,
            0.10,
            body,
            MATS["Paint_Body"],
            root,
        )
        side_prism(
            f"Front_Fender_ArchShoulderFront_{label}",
            [(-1.98, -0.02), (-1.90, -0.02), (-1.90, 0.08), (-1.98, 0.08)],
            x_center,
            0.10,
            body,
            MATS["Paint_Body"],
            root,
        )
        side_prism(
            f"Front_Fender_ArchShoulderRear_{label}",
            [(-1.10, -0.02), (-1.02, -0.02), (-1.02, 0.08), (-1.10, 0.08)],
            x_center,
            0.10,
            body,
            MATS["Paint_Body"],
            root,
        )
        side_prism(
            f"Front_Fender_Rear_{label}",
            [(-1.02, -0.34), (-0.82, -0.34), (-0.82, 0.24), (-1.02, 0.22)],
            x_center,
            0.10,
            body,
            MATS["Paint_Body"],
            root,
        )
        side_prism(
            f"Door_Outer_Front_{label}",
            [(-0.82, -0.34), (0.08, -0.34), (0.08, 0.22), (-0.82, 0.22)],
            x_center,
            0.10,
            body,
            MATS["Paint_Body"],
            root,
            subdivide=2,
        )
        side_prism(
            f"Door_Outer_Rear_{label}",
            [(0.14, -0.34), (1.02, -0.34), (1.02, 0.22), (0.14, 0.22)],
            x_center,
            0.10,
            body,
            MATS["Paint_Body"],
            root,
            subdivide=2,
        )
        side_prism(
            f"Rear_Fender_Arch_{label}",
            [(1.02, 0.08), (1.98, 0.08), (1.98, 0.24), (1.02, 0.24)],
            x_center,
            0.10,
            body,
            MATS["Paint_Body"],
            root,
        )
        side_prism(
            f"Rear_Fender_ArchShoulderFront_{label}",
            [(1.02, -0.02), (1.10, -0.02), (1.10, 0.08), (1.02, 0.08)],
            x_center,
            0.10,
            body,
            MATS["Paint_Body"],
            root,
        )
        side_prism(
            f"Rear_Fender_ArchShoulderRear_{label}",
            [(1.90, -0.02), (1.98, -0.02), (1.98, 0.08), (1.90, 0.08)],
            x_center,
            0.10,
            body,
            MATS["Paint_Body"],
            root,
        )
        side_prism(
            f"Rear_Quarter_{label}",
            [(1.98, -0.34), (2.46, -0.34), (2.46, 0.20), (1.98, 0.24)],
            x_center,
            0.10,
            body,
            MATS["Paint_Body"],
            root,
        )
        arch_trim(f"Fender_Arch_Trim_Front_{label}", side, -WHEEL_Y, body, root)
        arch_trim(f"Fender_Arch_Trim_Rear_{label}", side, WHEEL_Y, body, root)

        # Door seams, handles, and stripes are visual details, not extra
        # colliders.  The underlying door meshes remain separate soft panels.
        for seam_name, y in (("Front", -0.82), ("MiddleFront", 0.08), ("MiddleRear", 0.14), ("Rear", 1.02)):
            box(
                f"Door_Seam_{seam_name}_{label}",
                (0.014, 0.018, 0.54),
                (side * 0.916, y, -0.06),
                body,
                MATS["Paint_Accent"],
                root,
                collision=False,
                soft_body=False,
            )
        for door_name, y in (("Front", -0.37), ("Rear", 0.58)):
            box(
                f"Door_Handle_{door_name}_{label}",
                (0.025, 0.16, 0.035),
                (side * 0.925, y + 0.20, 0.12),
                body,
                MATS["Metal_Steel"],
                root,
                collision=False,
                soft_body=False,
                bevel=0.006,
            )
            box(
                f"Side_Stripe_{door_name}_{label}",
                (0.012, 0.82 if door_name == "Front" else 0.80, 0.035),
                (side * 0.916, y, -0.22),
                body,
                MATS["Decal_White"],
                root,
                collision=False,
                soft_body=False,
            )
        box(
            f"Side_Badge_Front_{label}",
            (0.014, 0.22, 0.07),
            (side * 0.924, -0.37, 0.06),
            body,
            MATS["Decal_Ink"],
            root,
            collision=False,
            soft_body=False,
        )

    # Long hood and trunk, roof skin, and four door skins are all independent
    # closed meshes with enough surface vertices for a welded soft-body adapter.
    slab("Hood_Panel", 0.76, -2.42, -0.86, 0.16, 0.22, 0.24, 0.30, body, MATS["Paint_Body"], root)
    slab("Trunk_Panel", 0.76, 1.12, 2.42, 0.16, 0.14, 0.30, 0.22, body, MATS["Paint_Body"], root)
    slab("Roof_Panel", 0.70, -0.52, 0.82, 0.66, 0.66, 0.72, 0.74, body, MATS["Paint_Body"], root)

    # Rigid cabin structure and convex pillars.
    for side, label in ((-1.0, "L"), (1.0, "R")):
        beam(f"Pillar_Front_{label}", (side * 0.74, -0.82, 0.20), (side * 0.66, -0.48, 0.70), 0.045, body, MATS["Paint_Body"], root)
        beam(f"Pillar_Mid_{label}", (side * 0.76, 0.11, 0.20), (side * 0.68, 0.11, 0.70), 0.045, body, MATS["Paint_Accent"], root)
        beam(f"Pillar_Rear_{label}", (side * 0.74, 1.08, 0.20), (side * 0.66, 0.78, 0.70), 0.045, body, MATS["Paint_Body"], root)
        beam(f"Roof_Rail_{label}", (side * 0.66, -0.48, 0.70), (side * 0.66, 0.78, 0.70), 0.040, body, MATS["Paint_Body"], root)
    beam("Roof_Header_Front", (-0.66, -0.48, 0.70), (0.66, -0.48, 0.70), 0.045, body, MATS["Paint_Body"], root)
    beam("Roof_Header_Rear", (-0.66, 0.78, 0.70), (0.66, 0.78, 0.70), 0.045, body, MATS["Paint_Body"], root)

    # Glass is geometry, but explicitly excluded from both physics systems.
    pane(
        "Windshield",
        [(-0.66, -0.82, 0.25), (0.66, -0.82, 0.25), (0.58, -0.48, 0.68), (-0.58, -0.48, 0.68)],
        0.016,
        body,
        root,
    )
    pane(
        "Rear_Window",
        [(-0.66, 1.08, 0.25), (0.66, 1.08, 0.25), (0.58, 0.78, 0.68), (-0.58, 0.78, 0.68)],
        0.016,
        body,
        root,
    )
    for side, label in ((-1.0, "L"), (1.0, "R")):
        x = side * 0.75
        pane(
            f"Side_Window_Front_{label}",
            [(x, -0.74, 0.27), (x, 0.04, 0.27), (x, -0.02, 0.66), (x, -0.46, 0.66)],
            0.014,
            body,
            root,
        )
        pane(
            f"Side_Window_Rear_{label}",
            [(x, 0.18, 0.27), (x, 1.00, 0.27), (x, 0.72, 0.66), (x, 0.18, 0.66)],
            0.014,
            body,
            root,
        )

    # Front fascia, quad headlamps, grille, and a separate deformable bumper.
    for side, label in ((-1.0, "L"), (1.0, "R")):
        box(
            f"Front_Fascia_{label}",
            (0.36, 0.12, 0.34),
            (side * 0.68, -2.43, -0.04),
            body,
            MATS["Paint_Body"],
            root,
            soft_body=True,
            subdivide=1,
        )
        for lamp_name, x, radius in (
            ("Inner", side * 0.58, 0.065),
            ("Outer", side * 0.78, 0.075),
        ):
            cylinder(
                f"Headlamp_Bezel_{lamp_name}_{label}",
                radius + 0.015,
                0.050,
                (x, -2.515, 0.055),
                body,
                MATS["Metal_Steel"],
                root,
                rotation=(math.pi * 0.5, 0.0, 0.0),
                vertices=16,
                collision=False,
                soft_body=False,
            )
            cylinder(
                f"Headlamp_{lamp_name}_{label}",
                radius,
                0.025,
                (x, -2.545, 0.055),
                body,
                MATS["Lamp_Headlight"],
                root,
                rotation=(math.pi * 0.5, 0.0, 0.0),
                vertices=16,
                collision=False,
                soft_body=False,
            )
    box("Front_Grille_Frame", (1.00, 0.050, 0.25), (0.0, -2.49, -0.04), body, MATS["Metal_Steel"], root, collision=False, soft_body=False)
    box("Front_Grille", (0.86, 0.035, 0.20), (0.0, -2.525, -0.04), body, MATS["Metal_Dark"], root, collision=False, soft_body=False)
    for index in range(7):
        box(
            f"Grille_Slat_{index}",
            (0.025, 0.025, 0.17),
            (-0.33 + index * 0.11, -2.55, -0.04),
            body,
            MATS["Metal_Steel"],
            root,
            collision=False,
            soft_body=False,
        )
    box("Front_Bumper", (1.98, 0.18, 0.16), (0.0, -2.59, -0.30), body, MATS["Metal_Steel"], root, soft_body=True, subdivide=2)
    box("Front_LicensePlate", (0.38, 0.012, 0.10), (0.0, -2.69, -0.30), body, MATS["Decal_White"], root, collision=False, soft_body=False)
    box("Front_LicenseInk", (0.24, 0.014, 0.035), (0.0, -2.698, -0.30), body, MATS["Decal_Ink"], root, collision=False, soft_body=False)

    # Rear fascia, wide period taillights, and a separate deformable bumper.
    for side, label in ((-1.0, "L"), (1.0, "R")):
        box(
            f"Rear_Fascia_{label}",
            (0.36, 0.12, 0.34),
            (side * 0.68, 2.43, -0.04),
            body,
            MATS["Paint_Body"],
            root,
            soft_body=True,
            subdivide=1,
        )
        box(
            f"Taillight_Bezel_{label}",
            (0.34, 0.035, 0.18),
            (side * 0.65, 2.50, 0.045),
            body,
            MATS["Metal_Steel"],
            root,
            collision=False,
            soft_body=False,
        )
        box(
            f"Taillight_{label}",
            (0.30, 0.050, 0.14),
            (side * 0.65, 2.525, 0.045),
            body,
            MATS["Lamp_Taillight"],
            root,
            collision=False,
            soft_body=False,
        )
    box("Rear_Panel", (1.00, 0.050, 0.22), (0.0, 2.49, -0.04), body, MATS["Metal_Dark"], root, collision=False, soft_body=False)
    box("Rear_Bumper", (1.98, 0.18, 0.16), (0.0, 2.59, -0.30), body, MATS["Metal_Steel"], root, soft_body=True, subdivide=2)
    box("Rear_LicensePlate", (0.38, 0.012, 0.10), (0.0, 2.69, -0.30), body, MATS["Decal_White"], root, collision=False, soft_body=False)
    box("Rear_LicenseInk", (0.24, 0.014, 0.035), (0.0, 2.698, -0.30), body, MATS["Decal_Ink"], root, collision=False, soft_body=False)
    box("Trunk_Badge", (0.30, 0.012, 0.055), (0.0, 2.525, 0.17), body, MATS["Decal_White"], root, collision=False, soft_body=False)
    return root


def make_tire(wheel: bpy.types.Collection, root):
    """Revolve a closed tire profile with continuous low-poly tread grooves."""
    # (axial X, radius) around a closed cross-section.  The two outer tread
    # rings alternate between 0.360 and 0.352 m, making tread detail without
    # disconnected blocks or extra physics objects.
    profile = [
        (-0.120, 0.245),
        (-0.120, 0.305),
        (-0.108, 0.338),
        (-0.078, 0.360),
        (0.078, 0.360),
        (0.108, 0.338),
        (0.120, 0.305),
        (0.120, 0.245),
        (0.090, 0.230),
        (-0.090, 0.230),
    ]
    segments = 32
    vertices = []
    for index in range(segments):
        angle = TAU * index / segments
        groove = -0.008 if index % 2 else 0.0
        for profile_index, (x, radius) in enumerate(profile):
            if 2 <= profile_index <= 5:
                radius += groove
            vertices.append((x, radius * math.cos(angle), radius * math.sin(angle)))
    faces = []
    profile_count = len(profile)
    for index in range(segments):
        following = (index + 1) % segments
        for profile_index in range(profile_count):
            next_profile = (profile_index + 1) % profile_count
            faces.append(
                (
                    index * profile_count + profile_index,
                    index * profile_count + next_profile,
                    following * profile_count + next_profile,
                    following * profile_count + profile_index,
                )
            )
    obj = mesh_object(
        "Tire",
        vertices,
        faces,
        wheel,
        MATS["Wheel_Rubber"],
        root,
        collision=False,
        soft_body=True,
        smooth=True,
    )
    obj["asset_part"] = "tire"
    obj["physical_radius"] = WHEEL_RADIUS
    obj["physical_width"] = WHEEL_WIDTH
    obj["collision_hint"] = "cylinder; adapter chooses the physical tire collider"
    return obj


def annular_cylinder_x(
    name: str,
    outer_radius: float,
    inner_radius: float,
    depth: float,
    target: bpy.types.Collection,
    mat: bpy.types.Material,
    parent,
    *,
    segments: int = 24,
    collision: bool = True,
):
    # Author along Z and rotate the object so its axle is local X.
    vertices = []
    for z in (-depth * 0.5, depth * 0.5):
        for radius in (outer_radius, inner_radius):
            for index in range(segments):
                angle = TAU * index / segments
                vertices.append((radius * math.cos(angle), radius * math.sin(angle), z))
    faces = []
    for index in range(segments):
        following = (index + 1) % segments
        # Outer wall, inner wall, and the two annular end faces.
        faces.append((index, following, 2 * segments + following, 2 * segments + index))
        faces.append((segments + index, 3 * segments + index, 3 * segments + following, segments + following))
        faces.append((index, segments + index, segments + following, following))
        faces.append((2 * segments + index, 2 * segments + following, 3 * segments + following, 3 * segments + index))
    return mesh_object(
        name,
        vertices,
        faces,
        target,
        mat,
        parent,
        rotation=(0.0, math.pi * 0.5, 0.0),
        collision=collision,
        soft_body=False,
        smooth=True,
    )


def make_wheel(wheel: bpy.types.Collection):
    root = empty("Sedan1970s_Wheel_Root", wheel)
    root["asset_type"] = "wheel"
    root["origin"] = "wheel center"
    root["axle_axis"] = "X"
    root["forward_axis"] = "-Y"
    root["up_axis"] = "Z"
    root["game_forward_axis"] = "-Z"
    root["game_up_axis"] = "Y"
    root["units"] = "metres"
    root["canonical_radius"] = WHEEL_RADIUS
    root["canonical_width"] = WHEEL_WIDTH
    root["visual_scale"] = "real_scale"
    root["tire_soft_body"] = True
    root["rim_soft_body"] = False
    make_tire(wheel, root)

    # The rim is a separate rigid assembly.  Tire collision is intentionally
    # false; an engine adapter can choose its cylinder/soft-body contract.
    # The annular barrel and torus lips are visual rim details, not concave
    # convex-hull colliders.  The scenario's declared wheel collider remains
    # the physical contract; convex spokes/hub pieces stay rigid solid parts.
    annular_cylinder_x(
        "Rim_Barrel",
        0.235,
        0.185,
        0.20,
        wheel,
        MATS["Wheel_Rim"],
        root,
        collision=False,
    )
    cylinder(
        "Rim_Back",
        0.184,
        0.025,
        (0.0, 0.0, 0.0),
        wheel,
        MATS["Metal_Dark"],
        root,
        rotation=(0.0, math.pi * 0.5, 0.0),
        vertices=24,
        collision=False,
        soft_body=False,
    )
    cylinder(
        "Wheel_Hub",
        0.075,
        0.20,
        (0.0, 0.0, 0.0),
        wheel,
        MATS["Metal_Dark"],
        root,
        rotation=(0.0, math.pi * 0.5, 0.0),
        vertices=16,
        collision=True,
        soft_body=False,
    )
    for side, label in ((-1.0, "L"), (1.0, "R")):
        torus(
            f"Rim_Lip_{label}",
            0.215,
            0.012,
            (side * 0.105, 0.0, 0.0),
            wheel,
            MATS["Wheel_Rim"],
            root,
            collision=False,
            soft_body=False,
        )
        for index in range(8):
            angle = TAU * index / 8.0
            box(
                f"Rim_Spoke_{label}_{index:02d}",
                (0.016, 0.18, 0.035),
                (side * 0.108, 0.145 * math.cos(angle), 0.145 * math.sin(angle)),
                wheel,
                MATS["Wheel_Rim"] if index % 2 == 0 else MATS["Metal_Steel"],
                root,
                rotation=(angle, 0.0, 0.0),
                collision=True,
                soft_body=False,
                bevel=0.003,
            )
        cylinder(
            f"HubCap_{label}",
            0.065,
            0.018,
            (side * 0.108, 0.0, 0.0),
            wheel,
            MATS["Metal_Steel"],
            root,
            rotation=(0.0, math.pi * 0.5, 0.0),
            vertices=16,
            collision=True,
            soft_body=False,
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


def make_preview_collection(source_scene: bpy.types.Scene) -> bpy.types.Collection:
    # Keep the preview collection out of the source scene.  It is linked only
    # to the preview scene later, so the editable source assets stay at their
    # physics origins and the preview contains exactly one assembled car.
    preview = collection("Preview", source_scene)
    source_scene.collection.children.unlink(preview)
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
    camera.location = (5.4, -7.6, 3.2)
    target = Vector((0.0, 0.0, -0.05))
    camera.rotation_euler = (target - camera.location).to_track_quat("-Z", "Y").to_euler()
    camera_data.lens = 50
    camera_data.clip_end = 500.0
    for name, location, energy, size in (
        ("Preview_Key", (2.0, -4.0, 6.0), 1100.0, 5.0),
        ("Preview_Fill", (-4.0, -1.0, 3.0), 700.0, 4.0),
        ("Preview_Rim", (1.0, 4.0, 5.0), 900.0, 3.0),
    ):
        light_data = bpy.data.lights.new(name, type="AREA")
        light_data.energy = energy
        light_data.shape = "DISK"
        light_data.size = size
        light = bpy.data.objects.new(name, light_data)
        preview.objects.link(light)
        light.location = location
        light.rotation_euler = (Vector((0.0, 0.0, 0.0)) - light.location).to_track_quat("-Z", "Y").to_euler()
    return preview


def make_preview_scene(source_scene: bpy.types.Scene, preview: bpy.types.Collection, body: bpy.types.Collection, wheel: bpy.types.Collection):
    preview_scene = bpy.data.scenes.new("Scenario_Sedan_Preview")
    preview_scene.unit_settings.system = "METRIC"
    preview_scene.unit_settings.scale_length = 1.0
    preview_scene.collection.children.link(preview)

    # Put the assembled instances directly in Preview, making the saved file
    # self-explanatory: Preview contains the ground, camera, body, and wheels.
    body_instance = empty("Preview_Body", preview)
    body_instance.instance_type = "COLLECTION"
    body_instance.instance_collection = body
    for front, y in (("Front", -WHEEL_Y), ("Rear", WHEEL_Y)):
        for side, label in ((-1.0, "L"), (1.0, "R")):
            instance = empty(f"PreviewWheel_{front}_{label}", preview, (side * WHEEL_X, y, WHEEL_Z))
            instance.instance_type = "COLLECTION"
            instance.instance_collection = wheel

    camera = bpy.data.objects["Preview_Camera"]
    preview_scene.camera = camera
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
    preview_scene.render.resolution_x = 1200
    preview_scene.render.resolution_y = 800
    preview_scene.render.resolution_percentage = 100
    preview_scene.render.image_settings.file_format = "PNG"
    preview_scene.render.image_settings.color_mode = "RGB"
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


def validate_asset(body: bpy.types.Collection, wheel: bpy.types.Collection) -> None:
    required_soft = {
        "Front_Bumper",
        "Rear_Bumper",
        "Hood_Panel",
        "Trunk_Panel",
        "Roof_Panel",
        "Door_Outer_Front_L",
        "Door_Outer_Rear_L",
        "Door_Outer_Front_R",
        "Door_Outer_Rear_R",
    }
    body_meshes = {obj.name: obj for obj in body.all_objects if obj.type == "MESH"}
    for name in required_soft:
        obj = body_meshes[name]
        assert obj["racetral_collision"] is True and obj["racetral_soft_body"] is True, name
    for obj in body_meshes.values():
        assert "racetral_collision" in obj and "racetral_soft_body" in obj, obj.name
        if obj.name.startswith(("Windshield", "Rear_Window", "Side_Window", "Headlamp_", "Taillight_", "Side_Stripe", "Side_Badge", "Door_Seam", "Door_Handle", "Front_License", "Rear_License", "Trunk_Badge", "Grille_", "Front_Grille", "Rear_Panel", "Fender_Arch_Trim")):
            assert obj["racetral_collision"] is False and obj["racetral_soft_body"] is False, obj.name
    tire = next(obj for obj in wheel.all_objects if obj.name == "Tire")
    assert tire["racetral_collision"] is False and tire["racetral_soft_body"] is True
    for obj in wheel.all_objects:
        if obj.type == "MESH" and obj != tire and not obj.name.startswith("Rim_Back"):
            assert obj["racetral_soft_body"] is False, obj.name
    for name in ("Rim_Barrel", "Rim_Lip_L", "Rim_Lip_R"):
        obj = next(obj for obj in wheel.all_objects if obj.name == name)
        assert obj["racetral_collision"] is False and obj["racetral_soft_body"] is False, name
    tire_points = [vertex.co for vertex in tire.data.vertices]
    minimum = [min(point[axis] for point in tire_points) for axis in range(3)]
    maximum = [max(point[axis] for point in tire_points) for axis in range(3)]
    assert abs(maximum[0] - 0.12) < 1e-6 and abs(minimum[0] + 0.12) < 1e-6
    assert abs(maximum[1] - WHEEL_RADIUS) < 1e-6 and abs(minimum[1] + WHEEL_RADIUS) < 1e-6
    assert abs(maximum[2] - WHEEL_RADIUS) < 1e-6 and abs(minimum[2] + WHEEL_RADIUS) < 1e-6
    assert not any(
        obj.type == "MESH"
        and (obj.name == "Tire" or obj.name.startswith(("Rim_", "HubCap_", "Wheel_Hub")))
        for obj in body.all_objects
    )


def print_summary(body: bpy.types.Collection, wheel: bpy.types.Collection) -> None:
    body_min, body_max = collection_bounds(body)
    wheel_min, wheel_max = collection_bounds(wheel)
    summary = {
        "units": "metres",
        "blender_coordinates": "Z up, -Y forward",
        "body_origin": "chassis centre of mass at (0, 0, 0)",
        "preview_ground_z": GROUND_Z,
        "body_bounds_blender": [body_min, body_max],
        "wheel_bounds_blender": [wheel_min, wheel_max],
        "wheel_radius": WHEEL_RADIUS,
        "wheel_width": WHEEL_WIDTH,
        "wheelbase": WHEEL_Y * 2.0,
        "track_width": WHEEL_X * 2.0,
        "body_mesh_names": sorted(obj.name for obj in body.all_objects if obj.type == "MESH"),
        "wheel_mesh_names": sorted(obj.name for obj in wheel.all_objects if obj.type == "MESH"),
    }
    print("SCENARIO_ASSET_SUMMARY " + json.dumps(summary, sort_keys=True))


def main() -> None:
    source_scene = fresh_scene()
    make_materials()
    body = collection("Body", source_scene)
    wheel = collection("Wheel", source_scene)
    make_body(body)
    make_wheel(wheel)
    preview = make_preview_collection(source_scene)

    # Export from the source scene before adding the preview scene.  Selection
    # is restricted to each target collection, so Preview instances cannot leak
    # into either runtime GLB.
    bpy.context.window.scene = source_scene
    export_collection(body, BODY_GLB)
    export_collection(wheel, WHEEL_GLB)
    validate_asset(body, wheel)
    print_summary(body, wheel)

    preview_scene = make_preview_scene(source_scene, preview, body, wheel)
    # Leave the editable file opening on the attractive assembled preview;
    # Body and Wheel remain available in the source scene for editing/export.
    bpy.context.window.scene = preview_scene
    BLEND_PATH.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.wm.save_as_mainfile(filepath=str(BLEND_PATH))
    bpy.ops.file.make_paths_relative()
    bpy.ops.wm.save_as_mainfile(filepath=str(BLEND_PATH))
    if not BLEND_PATH.is_file() or BLEND_PATH.stat().st_size == 0:
        raise RuntimeError(f"Blender did not save {BLEND_PATH}")
    print(f"SAVED {BLEND_PATH.relative_to(ROOT)} ({BLEND_PATH.stat().st_size} bytes)")
    print("SCENARIO_SEDAN_BUILD_OK")


if __name__ == "__main__":
    main()
