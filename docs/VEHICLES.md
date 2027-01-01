# Vehicle authoring and physics guide

This is the stable workflow for adding a vehicle without changing Rust. The
Dune Rattler is the reference implementation: `assets/content/vehicles/
dune_rattler.json`, `assets/blender/vehicles/dune_rattler.blend`, and the shared
libraries under `assets/blender/shared/`.

## 1. Add content and assets

1. Copy the Dune Rattler JSON as a starting point and give the vehicle a unique
   `id`. Add its path to the `vehicles` array in `assets/content/manifest.json`.
   The old single `vehicle` manifest field is still accepted for legacy mods.
2. Author the body in a Blender collection named `Body`. Export binary glTF to
   `assets/models/vehicles/<id>.glb`; do not edit the GLB by hand. The editable
   `.blend` file remains the source of truth.
3. Author or reuse a wheel GLB. The shared off-road wheel is a **unit wheel**:
   radius 1, width 1, axle along local X. Set `wheel_model_radius` and
   `wheel_model_width` if a different source wheel is used.
4. Add a preview PNG if desired. Without one, the menu uses a colour-matched
   fallback.
5. For independent suspension, reuse or customize the four shared suspension
   GLBs described below. Reference them in `suspension_assets`, or omit the
   block to use Racetral's shared defaults.
6. Run the asset build and the content/tests checks:

   ```sh
   tools/build_blender_assets.sh
   cargo test
   cargo clippy --all-targets -- -D warnings
   ```

All asset paths in vehicle JSON are relative to `assets/`, not to the JSON
file. Paths may not be absolute or contain `..`.

## 2. Coordinates, dimensions, and collision metadata

- Blender authors in metres, Z up and -Y forward. Racetral uses Y up and -Z
  forward after glTF conversion.
- The body origin is the chassis physics origin. Wheel mount positions and
  fixture transforms are in game coordinates `(x, y, z)`.
- Blender box dimensions are XYZ. A long chassis rail is therefore
  `(width, length, height)`, not `(width, height, length)`.
- `collider_size` is only a loading fallback. Solid body and fixture primitives
  generate model-derived convex colliders after the asynchronous GLB arrives.
  Planar pieces fall back to triangle meshes. Split concave dynamic parts into
  separate convex pieces rather than allowing one hull to fill a cage or an
  open engine bay.
- Set `racetral_collision` and `racetral_soft_body` on Blender mesh objects as
  needed. Structural body panels normally use both `true`; rigid details use
  collision `true`, soft body `false`; decals and lamps normally use both
  `false`. Missing metadata defaults to solid body parts and rigid fixtures.
- Static map props use exact triangle-mesh collision, not convex hulls. Their
  visible mesh and collider must share the same origin and transforms.

See `assets/blender/README.md` for the complete Blender export/metadata
workflow and `assets/content/README.md` for map content.

## 3. Vehicle JSON contract

Dimensions are metres, mass is kilograms, torque is N·m, spring rate is N/m,
and damper coefficient is N·s/m.

