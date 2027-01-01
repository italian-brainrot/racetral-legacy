# Engine-neutral physics scenarios

Racetral has a standalone physics benchmark runner, separate from free roam and
its menu. It is intended for comparing physics implementations, not for playing
a game mode. The input files describe a world and its initial conditions; they
do **not** contain Avian forces, contact hooks, collider constructors, tire
models, or track solvers.

## Run

```sh
# List every scenario and case.
cargo run --bin physics_scenarios -- --list

# Run one case with GPU screenshots and diagnostics.
env -u DISPLAY -u WAYLAND_DISPLAY cargo run --bin physics_scenarios -- \
  --scenario sedan_crash --case sedan_16m_s_0deg \
  --output target/physics-scenarios

# Run every case in a scenario, or every supplied scenario.
cargo run --bin physics_scenarios -- --scenario top_fuel_wheelie
cargo run --bin physics_scenarios -- --all

# Fast diagnostic runs without GPU readback.
env -u DISPLAY -u WAYLAND_DISPLAY cargo run --bin physics_scenarios -- \
  --scenario car_rolling --no-screenshots
```

The only currently registered adapter is `--engine avian` (the default). The
CLI deliberately rejects unknown engine names instead of silently running a
different implementation. Adapters implement the small `PhysicsEngine` trait
in `src/scenarios/mod.rs`; a future adapter can be added without changing the
scenario JSON or the Blender assets.

Each run writes:

```text
<output>/<scenario>/<case>/
  report.json          # status, warnings, captures and aggregate diagnostics
  telemetry.jsonl      # one JSON object per sampled fixed tick
  captures/*.png       # when screenshots are enabled
```

`report.json` is written for failed runs too. A scenario completing is not a
claim that it passed a physics quality threshold; compare the raw telemetry and
aggregate values between engines. `finite` and `error` make non-finite states
visible. Capture statuses are `saved`, `skipped`, `not_triggered`, or
`capturing` (the last is only visible while a run is active).

## Supplied scenarios

| Scenario | Cases | What it describes |
| --- | --- | --- |
| `sedan_crash` | 8, 16 and 24 m/s at 0° and 25° yaw | A 1970s sedan with separate deformable panels hits a wall. Captures include approach, impact and post-impact deformation. |
| `top_fuel_wheelie` | full-throttle launch | A top fuel dragster with small front wheels, large rear wheels, high rear torque and wheelspin. Captures track launch and pitch. |
| `tank_bumpy` | rough-terrain traversal | A tank with separate continuous-track meshes drives over deterministic bumps and spikes. |
| `cylinder_rolling` | flat free roll | A cylinder with matched initial linear/angular velocity should remain stable. |
| `car_rolling` | flat free roll | A car with matched initial wheel spin, zero unpowered spin damping and no continuing driver input. |

The sedan file uses a base case plus per-case overrides. This keeps a speed and
angle matrix editable without duplicating the vehicle description. Add another
case to `scenarios/sedan_crash.json`, or add a file to
`scenarios/manifest.json` for a new suite.

## The neutral contract

A scenario file has a schema version, an ID, a base `CaseSpec`, and optional
case overrides. A case contains:

- `world`: gravity, a procedural terrain description, and optional static
  obstacles;
- `actors`: rigid primitives or vehicle descriptions, including model paths,
  initial pose/velocity, mass and visual dimensions;
- `controls`: fixed-tick throttle, steering, brake, handbrake and optional
  differential track inputs;
- `captures`: absolute-tick or first-impact-triggered GPU captures with fixed
  or follow cameras;
- `duration_ticks`, `telemetry_every_ticks`.

Asset paths are relative to `assets/` and may not be absolute or contain `..`.
The scenario assets are intentionally **not** in the normal vehicle catalog;
they cannot change free-roam content.

### Wheels, tracks and propulsion

A wheeled actor has a `wheels` array. Each wheel declares its ID, chassis-local
mount, physical radius/width, visual GLB and source dimensions, mass, driven and
steering flags. `initial_omega` and `initial_compression` describe the initial
state. The current adapter requires four wheels because it reuses the game's
independent suspension; another engine may support a different count.

A tracked actor has a `tracks` array instead. Each track declares its visual
GLB, local transform, length/width/radius and signed drive fraction. Track
collision, deformation, belt motion and differential locomotion are adapter
responsibilities, not fields hidden in the Blender file.

`drivetrain.torque_per_wheel` is torque applied to a driven wheel, never a
scripted chassis force. `wheel_spin_damping` controls unpowered spin decay; zero
is free rolling. Initial linear velocity and initial wheel spin are initial
conditions, not continuing external forces. This distinction is important for
the rolling regressions and for engines that must implement traction themselves.

