# Racetral working memory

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

- Bevy 0.20 + Avian 0.8, custom 120 Hz raycast vehicle physics.
- Blender 5 `.blend` sources are the authoring format for vehicles and static
  map props; Bevy loads binary glTF (`.glb`) through `bevy_gltf` and
  `WorldAssetRoot`.
- `dune_rattler` has an angular open-cabin body, racing decals, linked shared
  fixtures, and a unit off-road wheel reused by all four driving wheels and
  the spare. Shared fixture collections are roll cage, light bar, and seat.
- Vehicle JSON includes `model`, `wheel_model`, source wheel dimensions,
  `collider_size` (loading fallback only), and reusable `fixtures` with
  position/rotation/scale. Drivetrain tuning is also data-driven:
  `engine_torque`, `rolling_resistance`, and `aerodynamic_drag` (kg/m). The
  base Dune Rattler uses 1200 Nm, 0.012 rolling resistance, and 1.1 quadratic
  air drag for approximately 150 km/h on flat terrain.
- Rolling resistance is a load-based force opposing the contact velocity in
  both forward and reverse, with a small zero-speed dead zone. Air drag is
  quadratic and opposes chassis velocity; neither directly sets vehicle speed.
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
- `Paint_Body` and `Paint_Accent` Blender materials are overridden by JSON
  colours. Deformable imported meshes are cloned per vehicle; rigid details can
  share the original mesh.
- Free roam only; no AI or race modes yet. First-person is the default camera;
  chase view is available with C or `--chase`. The chase camera is centered
  behind a yaw-only heading, uses frame-rate-independent damped follow, keeps
  the world horizon upright during chassis rolls/flips, and wraps with the map.
- Suspension rays count as grounded only within actual wheel reach (rest length
  + travel + radius); the small triangle-edge ray margin never applies force.
  Damper velocity is
  projected from mount velocity onto the hit normal and ray, accounting for terrain
  motion instead of treating chassis vertical velocity as compression. Tire forces
  use a basis projected onto the hit surface. `vehicle_physics` uses `Time<Fixed>`.
  Point velocities use Avian's center-of-mass frame; inertia and center of mass
  are derived from the generated compound colliders while JSON mass is preserved.
  Spatial queries exclude the complete vehicle hierarchy to avoid self-hits.
- Periodic maps spawn a canonical terrain/prop tile plus eight neighbours.
  Terrain mesh, material, and trimesh collider handles are shared by the 3×3
  transforms; every rock GLB is also instanced with matching static collision.
  The vehicle remains in canonical wrapped coordinates, while the chase camera
  and soft bodies compensate for the wrap delta. Ramps evaluate neighbouring
  periodic images and terrain grain uses integer wave frequencies so heights,
  normals, and colours match at edges. `camera::fog_range` shortens fog only
  when needed to keep the finite render set covering small-map views.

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
  automation or the `menu ...` commands to navigate the new menu.
- For gameplay tests that must never open a window, use
  `env -u DISPLAY -u WAYLAND_DISPLAY cargo run -- --headless --skip-menu --control-socket /tmp/racetral.sock`.
  Omit `--skip-menu` to test the menu itself and use the `menu ...` socket
  commands. Headless disables winit and the primary window, renders to an
  off-screen GPU image, and supports the same driving, camera, status,
  screenshot, and quit commands. `teleport X Z [YAW]` places the car on the terrain for repeatable
  prop collision and screenshot tests.
- `--fast-forward` implies headless mode and removes the schedule runner's
  real-time sleep. It uses Bevy `TimeUpdateStrategy::FixedTimesteps(8)`: each
  rendered frame runs eight ordinary 120 Hz ticks, preserving the physics dt.
  Commands are applied between batches; screenshot delays still count rendered
  frames. Parsing and an exact fixed-step batch regression are in
  `src/fast_forward.rs`.
- Blender sources: `assets/blender/`; runtime models: `assets/models/`.
  Authoring and coordinate conventions are in `assets/blender/README.md`.

## Validation