| Field | Meaning / requirement |
| --- | --- |
| `mass` | Chassis mass. Each wheel has an additional unsprung `wheel_mass`; total vehicle mass is the sum. |
| `engine_torque` | Torque applied to each driven wheel before the speed curve. Zero is valid for a free-rolling test vehicle. |
| `wheel_spin_damping` | Unpowered wheel-spin damping per second; defaults to `1.8`. Zero gives free rolling. |
| `wheel_radius`, `wheel_width` | Physical tire dimensions used by both the visual wheel and its cylinder collider. |
| `wheelbase`, `track_width` | Legacy/default wheel layout dimensions. |
| `wheel_mounts` | Optional array of exactly four `[x, y, z]` mount positions, ordered front-left, front-right, rear-left, rear-right. Omit it to use the legacy track/wheelbase layout with mount height `-0.12`. |
| `suspension_type` | Currently `independent_double_wishbone`. Do not label a solid/dependent axle as independent. |
| `suspension_rest_length` | Distance from the chassis mount to the wheel center at the motor's rest position. Must be positive. |
| `suspension_travel` | Total bump/droop travel. It must be finite, non-negative, and smaller than `suspension_rest_length`, so compressed length remains positive. |
| `wheel_mass` | Mass of one complete unsprung wheel/tire assembly. Defaults to 35 kg for legacy files. |
| `spring_rate`, `damper` | Suspension spring and damping values. The implicit joint motor derives a stable frequency and damping ratio from these and `wheel_mass`. |
| `tire_friction` | Baseline tire grip multiplier. Map surface grip is multiplied by it. |
| `steering_angle` | Maximum front steering angle in radians. |
| `rolling_resistance` | Dimensionless load-based resistance; it opposes forward and reverse motion. |
| `aerodynamic_drag` | Quadratic drag coefficient in kg/m; zero disables drag. |
| `model`, `wheel_model` | Body and wheel GLB paths. |
| `suspension_assets` | Optional `{hub, link, coilover, axle?}` GLB paths. `axle` is used for rear independent half-shafts and may be omitted. |
| `fixtures` | Rigid GLB instances such as cages, seats, lights, and the spare wheel. |
| `body_color`, `accent_color` | Replacements for Blender materials named `Paint_Body` and `Paint_Accent`. |

### Per-corner wheel overrides

`wheel_corners` is an optional array of exactly four entries in the same
front-left, front-right, rear-left, rear-right order as `wheel_mounts`. Each
entry can override `mount`, `radius`, `width`, `model`, `source_radius`,
`source_width`, `mass`, `driven`, `steering`, and a diagnostic `id`. If it is
omitted, the legacy global wheel fields and rear-drive/front-steering rules
apply. Do not combine `wheel_corners` with the legacy `wheel_mounts` field.
This is useful for different front/rear wheels; it does not make a dependent
axle independent or provide tracked locomotion.

Example suspension block:

```json
{
  "suspension_type": "independent_double_wishbone",
  "wheel_mass": 35.0,
  "suspension_rest_length": 0.58,
  "suspension_travel": 0.24,
  "spring_rate": 31000.0,
  "damper": 3400.0,
  "wheel_mounts": [
    [-0.93, -0.12, -1.325],
    [ 0.93, -0.12, -1.325],
    [-0.93, -0.12,  1.325],
    [ 0.93, -0.12,  1.325]
  ],
  "suspension_assets": {
    "hub": "models/shared/suspension/hub.glb",
    "link": "models/shared/suspension/link.glb",
    "coilover": "models/shared/suspension/coilover.glb",
    "axle": "models/shared/suspension/axle.glb"
  }
}
```

The mount order is significant: indices 0/1 are the front steering wheels and
indices 2/3 are the rear driven wheels in the reference vehicle. If a future
vehicle changes drivetrain layout, make that explicit in its content/metadata
rather than relying on array position hidden in physics code.

## 4. Independent double-wishbone requirements

The current Dune Rattler uses **independent suspension at all four corners**.
It does not use a solid dependent rear axle. Each corner has:

- a dynamic unsprung wheel body and a cylinder tire collider;
- a prismatic joint to the chassis, with translation only along the chassis
  local down axis;
- upper and lower A-arm links (two inner mounts per wishbone), a coilover, a
  hub/upright, and rear half-shafts with CV joints;
- hard bump/droop limits at
  `rest_length - travel` and `rest_length + travel`.

The joint frames are important. At rest, the chassis anchor is the authored
wheel mount and the wheel anchor is one rest-length above the wheel center.
They must coincide. Putting the chassis anchor at the wheel center gives the
spring incorrect leverage and causes roll oscillation. The wheel bodies are
not ECS children of the chassis: Avian does not support nested rigid bodies.
The joints are the mechanical connection.

The tire mesh spins inside a non-spinning hub. Steering rotates the tire and
hub visuals and the cylinder collider; it must not rotate the hub upright with
the tire. Suspension links are unit-X Blender rods stretched between their
actual endpoints. They are visual representations of the joint mechanism, not
separate soft bodies or duplicate collision proxies.

### Physics invariants for every vehicle

These rules prevent the original sideways-landing failure and similar bugs in
future physics objects:

1. **One source of truth for motion.** Do not independently integrate a visual
   wheel offset and a physics wheel offset. Read suspension length, velocity,
   contact point, and normal from the rigid wheel/joint state.
2. **No arbitrary travel clamp or contact snap.** The old `0.12 m` minimum and
   release-to-full-extension path could move a wheel by most of its travel in
   one tick. Use the actual joint limits and continuous contact geometry.
3. **Use the tire shape, not a chassis-down radius ray.** A cylinder's vertical
   extent changes when the chassis rolls. Sidewall contact must be handled by
   the real collider, not by subtracting radius from a chassis-axis ray hit.
4. **Keep traction aligned with rolling contact.** Near-sidewall contacts are
   rigid impacts, not driven rolling contacts. Do not inject engine or lateral
   slip force merely because a sidewall touches the ground. Aligned contacts
   use the spring/damper load with a small contact-impulse contribution;
   sideways impact load is filtered separately.
5. **Keep wheel spin and tire-force frames consistent.** Wheel spin is solved
   implicitly against the longitudinal slip force; explicit Euler integration
   of this stiff force oscillates at normal loads. The prismatic joint constrains
   the wheel carrier's orientation, so the sprung-mass tire force is applied to
   the chassis at the suspension mount and slip is evaluated at that same
   mount. The contact-patch torque is represented by the wheel-spin equation.
   Do not mix a mount force with a contact-patch velocity (or vice versa): that
   creates a second torque path and pumps pitch/yaw through the joint.
6. **Keep reference frames stable during asynchronous loading.** Model
   colliders arrive after spawn. The chassis uses a fixed authored center-of-
   mass reference so joint frames do not move underneath themselves; inertia
   is still generated from the compound model. If a future vehicle changes
   this, initialize/reframe joints only after colliders are ready.
7. **Enable the joint solver.** Avian is built with `default-features = false`;
   `xpbd_joints` must remain in `Cargo.toml`. Joint components without that
   feature look present but do not simulate.
8. **Reset and wrap every body together.** Teleport, inversion, recovery, and
   map wrapping must transform the chassis and all four wheel bodies with the
   same delta. Never leave an unparented wheel behind for a joint to yank back.
   These moves also invalidate the previous world-space contact manifolds:
   skip the next tire-force pass until Avian's narrow phase has refreshed them.
   Do not manually remove contact or constraint graph entries; let Avian's
   contact-status queue and island bookkeeping handle that transition.
9. **Exclude the complete vehicle from spatial queries.** Chassis descendants
   and independent wheel colliders must all be excluded from soft-body and
   suspension queries, including colliders attached to wheel roots.
10. **Use finite, positive dimensions and fixed-step forces.** Validate JSON at
    load time. Do not hide NaNs, huge impulses, or visual teleports behind a
    clamp. Tune springs/dampers at the 120 Hz fixed step with the configured
    substeps.

A dependent/solid-axle suspension needs a different joint/constraint model and
its own content contract. It must not be silently approximated by four
independent prismatic joints.

Height-only maps use a Parry heightfield collision shape with
`FIX_INTERNAL_EDGES`, matching the render grid's heights and triangulation.
This is not just a flat-map optimization: shared triangle edges otherwise give
cylinder wheels inconsistent contact normals, which can pump the suspension and
yaw the vehicle even with no driver input. Do not replace this with a plain
trimesh for height-only terrain. Maps with true overhangs or caves need a
separate arbitrary-triangle collision contract rather than being silently
flattened into a heightfield.

## 5. Shared Blender suspension library

`assets/blender/shared/suspension.blend` contains the marked collections
`SuspensionHub`, `SuspensionLink`, `SuspensionCoilover`, and `SuspensionAxle`.
The build exports:

- `models/shared/suspension/hub.glb`: hub carrier, upright, brake disc/caliper,
  ball joints, and hub cap;
- `models/shared/suspension/link.glb`: unit low-poly wishbone rod;
- `models/shared/suspension/coilover.glb`: damper, shaft, modeled helical spring,
  and eyelets;
- `models/shared/suspension/axle.glb`: half-shaft, CV joints, and boots.