`dimensions` is visual bounds information and a temporary loading fallback for
the current adapter. It is not a requirement that another engine use a box
collider. Likewise, Blender extras can guide an adapter but do not prescribe a
universal collider or soft-body algorithm.

### Terrain, impacts and captures

Terrain kinds are `flat`, `bumps`, and `spikes`. The current adapter samples the
same deterministic height function for its render mesh and heightfield. Future
adapters should reproduce the documented function or deliberately record a
different terrain interpretation in their adapter notes.

A capture can use `tick`, or `impact_delay_ticks` relative to the first
significant actor/obstacle contact. Impact detection is adapter-specific. The
runner pauses fixed simulation while a screenshot is being read back, then
resumes at the same fixed timestep. A discarded warmup capture happens before
tick zero so shader compilation does not produce a blank first scenario image.
For follow cameras, `yaw_offset` is `0` behind the actor and `π/2` at its right
side. All sedan crash, top fuel dragster, and tank captures use `π/2` for
consistent side views; the cylinder and car rolling scenarios retain chase
views.

Telemetry includes actor pose, linear/angular velocity, up/forward vectors,
maximum panel displacement, wheel spin/load/contact state and impact events.
The summary includes height/speed/orientation extrema, distance travelled,
wheel-spin/load ranges and maximum deformation. It is diagnostic data, not a
universal pass/fail policy.

## Current Avian adapter limitations

The current adapter is a useful baseline, but it is not a completed custom
physics engine:

- Requested soft tires currently use the game's rigid cylinder wheel proxies.
  The report includes a warning for every such actor.
- The current soft-body system is a bounded, chassis-attached mass-spring
  approximation. It is not a universal soft-body collision contract.
- A tracked actor is represented by four hidden rigid wheel proxies with the
  authored track meshes as visuals. This is **not** continuous-track physics.
  The warning is included in `report.json`.
- The game's tire force application does not guarantee a wheelie. The dragster
  scenario records the resulting pitch instead of adding a scripted pitching
  force to make the test look successful.
- The current vehicle system has one global driver input. Use one vehicle per
  case for deterministic multi-vehicle comparisons; the adapter warns about
  this limitation.
- Track-proxy wheel visuals are hidden so the authored continuous track meshes
  remain visible. Other scenario vehicles retain the current game's suspension
  visuals as part of the baseline adapter.

These are adapter limitations, not changes to the neutral scenarios. A future
physics session should implement the requested soft tires and tracks behind its
own adapter and should expect to modify that adapter as its solver matures.

## Blender assets

Editable sources are in `assets/blender/scenarios/`; runtime GLBs are in
`assets/models/scenarios/`. Rebuild all three sets with:

```sh
tools/build_scenario_blender_assets.sh
```

Individual rebuilds are also available:

```sh
source tools/blender_env.sh
racetral_blender --factory-startup --python-exit-code 1 \
  --python tools/blender/build_scenario_sedan.py
racetral_blender --factory-startup --python-exit-code 1 \
  --python tools/blender/build_scenario_dragster.py
racetral_blender --factory-startup --python-exit-code 1 \
  --python tools/blender/build_scenario_tank.py
```

The body, wheel and track collections are exported separately. Preview scenes
are not exported. Blender uses metres, Z up and -Y forward; Racetral's glTF
conversion presents Y up and -Z forward.

## Future engine session checklist

1. Implement `PhysicsEngine` for the new solver and register it in the CLI;
   leave `scenarios/` and the Blender GLBs unchanged unless the scenario itself
   needs a new neutral capability.
2. Implement soft-tire and continuous-track behavior behind that adapter. Do
   not substitute hidden wheel proxies and call them equivalent.
3. Preserve the fixed-step contract and drive vehicles through wheel/track
   spin. Initial velocity is allowed as an initial condition; a continuing
   chassis force is not a substitute for traction.
4. Run `--all --no-screenshots` first, then a screenshot case for each vehicle
   family. Inspect `report.json`, non-finite flags, impact events and the PNGs.
5. Compare the same case IDs across engines. Record solver-specific tuning in
   adapter documentation, not by changing the shared scenario to make a result
   look better.

## Validation

```sh
cargo test
cargo clippy --all-targets -- -D warnings
# Windowless diagnostic smoke tests:
env -u DISPLAY -u WAYLAND_DISPLAY cargo run --bin physics_scenarios -- \
  --scenario cylinder_rolling --no-screenshots
env -u DISPLAY -u WAYLAND_DISPLAY cargo run --bin physics_scenarios -- \
  --scenario car_rolling --no-screenshots
```

For a full screenshot smoke test, run the cylinder or one sedan case and inspect
both the PNGs and `report.json`. The test API is entirely programmatic; no
window-manager key events or screen capture are used.
