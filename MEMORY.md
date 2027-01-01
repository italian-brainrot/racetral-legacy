# Racetral working memory

## Engine-neutral physics scenario harness

- `src/lib.rs` shares the game modules with the standalone
  `src/bin/physics_scenarios.rs` binary. The binary is not a free-roam mode and
  does not use the normal content catalog. `scenarios/manifest.json` and the
  JSON files in `scenarios/` are the engine-neutral input contract.
- `scenarios::spec` contains validated scenario/case/actor/world/control/
  capture/telemetry types. `scenarios::PhysicsEngine` is the adapter boundary;
  `scenarios::avian::AvianAdapter` is the current implementation. A future
  engine implements that trait and keeps the same JSON and Blender assets.
- The runner uses a 120 Hz fixed step, waits for asynchronous GLB readiness,
  initializes chassis and independent wheel velocities together, supports
  per-wheel initial spin/compression, and pauses for GPU screenshot readback.
  A discarded warmup capture prevents blank first images; `--no-screenshots`
  skips it. Reports contain `report.json`, `telemetry.jsonl`, capture statuses,
  warnings and aggregate diagnostics.
- Sedan crash, top fuel dragster, and tank captures use a `yaw_offset` of π/2
  for consistent right-side views; cylinder and car rolling retain rear chase
  views. The convention is documented in `docs/PHYSICS_SCENARIOS.md`.
- Supplied cases: six sedan wall impacts (8/16/24 m/s at 0/25 degrees), top
  fuel launch, tank spikes, cylinder free roll and car free roll. Scenario
  propulsion is wheel/track torque, not scripted chassis forces. The rolling
  car uses zero unpowered `wheel_spin_damping` and matched initial wheel spin.
- Current Avian limitations are explicit in reports: rigid cylinder tire
  proxies instead of requested soft tires, bounded chassis-attached soft-body
  approximation, four hidden wheel proxies plus visual track meshes instead of
  true continuous tracks, one global driver input, and no guaranteed wheelie.
  Do not present these proxies as a completed custom tire/track solver.
- Scenario Blender sources are `assets/blender/scenarios/`; runtime models are
  `assets/models/scenarios/`. Rebuild all with
  `tools/build_scenario_blender_assets.sh`. The sedan has separate deformable
  panels and a wheel GLB; the dragster has distinct front/rear wheel GLBs; the
  tank has separate body and continuous-track GLBs. Only track-proxy wheel
  visuals are hidden in scenario worlds.
- Shared content now supports optional `wheel_corners` per-corner overrides and
  `wheel_spin_damping` (legacy default 1.8). These preserve ordinary vehicle
  behavior while allowing the dragster and free-rolling scenario.
- Validation: 65 library tests plus the main wrap regression pass;
  `cargo clippy --all-targets -- -D warnings` and `git diff --check` pass.
  The complete ten-case matrix completed with finite telemetry. See
  `docs/PHYSICS_SCENARIOS.md` for the contract and commands.

## Suspension architecture (current)

- `src/suspension.rs` spawns four independent dynamic wheel bodies. Each wheel
  has a cylinder tire collider and an Avian XPBD prismatic joint to the chassis;
  the joint allows translation only along the chassis-local down axis and has
  spring/damper motor and bump/droop limits. `Cargo.toml` must keep Avian's
  `xpbd_joints` feature enabled or these joints do not simulate.
- The wheel meshes are separate from their physics bodies: the tire spins inside
  a non-spinning hub, while steering rotates the tire/hub/collider visuals.
  Blender hub, wishbone-link, coilover, and rear half-shaft GLBs are articulated
  between their actual endpoints. The links are visuals, not duplicate colliders.
- `src/vehicle.rs` reads the real wheel transforms and Avian contact manifolds.
  Tire forces are applied to the chassis at the suspension mount, and slip is
  evaluated at that same mount; this keeps the force and velocity frames
  consistent with the orientation-constrained wheel carrier. Aligned rolling
  contacts use filtered spring/damper load, while near-sidewall contacts are
  rigid impacts and do not inject driven traction. Wheel spin uses an implicit
  bisection solve of the longitudinal slip equation rather than explicit Euler
  integration or torquing the prismatic joint.
- Avian 0.8's prismatic motor uses only center-of-mass linear velocity. The
  per-substep suspension motor-target system compensates for angular velocity
  at the off-center joint anchors after warm starting and before constraint
  solving. This is project-local math; do not patch the Cargo registry copy of
  Avian.
