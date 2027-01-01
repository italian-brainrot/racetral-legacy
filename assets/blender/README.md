# Blender asset workflow

Racetral vehicles and static map props are authored in Blender and exported as
binary glTF (`.glb`). The `.blend` files are the editable sources; the `.glb`
files in `assets/models/` are runtime assets. Do not edit the GLBs by hand.
Procedural runtime rock meshes and hand-written rock collision dimensions are
not part of the content workflow.

## Physics scenario assets

The engine-neutral benchmark has separate editable sources in
`assets/blender/scenarios/` and runtime models in `assets/models/scenarios/`.
They are not part of the free-roam catalog. Rebuild the sedan, top-fuel
dragster and tank with `tools/build_scenario_blender_assets.sh`; see
`docs/PHYSICS_SCENARIOS.md` for the scenario contract and individual export
commands. Body, wheel and continuous-track collections are exported separately
so a physics adapter can choose its own collision and deformation model.

## Rebuild the supplied assets

From the repository root:

```sh
tools/build_blender_assets.sh
```

This rebuilds:

- `shared/offroad_wheel.blend` and `models/shared/offroad_wheel.glb`
- `shared/fixtures.blend` and the three fixture GLBs (the spare reuses the wheel GLB)
- `shared/suspension.blend` and the hub, link, coilover, and axle GLBs
- `vehicles/dune_rattler.blend` and `models/vehicles/dune_rattler.glb`
- `shared/rocks.blend` and the four `models/shared/rocks/rock_*.glb` variants
- `docs/renders/dune_rattler.png` and `docs/renders/rocks.png`
- `assets/previews/vehicles/dune_rattler.png` (the same vehicle render, copied
  for the free-roam menu)

The launcher handles Blender installations whose isolated Python cannot see
NumPy.  Blender's glTF exporter requires NumPy.

## Export a new vehicle or static prop

Create a collection named `Body` in a new vehicle `.blend` file, then run:

```sh
tools/export_blender_glb.sh assets/blender/vehicles/my_vehicle.blend \
  --collection Body --output assets/models/vehicles/my_vehicle.glb
```

Collection instances remain linked source assets; export each fixture
collection separately when a runtime fixture GLB is needed. The supplied build
script does this for the shared libraries.

For a static map prop, use any descriptive collection name and export it the
same way. For example, the supplied rock library contains `Rock_A` through
`Rock_D`:

```sh
tools/export_blender_glb.sh assets/blender/shared/rocks.blend \
  --collection Rock_A --output assets/models/shared/rocks/rock_a.glb
```

Reference the resulting GLB from a map's `rocks` entry. Static prop roots are
placed at the terrain height; author the bottom of the model at Blender Z=0 so
the visible mesh and its collision share the same origin. The map entry accepts
`position` `[x, z]`, `model`, optional XYZ Euler `rotation`, and optional
positive XYZ `scale` (all default to zero rotation and unit scale).

Reference a vehicle GLB from a vehicle JSON file:

```json
{
  "model": "models/vehicles/my_vehicle.glb",
  "preview": "previews/vehicles/my_vehicle.png",
  "wheel_model": "models/shared/offroad_wheel.glb",
  "fixtures": []
}
```

All model, fixture, and optional preview paths in vehicle JSON are relative to
`assets/`. The preview is a PNG menu thumbnail; without it the game draws a
colour-matched fallback. The supplied build script copies the Dune Rattler
render into `assets/previews/vehicles/` after rendering the modelling image.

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

For vehicle meshes, every mesh object can carry two Boolean custom properties.
They are exported as glTF node extras and read by Racetral at runtime:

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

This means the roof, cage, bumpers, and other visible vehicle parts do not need
separate hand-written collision dimensions. For concave dynamic vehicle models,
split the mesh into separate convex collision pieces before export; a single
hull would incorrectly fill open cages and other concavities.

Static map props use a different, exact collision path: Avian's
`ColliderConstructorHierarchy` creates a triangle-mesh collider from every
imported mesh primitive. It does not replace the surface with a convex hull, so
rock clefts, overhangs, and other concavities remain in the collision shape.
Node transforms and the map instance's rotation/scale apply to both rendering
and collision. Static props do not use a cylinder/box fallback; their colliders
appear when the asynchronous GLB scene is ready.

## Articulated suspension assets

`shared/suspension.blend` contains `SuspensionHub`, `SuspensionLink`,
`SuspensionCoilover`, and `SuspensionAxle`. The hub includes the upright, brake
hardware, ball joints, and cap. The link is a unit rod along X; the coilover
includes a modeled helical spring; the axle includes CV joints and boots. These
are low-poly reusable parts, not a single rigid suspension assembly.

The hub uses unit radius/width and axle X. Link, coilover, and axle assets use
unit length along X. The game orients and stretches them between actual joint
endpoints. The Dune Rattler source includes linked rest-pose instances in
`Preview_Suspension`; that collection is excluded from the body GLB export.
Suspension meshes are marked non-solid because the wheel cylinder and
prismatic joints are the physical contract. Do not add duplicate colliders for
decorative links.

See `../../docs/VEHICLES.md` for the independent-suspension requirements,
mount ordering, reset/wrap rules, and regression tests.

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
`docs/renders/dune_rattler.png` for the current model preview. Map JSON can
optionally provide its own `preview` PNG; otherwise the menu generates one from
the map terrain.
