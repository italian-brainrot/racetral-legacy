# Blender asset workflow

Racetral vehicles are authored in Blender and exported as binary glTF (`.glb`).
The `.blend` files are the editable sources; the `.glb` files in `assets/models/`
are runtime assets.  Do not edit the GLBs by hand.

## Rebuild the supplied assets

From the repository root:

```sh
tools/build_blender_assets.sh
```

This rebuilds:

- `shared/offroad_wheel.blend` and `models/shared/offroad_wheel.glb`
- `shared/fixtures.blend` and the three fixture GLBs (the spare reuses the wheel GLB)
- `vehicles/dune_rattler.blend` and `models/vehicles/dune_rattler.glb`
- `docs/renders/dune_rattler.png`

The launcher handles Blender installations whose isolated Python cannot see
NumPy.  Blender's glTF exporter requires NumPy.

## Export a new vehicle

Create a collection named `Body` in a new `.blend` file, then run:

```sh
tools/export_blender_glb.sh assets/blender/vehicles/my_vehicle.blend \
  --collection Body --output assets/models/vehicles/my_vehicle.glb
```

Collection instances remain linked source assets; export each fixture
collection separately when a runtime fixture GLB is needed. The supplied build
script does this for the shared libraries.

Reference that GLB from a vehicle JSON file:

```json
{
  "model": "models/vehicles/my_vehicle.glb",
  "wheel_model": "models/shared/offroad_wheel.glb",
  "fixtures": []
}
```

All model and fixture paths in vehicle JSON are relative to `assets/`.

## Coordinates and scale

- Blender uses **Z up, -Y forward**, and metres.
- The exporter converts to glTF Y-up. Racetral configures Bevy's glTF scene
  conversion so the game uses **Y up, -Z forward**.
- The body collection origin is the vehicle physics origin. Wheel mounts and
  fixture positions in JSON use game coordinates `(x, y, z)`.
- The shared wheel is a **unit wheel**: radius 1, width 1, axle along local X.
  `wheel_radius` and `wheel_width` in JSON scale it to the physical tire size.
  For a differently sized source wheel, set `wheel_model_radius` and
  `wheel_model_width` to its authored dimensions.
- Blender box dimensions are XYZ. In particular, a long chassis rail is
  `(width, length, height)`, not `(width, height, length)`.

## Reuse wheels and fixtures

`assets/blender/shared/offroad_wheel.blend` contains the marked asset collection
`Wheel_Offroad`. `assets/blender/shared/fixtures.blend` contains the marked
collections `RollCage`, `LightBar`, and `Seat`. The spare uses the same
`Wheel_Offroad` collection and shared wheel GLB as the driving wheels.

In Blender's Asset Browser, open either shared `.blend` file and append or link
the desired collection into a vehicle. The supplied `dune_rattler.blend` uses
**linked collection instances**, so editing a shared library updates the vehicle
assembly. The build script exports the body separately from the fixtures; the
game then instances those same GLBs at runtime.

Fixtures are siblings of the deformable body in the game, not part of its soft
body mesh. They do, however, contribute rigid model-derived collision shapes.
Driving wheels and the spare are separate scene instances; the driving wheels
are animated by the suspension system. The spare JSON entry uses the shared
wheel asset with a 90-degree Y rotation and `(0.28, 0.40, 0.40)` scale.

## Physics metadata and generated meshes

Every mesh object can carry two Boolean custom properties. They are exported as
glTF node extras and read by Racetral at runtime:

```python
obj["racetral_collision"] = True   # contribute a collision shape
obj["racetral_soft_body"] = True   # simulate this body primitive as a soft body
```

For a new vehicle, structural body panels should normally have both properties
set to `True`. Rigid structural parts use `racetral_soft_body = False`; decals,
lamps, and other non-solid details can use `racetral_collision = False` (and
usually `racetral_soft_body = False` as well). Fixtures default to rigid but
solid. Missing metadata defaults to solid body parts and rigid fixtures, so a
simple new GLB still gets collision without Rust changes.

The runtime uses the imported vertices for both systems:

- Solid body and fixture primitives get convex-hull colliders attached to the
  same mesh nodes. Planar primitives fall back to their triangle mesh. The
  temporary JSON `collider_size` box is removed after model collision arrives.
- Deformable body primitives get a cloned render mesh and a welded particle
  mesh. Coincident glTF vertices share particles, while the original triangle
  topology, materials, and node transforms are preserved. The particles are
  integrated at the fixed physics rate and mapped back through the same node
  transform for rendering.

This means the roof, cage, bumpers, and other visible parts do not need separate
hand-written collision dimensions. For concave future models, split the mesh into
separate convex collision pieces before export; a single hull would incorrectly
fill open cages and other concavities.

## Runtime material and JSON contract

Blender materials named `Paint_Body` and `Paint_Accent` are replaced by the
vehicle JSON's `body_color` and `accent_color`. Other materials, including
`Wheel_Rubber`, `Glass_Smoke`, lamps, and decals, remain authored in Blender.

A fixture entry supports:

```json
{
  "asset": "models/shared/fixtures/roll_cage.glb",
  "position": [0.0, 0.25, 0.0],
  "rotation": [0.0, 0.0, 0.0],
  "scale": [1.0, 1.0, 1.0]
}
```

`position`, `rotation` (XYZ Euler radians), and `scale` default to zero, zero,
and one respectively. `collider_size` is `[width, height, length]` in game
coordinates, but is only the temporary loading fallback; generated model
collision replaces it after the GLB scenes arrive.

See `assets/content/README.md` for the complete content layout and
`docs/renders/dune_rattler.png` for the current model preview.