- `src/content.rs` supports `suspension_type`, `wheel_mass`, optional
  `wheel_mounts`, and optional `suspension_assets`, with validation and legacy
  defaults. The current Dune Rattler uses `independent_double_wishbone` at all
  four corners. A dependent/solid axle needs a different constraint model and
  content contract; it must not be approximated by four independent joints.
- Blender `tools/blender/build_assets.py` builds
  `assets/blender/shared/suspension.blend` and the hub/link/coilover/axle GLBs,
  and adds linked rest-pose suspension to the Dune Rattler preview.
  `docs/VEHICLES.md` is the vehicle authoring and physics contract.
- Teleport, inversion, recovery, and periodic wrapping move the chassis and all
  four wheel bodies by the same delta. They also set `Vehicle.contacts_stale`:
  contact manifolds are world-space, so the next tire-force pass skips them for
  one fixed tick while Avian's narrow phase refreshes contacts. Avian's contact
  status queue and island bookkeeping then handle the graph transition. Do not
  manually remove `ContactGraph`/`ConstraintGraph` entries; doing so without the
  corresponding island/status handling can panic.
- The control socket has `roll ANGLE [HEIGHT]` for repeatable side-impact tests
  and detailed `status` diagnostics for suspension lengths, contacts, loads,
  wheel spin, wheel transforms, and chassis rotation.

## Terrain collision

- Current height-only maps use a Parry heightfield collider built from the same
  grid samples and triangulation as the render mesh, with
  `HeightFieldFlags::FIX_INTERNAL_EDGES`. `Array2` is column-major, so the
  heights are constructed by row/column indices rather than flattened from the
  render buffer. The canonical tile and eight neighbours each use this collider.
  A plain trimesh gives cylinder wheels inconsistent shared-edge contact
  normals and can pump the suspension/yaw even with no tire input. True
  overhang/cave maps need a separate arbitrary-triangle collision contract.

## Menu and content catalog

- Normal launches open a main menu with one **Free roam** button. Its guided
  flow is a scrollable vehicle preview grid -> map preview grid -> review,
  then Start through the same `MenuRequest` path used by the local control
  socket. Card activation and socket selection share the same transitions.
- `ContentCatalog` loads all JSON entries listed in `assets/content/manifest.json`
  (`vehicles` and `maps` arrays); legacy singular `vehicle`/`map` fields remain
  accepted. `Content` is the active gameplay selection and changes only when
  free roam starts. Menu browsing does not spawn or mutate the world.
- Map JSON may include a `surface` block (`kind`, `grip_multiplier`, optional
  `texture`, and optional `texture_tile_size`). It defaults to legacy dirt
  behavior. `grid_map` is a completely flat 320 m asphalt map with a seamless
  5 m procedural grid texture and 1.35 tire-grip multiplier; `red_dunes` keeps
  its original desert material and grip. Surface labels, generated previews,
  and minimap colors follow the active map.
- `--skip-menu` (alias `--free-roam`) bypasses the menu for existing automation.
  Headless menu and gameplay screenshots both use the same off-screen render
  target.
- `MenuPreviews` caches thumbnails once: vehicle JSON may provide an optional
  `preview` PNG (older mods get a colour-matched fallback), while map previews
  are generated from the actual terrain unless a PNG is supplied. The grids
  use Bevy `ScrollArea` for larger catalogs.
- Socket menu commands include `menu free-roam`, `menu back`, `menu car ID`,
  `menu track ID`, `menu prev-car`, `menu next-car`, `menu prev-track`,
  `menu next-track`, and `menu start`. Selecting a card advances vehicle -> map
  -> review; Back goes one step back. `status` reports the detailed screen and
  selection (`free_roam`, `free_roam_map`, `free_roam_review`, `playing`).

## Milestone 1

- Bevy 0.20 + Avian 0.8, custom 120 Hz rigid-wheel vehicle physics with four
  physics substeps. Blender 5 `.blend` sources are the authoring format for
  vehicles and static map props; Bevy loads binary glTF (`.glb`) through
  `bevy_gltf` and `WorldAssetRoot`.
- `dune_rattler` has an angular open-cabin body, racing decals, linked shared
  fixtures, and a unit off-road wheel reused by all four driving wheels and
  the spare. Shared fixture collections are roll cage, light bar, and seat.
