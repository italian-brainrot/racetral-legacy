# Racetral working memory

## Milestone 1

- Bevy 0.20 + Avian 0.8, custom 120 Hz raycast vehicle physics.
- Blender 5 `.blend` sources are the vehicle authoring format; Bevy loads
  binary glTF (`.glb`) through `bevy_gltf` and `WorldAssetRoot`.
- `dune_rattler` has an angular open-cabin body, racing decals, linked shared
  fixtures, and a unit off-road wheel reused by all four driving wheels and
  the spare. Shared fixture collections are roll cage, light bar, and seat.
- Vehicle JSON now includes `model`, `wheel_model`, source wheel dimensions,
  `collider_size`, and reusable `fixtures` with position/rotation/scale.
- `Paint_Body` and `Paint_Accent` Blender materials are overridden by JSON
  colours. Imported body meshes are cloned per vehicle for soft-body deformation.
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

## Tools

- `tools/build_blender_assets.sh` rebuilds all supplied `.blend` files, GLBs,
  and `docs/renders/dune_rattler.png`. It handles Blender's NumPy setup.
- `tools/export_blender_glb.sh path/to/file.blend --collection Body --output
  path/to/file.glb` exports future Blender collections.
- `cargo run -- --screenshot-path /tmp/view.png` captures through Bevy's GPU
  readback and exits; `--chase` and `--screenshot-delay N` are also supported.
- F2/F12 saves interactive screenshots.
- `cargo run -- --control-socket /tmp/racetral.sock` enables local programmatic
  control. See `CONTROL.md` and `tools/control.py`; socket commands need no focus,
  but ordinary launch still opens a window.
- For tests that must never open a window, use
  `env -u DISPLAY -u WAYLAND_DISPLAY cargo run -- --headless --control-socket /tmp/racetral.sock`.
  Headless disables winit and the primary window, renders to an off-screen GPU
  image, and supports the same driving, camera, status, screenshot, and quit commands.
- Blender sources: `assets/blender/`; runtime models: `assets/models/`.
  Authoring and coordinate conventions are in `assets/blender/README.md`.

## Validation

- `cargo test` (20 tests), including base vehicle JSON, referenced asset checks,
  suspension contact, slope-damper, landing, tire-basis, and chase-camera
  centering, roll, damping, and map-wrap regressions.
- `cargo clippy --all-targets -- -D warnings`.
- Blender rebuild and generic export helper verified; linked library paths and
  asset-marked collections checked by reopening the vehicle `.blend`.
- Live socket tests verified acceleration, steering, braking, status, screenshot,
  camera/recovery commands, and clean quit without synthetic window input.
  A final mound/ramp drive and GPU screenshot also passed after the suspension fix.
- No-display headless runs (`DISPLAY` and `WAYLAND_DISPLAY` unset) verified both
  automatic PNG capture and scripted throttle/steering, status, camera switching,
  socket screenshot, and clean quit. The HUD and vehicle rendered correctly.
- Xvfb windowed presentation was not a reliable fallback in this environment
  (Vulkan reported no DRI3 support and the GL backend found no adapter). Use the
  no-display `--headless` path for automated rendering tests.
- In-engine first-person and chase screenshots verified the Blender body,
  shared fixtures, shared wheels, and JSON paint overrides. The revised chase
  camera was also checked with automatic and scripted-driving headless captures.

## Next physics/graphics work

- Tune suspension/tire feel over jumps and rough terrain and refine cockpit
  framing/impact response.
- Add general triangle-map features (overhangs/caves), AI, and game modes in
  later milestones. Wheels should only detach after genuinely extreme impacts.
