# Racetral

A modern reimagining of 1nsane, built with Bevy and Avian. This first milestone
is a single-player free-roam prototype with one data-driven off-road pickup and
two seamless maps: rolling desert dunes and a flat asphalt grid map.

## Run

```sh
cargo run
```

The game opens on the main menu. Click **Free roam** to choose a vehicle from
the preview grid, then choose a track from the map preview grid. A final review
screen confirms both selections before **Start free roam**. The grids are
populated from every vehicle and map listed in `assets/content/manifest.json`;
adding JSON content does not require a Rust rebuild. Vehicle thumbnails can be
provided in JSON, while map thumbnails are generated from the actual terrain.

For automation or a quick return to the prototype, `--skip-menu` (or
`--free-roam`) starts directly with the first catalog vehicle and map:

```sh
cargo run -- --skip-menu
```

Controls in free roam:

- **W / S** — throttle; brake and reverse
- **A / D** — steer
- **Space** — handbrake
- **C** — first-person / chase camera
- **R** — flip the vehicle upright at its current position
- **F2 / F12** — save a PNG screenshot in `screenshots/`
- **Escape** — quit

The default camera is a centered cockpit view. The slightly offset chase camera
is intended for inspecting the model and tuning the suspension.

For automated gameplay tests, `--fast-forward` runs the simulation without
real-time frame pacing. It implies `--headless`, uses the same 120 Hz fixed
physics timestep, and executes fixed-step batches instead of making physics
wait for wall-clock time:

```sh
cargo run -- --fast-forward --skip-menu --control-socket /tmp/racetral.sock
```

Normal launches and `--headless` without this flag retain real-time behavior.
See `CONTROL.md` for menu commands, socket-driven fast-forward tests, and
screenshot timing.

## Current milestone

- Main menu and guided free-roam vehicle/map preview grids with review
- Data-driven content catalog with legacy single-content manifest support
- Fixed-step rigid-body chassis with four independent rigid-wheel suspension
  corners, prismatic joints, modeled hubs, wishbones, coilovers, and half-shafts
- Model-generated compound convex collision for body panels, roof, cage, and fixtures
- Welded fixed-step mass-spring soft bodies with world collision and impact response
- Wheel angular dynamics, tire slip, braking, reverse, and handbrake
- Blender-authored low-poly buggy with reusable wheel and fixture glTF assets
- Four Blender-authored rock variants with exact model-derived triangle collision
- Periodic 3×3 terrain and static-prop tiles with matching collision, seamless
  ramps, and small-map fog coverage
- Data-driven dirt/asphalt surfaces with map grip multipliers and procedural
  desert or repeating asphalt-grid materials; Grid Map is completely flat
- Model-derived inertia with a stable authored chassis reference and
  center-of-mass-correct point velocities
- First-person and chase cameras, speed/gear HUD, and minimap
- In-engine GPU screenshot capture, including windowless `--headless` capture
- Local Unix-socket programmatic menu, driving, camera, screenshot, status, and quit
- Headless physics stress commands for static/dynamic primitives, cuboid stacks,
  configurable soft shapes, additional cars, object listing/cleanup, forces, and impulses

No AI opponents or race modes are enabled yet. The vehicle and map JSON files in
`assets/content/` are the first modding interface; see `assets/content/README.md`.
Vehicle and static prop meshes are authored in Blender; see
`assets/blender/README.md` for the shared wheel/fixture/rock libraries and export
commands. The vehicle and suspension authoring/physics contract is in
`docs/VEHICLES.md`. Rebuild the supplied assets with
`tools/build_blender_assets.sh`, or export a new collection with
`tools/export_blender_glb.sh`. Map rock entries
reference those GLBs directly. See `CONTROL.md` for the socket protocol,
windowless headless test runs, and screenshot CLI options.

## Physics scenario benchmark

The standalone `physics_scenarios` binary runs engine-neutral crash, wheelspin,
rough-terrain and rolling-stability scenarios without entering free roam. It
writes fixed-tick telemetry, aggregate diagnostics and optional headless GPU
screenshots. The current Avian adapter reports its rigid-tire and track-proxy
limitations explicitly; future physics engines can implement the same scenario
contract without changing the Blender assets.

```sh
cargo run --bin physics_scenarios -- --list
env -u DISPLAY -u WAYLAND_DISPLAY cargo run --bin physics_scenarios -- \
  --scenario sedan_crash --case sedan_16m_s_0deg
```

See `docs/PHYSICS_SCENARIOS.md` for the scenario format, output layout, model
rebuild command and adapter limitations.

## Development

```sh
cargo fmt
cargo test
cargo clippy --all-targets -- -D warnings
# Windowless menu capture:
env -u DISPLAY -u WAYLAND_DISPLAY cargo run -- --headless \
  --screenshot-delay 120 --screenshot-path /tmp/racetral-menu.png
# Windowless gameplay capture (bypass the menu):
env -u DISPLAY -u WAYLAND_DISPLAY cargo run -- --headless --skip-menu --chase \
  --screenshot-delay 120 --screenshot-path /tmp/racetral.png
# Uncapped fixed-step gameplay test (fast-forward implies --headless):
env -u DISPLAY -u WAYLAND_DISPLAY cargo run -- --fast-forward --skip-menu \
  --control-socket /tmp/racetral.sock
tools/build_blender_assets.sh  # optional: rebuild Blender sources and GLBs
```

See `CONTROL.md` for the headless stress-test command grammar and examples,
including 10×10×10 stacks, soft-mesh resolution, and force targeting.

Physics runs at 120 Hz. `--fast-forward` batches exact fixed steps and removes
only the test runner's real-time sleep; it never increases the physics `dt`.
The chassis and independent wheel bodies use Avian for collision, joints, and
spatial queries; the tire model is implemented in `src/vehicle.rs` and the
articulated suspension assembly in `src/suspension.rs`, so they can be replaced
or extended independently of rendering. Static map props use Avian's
mesh hierarchy collider constructor so their imported triangles, rather than a
convex hull or a hand-written primitive, define collision. `src/softbody.rs`
integrates welded particle meshes in world space and writes their deformation back into
the imported mesh buffers. Blender object extras control which primitives are
solid and deformable; see `assets/blender/README.md`.