- Vehicle JSON includes `model`, `wheel_model`, source wheel dimensions,
  `collider_size` (loading fallback only), and reusable `fixtures` with
  position/rotation/scale. Drivetrain tuning is data-driven:
  `engine_torque`, `rolling_resistance`, and `aerodynamic_drag` (kg/m). The
  base Dune Rattler uses 1200 Nm, 0.012 rolling resistance, and 1.1 quadratic
  air drag for approximately 150 km/h on flat terrain.
- Rolling resistance is a load-based force opposing contact velocity in both
  forward and reverse, with a small zero-speed dead zone. Air drag is quadratic
  and opposes chassis velocity; neither directly sets vehicle speed.
- `shared/rocks.blend` contains four marked, flat-based rock collections;
  `models/shared/rocks/rock_*.glb` are their runtime exports. Map rock entries
  use `model`, `position`, `rotation`, and `scale`, not radius/height cylinders.
  Static props use Avian `ColliderConstructorHierarchy` with `TrimeshFromMesh`,
  preserving concavities and instance transforms. `src/model.rs` shares GLB
  scene loading and static collision configuration.
- Blender mesh extras `racetral_collision` and `racetral_soft_body` control the
  physics contract for current and future vehicles. Solid body/fixture primitives
  generate convex-hull colliders (planar fallback: trimesh); deformable body
  primitives generate welded mass-spring particle meshes from the same GLB.
  The temporary JSON box is removed after model collision arrives.
- `src/softbody.rs` integrates world-space particles at 120 Hz with structural
  springs, chassis anchors, bounded deformation, impact response, and sphere
  collision casts. Rigid colliders remain the stable chassis collision proxy.
  Spatial queries exclude chassis descendants and independent wheel colliders.
- `Paint_Body` and `Paint_Accent` Blender materials are overridden by JSON
  colours. Deformable imported meshes are cloned per vehicle; rigid details can
  share the original mesh.
- Free roam only; no AI or race modes yet. First-person is the default camera;
  chase view is available with C or `--chase`. The chase camera is centered
  behind a yaw-only heading, uses frame-rate-independent damped follow, keeps
  the world horizon upright during chassis rolls/flips, and wraps with the map.
- Point velocities use Avian's center-of-mass frame. The chassis keeps a fixed
  authored center-of-mass reference for stable joint frames while inertia is
  derived from generated compound colliders and JSON mass is preserved.
- Periodic maps spawn a canonical terrain/prop tile plus eight neighbours.
  Terrain mesh, material, and trimesh collider handles are shared by the 3×3
  transforms; every rock GLB is also instanced with matching static collision.
  The chassis and wheel bodies remain in canonical wrapped coordinates, while
  the chase camera and soft bodies compensate for the wrap delta. Ramps evaluate
  neighbouring periodic images and terrain grain uses integer wave frequencies
  so heights, normals, and colours match at edges. `camera::fog_range` shortens
  fog only when needed to keep the finite render set covering small-map views.

## Tools

- `tools/build_blender_assets.sh` rebuilds all supplied `.blend` files, GLBs,
  `docs/renders/dune_rattler.png` plus `docs/renders/rocks.png`, and copies the
  vehicle render to `assets/previews/vehicles/dune_rattler.png`. It handles
  Blender's NumPy setup. Exports use only the active asset scene, excluding
  preview scenes and stale selections.
- `tools/export_blender_glb.sh path/to/file.blend --collection Body --output
  path/to/file.glb` exports future Blender collections; it also works with the
  multi-scene rock library.
- `cargo run -- --screenshot-path /tmp/view.png` captures through Bevy's GPU
  readback and exits; `--chase` and `--screenshot-delay N` are also supported.
- F2/F12 saves interactive screenshots.
- `cargo run -- --control-socket /tmp/racetral.sock` enables local programmatic
  control. See `CONTROL.md` and `tools/control.py`; socket commands need no focus,
  but ordinary launch still opens a window. Use `--skip-menu` for direct gameplay
  automation or the `menu ...` commands to navigate the menu.
- For gameplay tests that must never open a window, use
  `env -u DISPLAY -u WAYLAND_DISPLAY cargo run -- --headless --skip-menu --control-socket /tmp/racetral.sock`.
  Omit `--skip-menu` to test the menu itself. Headless disables winit and the
  primary window, renders to an off-screen GPU image, and supports driving,
  camera, status, screenshot, and quit commands. `teleport X Z [YAW]` places the
  car on the terrain for repeatable prop collision and screenshot tests.