- `cargo test` (47 tests), including menu button activation, grid flow,
  generated previews, menu/catalog selection and legacy manifest checks,
  backward-compatible surface presets, flat Grid Map heights/normals, asphalt
  texture contrast, and map grip multipliers, base
  vehicle/rock JSON and referenced asset checks, exact static
  triangle-mesh collision selection, welded soft-body
  construction, impact response, bounded/static settling,
  suspension contact, slope-damper, landing, tire-basis, forward/reverse
  rolling resistance, quadratic drag, periodic ramp/normal edge regressions,
  small-map fog coverage, and chase-camera centering, roll, damping, and
  map-wrap regressions.
- `cargo clippy --all-targets -- -D warnings`.
- Blender rebuild and generic export helper verified; linked library paths and
  asset-marked collections checked by reopening the vehicle and rock `.blend`
  files. Generic exports for all four rocks match the supplied GLB JSON and
  exclude the preview scene.
- Live socket tests verified acceleration, steering, braking, status, screenshot,
  camera/recovery commands, and clean quit without synthetic window input.
  Final drivetrain checks reached about 150.5 km/h and 100 km/h in about 10
  seconds on a temporary flat map; the original dunes were restored afterward.
  Initialization generated 111 model colliders and 35 soft bodies. An `invert`
  socket test verified the upside-down roof rests on the terrain at y≈1.36 and
  `recover` returns to the upright ride height y≈1.04; a long drive also crossed
  the map seam without NaNs, and GPU captures passed after the center-of-mass
  correction. The windshield is a thin solid pane with rigid collision.
- Windowless seam validation drove from x=154 through +X wrapping to negative
  x with sustained speed and grounded suspension. Chase and first-person GPU
  captures showed continuous terrain on both sides; a temporary edge rock also
  exercised copied static-prop collision and was removed afterward.
- Grid Map socket validation selected `grid_map` through the guided menu,
  drove at flat y≈1.04, displayed `ASPHALT` in the HUD, and wrapped from x=154
  to negative x with continuous terrain. GPU captures verified the gray asphalt,
  repeating light grid lines, first-person/chase views, minimap, and the Grid
  Map menu thumbnail; both test processes exited cleanly.
- No-display headless runs (`DISPLAY` and `WAYLAND_DISPLAY` unset) verified both
  automatic PNG capture and scripted throttle/steering, status, camera switching,
  socket screenshot, and clean quit. The HUD and vehicle rendered correctly.
- Fast-forward socket validation drove about 122 m in two wall-clock seconds,
  versus about 7.4 m in the equivalent normal-headless run, and exited cleanly.
  The menu flow was also captured and exercised windowlessly: main menu,
  vehicle preview grid, map preview grid, review, selected-world start,
  gameplay HUD, Back navigation, and clean quit. Direct
  `--skip-menu --fast-forward` driving was rechecked after the menu refactor.
  Automatic fast-forward PNG capture also succeeded. The new Bevy scheduling
  test verifies exact fixed-step batches and unchanged 120 Hz timestep.
- Final guided-menu GPU captures verified the Blender vehicle thumbnail,
  terrain-derived map thumbnail, review cards, and all Back transitions. A
  final `--skip-menu` headless capture also passed after the menu refactor.
- Xvfb windowed presentation was not a reliable fallback in this environment
  (Vulkan reported no DRI3 support and the GL backend found no adapter). Use the
  no-display `--headless` path for automated rendering tests.
- In-engine first-person and chase screenshots verified the Blender body,
  shared fixtures, shared wheels, and JSON paint overrides. The revised chase
  camera was also checked with automatic and scripted-driving headless captures.
  A socket teleport/drive test placed the car beside `rock_a`, drove into it,
  and stopped at the imported surface (z≈-14.58 with the rock at z=-18), with
  the Blender rock visible in the GPU capture.

## Next physics/graphics work

- Tune suspension/tire feel over jumps and rough terrain and refine cockpit
  framing/impact response. Evaluate softer tire deformation and cross-panel
  soft-body constraints as vehicle content grows; current soft bodies are
  chassis-attached per imported body primitive.
- Add general triangle-map features (overhangs/caves), AI, and game modes in
  later milestones. Wheels should only detach after genuinely extreme impacts.