Hub assets use unit radius/width and axle X. Link, coilover, and axle assets use
unit length along X. Runtime transforms orient and stretch these canonical
parts between their endpoints. The Dune Rattler `.blend` includes linked
rest-pose instances in `Preview_Suspension`; that preview collection is excluded
from the body GLB export.

To export a custom part, select its collection and use:

```sh
tools/export_blender_glb.sh assets/blender/shared/suspension.blend \
  --collection SuspensionLink --output assets/models/shared/suspension/link.glb
```

Suspension GLB meshes are marked non-solid in Blender. The physical contract is
the wheel cylinder plus the prismatic joints; do not accidentally add duplicate
chassis colliders for every decorative link.

## 6. Validation and regression tests

Use the in-game control API, never synthetic window-manager input:

```sh
cargo build
env -u DISPLAY -u WAYLAND_DISPLAY target/debug/racetral \
  --headless --skip-menu --control-socket /tmp/racetral.sock

python3 tools/control.py /tmp/racetral.sock status
python3 tools/control.py /tmp/racetral.sock throttle 1
python3 tools/control.py /tmp/racetral.sock steer 0.2
python3 tools/control.py /tmp/racetral.sock roll 1.4 3.0
python3 tools/control.py /tmp/racetral.sock invert
python3 tools/control.py /tmp/racetral.sock recover
python3 tools/control.py /tmp/racetral.sock teleport 0 0 0
python3 tools/control.py /tmp/racetral.sock screenshot /tmp/vehicle.png
python3 tools/control.py /tmp/racetral.sock quit
```

`roll ANGLE [HEIGHT]` places the chassis at a repeatable roll angle for
sideways-impact tests. `status` includes suspension lengths/contact flags,
loads, wheel spin, wheel transforms, and the chassis quaternion. For repeatable
speed tests, add `--fast-forward`; it preserves the same 120 Hz physics step.

For a repeatable seam check, start on Grid Map and use the control socket:

```sh
python3 tools/control.py /tmp/racetral.sock teleport 154 0 -1.57079632679
python3 tools/control.py /tmp/racetral.sock throttle 1
sleep 2
python3 tools/control.py /tmp/racetral.sock status
python3 tools/control.py /tmp/racetral.sock throttle 0
```

The chassis should cross from positive to negative x with all four wheel
bodies translated by the same tile delta and remain attached. Repeat from
`x=-154` with yaw `+1.57079632679` for the opposite direction. A car spinning
or launching immediately after the wrap usually means stale contact points
were used for tire forces; check the invalidation rule above.

A new vehicle must pass all of these before it is accepted:

- straight acceleration/braking/reverse and gentle steering on a flat map;
- full bump and droop without length leaving the authored limits;
- a side roll, sidewall impact, inversion, and recovery without NaNs or a wheel
  jumping across its travel in one tick;
- teleport and map-seam crossing with all wheel bodies attached;
- first-person/chase GPU captures showing hubs, wishbones, coilovers, and axles
  connected at rest and during travel;
- soft-body panels remaining bounded and not colliding with their own wheels.

Common failure signatures and their causes:

| Symptom | Check |
| --- | --- |
| Wheels fall independently / chassis sinks | `xpbd_joints` missing; joints not created; nested rigid bodies. |
| Roll oscillation or wrong leverage | Chassis joint anchor at wheel center instead of mount; unstable force-based motor. |
| Bouncing/yaw on a height-only map | Plain trimesh terrain instead of the heightfield with `FIX_INTERNAL_EDGES`; shared-edge contact normals are inconsistent. |
| Wheel spin oscillates at rest or under load | Explicit Euler slip integration; use the implicit wheel-spin solve. |
| Wheel snaps on sideways contact | Visual offset/ray clamp instead of joint state; radius subtracted along chassis axis. |
| Car spins or launches on impact | Traction applied to sidewall contacts; raw contact impulse used as grip load without filtering. |
| Wheels lag after teleport/recovery/seam | Unparented wheel bodies not reset/wrapped with chassis, or stale contact manifolds used for one force pass. |
| Soft panels hit their own tires | Independent wheel colliders omitted from query exclusion. |
| Links detach visually | Link endpoints computed from a different visual suspension state than the wheel body. |