- `--fast-forward` implies headless mode and removes the schedule runner's
  real-time sleep. It uses Bevy `TimeUpdateStrategy::FixedTimesteps(8)`: each
  rendered frame runs eight ordinary 120 Hz ticks, preserving the physics dt.
  Commands are applied between batches; screenshot delays still count rendered
  frames. Parsing and an exact fixed-step batch regression are in
  `src/fast_forward.rs`.
- Blender sources: `assets/blender/`; runtime models: `assets/models/`.
  Authoring and coordinate conventions are in `assets/blender/README.md` and
  `docs/VEHICLES.md`.

## Headless physics stress tools

- `src/stress.rs` implements the socket stress-test API. Rigid cuboids,
  spheres, and cylinders use Avian primitive colliders and Bevy primitive
  meshes. `spawn stack` creates a group of cuboids with shared mesh/material
  handles; stack group IDs can be used as force targets. Compact `stack N` and
  `stack NxNxN` forms are available in addition to explicit `X Y Z NX NY NZ`.
- Soft stress shapes use `DeformableShapePart` and the existing welded
  mass-spring solver in `src/softbody.rs`, with an Avian rigid collision proxy
  supplying root motion and contacts. `resolution` controls mesh/particle
  density; physical `density` is independent. This is a debug deformation
  model, not a future full volumetric soft-body implementation.
- `StressObject` marks spawned shapes, soft shapes, and cars. The original
  free-roam player is intentionally unmarked, so `status` and `force player`
  remain deterministic when additional cars exist. `force`/`impulse` support
  IDs, stack groups, `rigid`, `soft`, `cars`, `all`, and `player`, with optional
  world-space application points and torque. `clear` also removes unparented
  wheels and suspension joints belonging to spawned cars.
- Stress commands require an active free-roam world (`--skip-menu` or
  `menu start`). They return responses after execution; large requests use a
  longer socket/client timeout. See `CONTROL.md` for the complete grammar.

## Validation

- `cargo test` passes 66 tests (65 library tests plus the main wrap regression).
  Coverage includes menu/catalog flow, generated
  previews, surface presets and flat-grid terrain, heightfield heights and
  internal-edge handling, asset references and exact static mesh collision,
  soft-body construction/impact/settling, suspension limits/contact/load/tire
  basis, implicit wheel-spin residuals and stability, prismatic anchor-motor
  compensation, rolling resistance and drag, periodic terrain, camera wrapping,
  and the ECS regression that wraps chassis and wheel bodies together while
  invalidating stale contacts.
- `cargo clippy --all-targets -- -D warnings` and `git diff --check` pass.
  `tools/blender/build_assets.py` and `tools/control.py` also pass Python
  compilation checks.
- Windowless stress validation covered rigid and soft primitive spawning,
  additional cars, individual/group/player forces and impulses, deterministic
  player status, cleanup of spawned car wheels/joints, and a 10x10x10 stack
  (1,000 cuboids) with group force and cleanup. A pipelined socket test also
  verified spawn → list → force → clear ordering. Stress instability and
  performance tuning are intentionally left for a future session.
- Windowless socket validation covered straight driving/steering, side roll,
  inversion/recovery, teleport invalidation, and seam crossings in both directions
  on Grid Map and Red Dunes. The jointed wheels remained attached and the car
  continued driving after wrapping; fast-forward seam driving also passed.
  Grid Map straight driving remains centered through high-speed wraps with the
  heightfield collision shape; Red Dunes ramps and rough terrain were exercised
  with the per-substep motor compensation.
- Windowless guided-menu validation covered main menu -> vehicle grid -> map
  grid -> review -> selected-world start. First-person, chase, side-roll, seam,
  menu, and gameplay GPU captures were inspected; modeled hubs/links were
  attached and terrain remained continuous across the seam.
- Xvfb windowed presentation is not a reliable fallback in this environment
  (Vulkan reported no DRI3 support and the GL backend found no adapter). Use the
  no-display `--headless` path for automated rendering tests.

## Next physics/graphics work

- Tune suspension/tire feel over jumps and rough terrain and refine cockpit
  framing/impact response. Evaluate softer tire deformation and cross-panel
  soft-body constraints as vehicle content grows; current soft bodies are
  chassis-attached per imported body primitive.
- Add a dependent/solid-axle constraint model and content contract if a future
  vehicle needs one. Add general triangle-map features (overhangs/caves), AI,
  and game modes in later milestones. Wheels should only detach after genuinely
  extreme impacts.
