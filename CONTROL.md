# Programmatic control and screenshots

Racetral can be driven entirely from a local script. It does **not** need a
focused window, synthetic key events, xdotool, or a window-manager capture API.
The socket commands do not require focus **after launch**, but an ordinary
`cargo run` still creates a window. Use `--headless` for test runs that must not
create one at all.

Normal launches open the main menu. Use `--skip-menu` (or `--free-roam`) when a
test wants to go straight to free roam with the first catalog vehicle and map.

## Fully windowless test runs

```sh
# This also removes display variables, proving that no X/Wayland connection is needed.
env -u DISPLAY -u WAYLAND_DISPLAY cargo run -- \
  --headless --control-socket /tmp/racetral.sock
```

Headless mode disables Bevy's winit event loop and primary window, renders the
same menu, scene, and HUD into a 1280×720 off-screen GPU image, and uses the same
physics and socket commands as interactive mode. It is not a physics-only mode:
the `screenshot` command and `--screenshot-path` still perform GPU readback.

### Fast-forward gameplay tests

Add `--fast-forward` to run gameplay without waiting for real time. The flag
implies `--headless`, so a complete windowless test launch is:

```sh
env -u DISPLAY -u WAYLAND_DISPLAY cargo run -- \
  --fast-forward --skip-menu --control-socket /tmp/racetral.sock
```

Fast-forward executes eight ordinary 120 Hz fixed steps per rendered frame and
removes the headless runner's sleep. It does **not** multiply the fixed `dt`:
vehicle forces, suspension, contacts, and soft-body integration use the same
1/120 s step as normal gameplay. Commands are applied between batches, and the
runner still renders the off-screen scene, so wall-clock throughput depends on
simulation and GPU work rather than a real-time target.

`--screenshot-delay` remains a count of rendered frames. In fast-forward mode,
one such frame advances 8/120 = 1/15 simulated seconds (apart from Bevy's
zero-delta initialization frame), so reduce the delay when a capture should
happen after a particular amount of simulated driving. Socket screenshots and
`quit` work the same way in normal headless mode.

For a single automatic menu capture with no window and no control client:

```sh
env -u DISPLAY -u WAYLAND_DISPLAY cargo run -- \
  --headless --screenshot-delay 120 --screenshot-path /tmp/racetral-menu.png
```

For a gameplay capture, bypass the menu explicitly:

```sh
env -u DISPLAY -u WAYLAND_DISPLAY cargo run -- \
  --headless --skip-menu --chase --screenshot-delay 120 \
  --screenshot-path /tmp/racetral.png
```

The same capture options can be combined with `--fast-forward`. Choose a delay
appropriate for the desired amount of simulated driving. As in normal headless
mode, allow a few frames for shader/asset warmup; very early automatic captures
can be blank while the renderer is still initializing.

For a driving test, start the headless socket command above and then use the
client commands below, finishing with `quit`.

## Start the local control channel

```sh
cargo run -- --control-socket /tmp/racetral.sock
```

The socket is a Unix-domain socket bound to an explicit local path. It is not a
network listener. The game prints the path when the channel is ready.

Send one newline-terminated command per connection, or reuse a connection for
multiple commands. `tools/control.py` is a small standard-library client:

```sh
# Navigate the same menu requests used by the buttons. Selecting a card
# advances to the next step: vehicle grid -> map grid -> review.
python3 tools/control.py /tmp/racetral.sock menu free-roam
python3 tools/control.py /tmp/racetral.sock menu car dune_rattler
python3 tools/control.py /tmp/racetral.sock menu track red_dunes
python3 tools/control.py /tmp/racetral.sock menu start

# Gameplay commands are available after the world has started.
python3 tools/control.py /tmp/racetral.sock status
python3 tools/control.py /tmp/racetral.sock throttle 1
sleep 2
python3 tools/control.py /tmp/racetral.sock steer -0.5
python3 tools/control.py /tmp/racetral.sock throttle 0
python3 tools/control.py /tmp/racetral.sock steer 0
python3 tools/control.py /tmp/racetral.sock camera chase
# Place the car on the terrain beside the first rock for a collision test:
python3 tools/control.py /tmp/racetral.sock teleport -24 -10 0
# Optional roof-collision regression check:
python3 tools/control.py /tmp/racetral.sock invert
sleep 2
python3 tools/control.py /tmp/racetral.sock status
python3 tools/control.py /tmp/racetral.sock recover
sleep 2
python3 tools/control.py /tmp/racetral.sock screenshot /tmp/racetral.png
python3 tools/control.py /tmp/racetral.sock quit
```

## Seam regression

With the same headless socket-enabled launch, drive across the +X edge. The
position should wrap from positive to negative x without losing grounded
suspension, and a chase/first-person screenshot should show continuous terrain:

```sh
python3 tools/control.py /tmp/racetral.sock teleport 154 0 -1.57079632679
python3 tools/control.py /tmp/racetral.sock throttle 1
sleep 2
python3 tools/control.py /tmp/racetral.sock status
python3 tools/control.py /tmp/racetral.sock throttle 0
python3 tools/control.py /tmp/racetral.sock screenshot /tmp/racetral-seam.png
```

A gameplay status response includes speed, world position, and the active
selection, for example:

```text
ok speed=6.51 x=2.42 y=1.08 z=-16.10 gear=D screen=playing vehicle=dune_rattler track=red_dunes
```

While still in a menu, `status` returns the screen and current selection instead.
The guided flow reports `free_roam` (vehicle grid), `free_roam_map` (map grid),
and `free_roam_review` (confirmation):

```text
ok screen=free_roam vehicle=dune_rattler track=red_dunes
```

## Physics stress-test commands

These commands run through the same Unix socket and need no window or focus.
Start with an active free-roam world, for example:

```sh
env -u DISPLAY -u WAYLAND_DISPLAY cargo run -- \
  --headless --skip-menu --control-socket /tmp/racetral.sock
```

Then, in another terminal:

```sh
# Rigid primitives with explicit IDs for later force commands.
python3 tools/control.py /tmp/racetral.sock \
  spawn cuboid 0 8 0 2 2 2 dynamic density=1000 friction=0.7 restitution=0.2 id=box
python3 tools/control.py /tmp/racetral.sock spawn sphere 4 8 0 1 dynamic id=ball
python3 tools/control.py /tmp/racetral.sock spawn cylinder -4 8 0 1 2 dynamic id=cyl

# A 10 x 10 x 10 stack (1,000 cuboids). The position is the center of the
# bottom face by default; counts are X, Y, Z and size is X, Y, Z.
python3 tools/control.py /tmp/racetral.sock \
  spawn stack 8 0 0 10 10 10 1 1 1 dynamic density=100 id=stack

# Soft shapes have a separate mesh resolution and physical density.
python3 tools/control.py /tmp/racetral.sock \
  spawn soft cuboid -8 5 0 2 2 2 resolution=4 density=500 id=softbox
python3 tools/control.py /tmp/racetral.sock spawn car dune_rattler 0 4 8 0.5 id=car

python3 tools/control.py /tmp/racetral.sock objects
python3 tools/control.py /tmp/racetral.sock force box 1000 0 0
python3 tools/control.py /tmp/racetral.sock force stack 100 0 0 point=8,5,0
python3 tools/control.py /tmp/racetral.sock impulse ball impulse=10,0,0
python3 tools/control.py /tmp/racetral.sock clear
```

`spawn` also accepts `key=value` options, which is convenient for scripts:

```text
spawn cuboid position=0,8,0 size=2,2,2 body=static id=wall
spawn sphere position=4,8,0 radius=1 body=dynamic
spawn cylinder position=-4,8,0 radius=1 height=2
spawn stack position=8,0,0 count=10x10x10 size=1,1,1
spawn soft sphere position=-8,5,0 radius=1 resolution=6 density=500
spawn car vehicle=dune_rattler position=0,4,8 yaw=0.5 id=car
force target=box force=1000,0,0 point=0,8,0
```

The direct aliases `cuboid`, `sphere`, `cylinder`, `stack`, `soft`, `car`,
`force`, and `impulse` are equivalent to their `spawn ...` forms. Prefixing a
command with `stress` (for example, `stress objects`) is also supported.

### Shape and stack properties

- `body=static|dynamic` (or a bare `static`/`dynamic` argument) selects the
  Avian rigid-body type. Dynamic bodies default to density `1.0`; `mass`
  overrides density. Other properties are `friction`, `restitution` (0..1),
  `linear_damping`, `angular_damping`, `damping`, `gravity_scale`,
  `velocity=X,Y,Z`, `angular_velocity=X,Y,Z`, `color=#RRGGBB`, and
  `sleeping=enabled|disabled`.
- Cuboids use `size=X,Y,Z` (or `SX SY SZ`); spheres use `radius`; cylinders use
  `radius` and `height`. `rotation=X,Y,Z` is XYZ Euler radians, or use `yaw`.
  `id` assigns a stable object ID; otherwise IDs are allocated automatically.
- `resolution=N` (1..32) controls soft mesh density. Soft cuboids are
  subdivided on every face, so this changes the welded particle count as well
  as the render mesh. Spheres and cylinders use it for their tessellation.
  Physical `density` is independent of `resolution`.
- Stack counts can be written as `NX NY NZ`, `count=NX,NY,NZ`, or
  `count=NxNyN`. A single `N` / `count=N` means `N` per axis (N³ cuboids).
  The compact forms `stack N` and `stack NxNxN` use the origin as their default
  position and also accept trailing body/property options. If `position` is
  omitted in other stack forms, the origin is used as well. `nx`, `ny`, and `nz` can set the
  axes independently. `size` defaults to
  `1,1,1`; `gap` adds space between cuboids, while `spacing=X,Y,Z` directly
  sets center-to-center spacing. `anchor=base` (default) treats the position as
  the bottom-face center; `anchor=center` treats it as the whole stack center.
  Stacks are limited to 100,000 cuboids per command. All cuboids in a stack
  share a mesh/material and have IDs prefixed by the stack group ID.
- Cars use `spawn car VEHICLE_ID [X Y Z] [YAW]`; the vehicle ID defaults to the
  active catalog vehicle and the position defaults to its normal terrain spawn.
  `vehicle=`, `position=`, `yaw=`, `id=`, `mass=`, `velocity=`, and
  `angular_velocity=` are accepted in option form.

Soft stress shapes reuse the game's welded mass-spring deformation solver with
an Avian rigid collision proxy. They are intended for physics stress testing,
not as a replacement for a future full volumetric soft-body implementation.

### Forces, inspection, and cleanup

`force TARGET FX FY FZ [PX PY PZ]` applies an Avian force, optionally at a
world-space point. `impulse` has the same arguments but applies an impulse.
The vector can instead be written as `force=X,Y,Z` or `impulse=X,Y,Z`;
`point=X,Y,Z` and `torque=X,Y,Z` are optional. `TARGET` can be an object ID,
a stack group ID, `rigid`, `soft`, `cars`, `all`, or `player`. `player` refers
to the original free-roam car even when additional cars are spawned.

`objects` returns the number of spawned objects/groups and up to 64 IDs in
`id:kind:group:label` form, plus a truncation count when necessary. Use a stack
group ID to target all of its cuboids without listing every child. `clear`
removes all spawned stress objects, including spawned cars' unparented wheels
and suspension joints; it leaves the original player intact. IDs remain unique
for the lifetime of the process.

## Commands

| Command | Effect |
| --- | --- |
| `menu free-roam` | Open the vehicle preview grid |
| `menu back` | Go back one step (vehicle grid → main menu, map grid → vehicles, review → maps) |
| `menu car ID` / `menu vehicle ID` | During free roam, select a vehicle by its JSON `id` and advance to the map grid |
| `menu track ID` / `menu map ID` | During free roam, select a track by its JSON `id` and advance to review |
| `menu prev-car` / `menu next-car` | Cycle vehicles |
| `menu prev-track` / `menu next-track` | Cycle tracks |
| `menu start` | Start free roam with the current selection |
| `spawn cuboid|sphere|cylinder ...` | Spawn a static or dynamic primitive with properties |
| `spawn stack ...` | Spawn a customizable cuboid grid/stack |
| `spawn soft cuboid|sphere|cylinder ...` | Spawn a deformable primitive with mesh resolution and density |
| `spawn car ID [X Y Z] [YAW]` | Spawn another catalog vehicle |
| `force TARGET ...` / `impulse TARGET ...` | Apply a force or impulse to an object, group, category, or all objects |
| `objects` | List spawned stress objects and stack groups |
| `clear` | Remove spawned stress objects while preserving the original player |
| `throttle -1..1` | Continuous forward/reverse throttle axis |
| `steer -1..1` | Continuous steering axis; positive is left |
| `brake 0..1` | Continuous brake axis without engaging reverse |
| `handbrake 0|1` | Set the handbrake |
| `camera first|chase|toggle` | Set or toggle the camera |
| `recover` | Flip the vehicle upright at its current position and reset soft bodies |
| `invert` | Place the vehicle upside down for collision/recovery testing |
| `roll ANGLE [HEIGHT]` | Place the chassis at a repeatable roll angle and height for sideways-suspension tests (default height `2.5`) |
| `teleport X Z [YAW]` | Place the vehicle on the terrain at `[X, Z]`, facing `YAW` radians (default `0`) |
| `screenshot [path]` | Capture the current render target asynchronously |
| `status` | Return speed, position, gear, screen, vehicle, and track, plus suspension lengths/contact flags, loads, wheel spin, wheel transforms, and chassis rotation for physics regression tests |
| `quit` | Exit the game |
| `key NAME down|up|tap` | Send a raw supported gameplay key (`w`, `a`, `s`, `d`, `c`, `r`, `space`, `f2`, `f12`, arrows, `escape`) |

Continuous axes remain active until changed. Use `throttle 0` and `steer 0` to
release them. Keyboard and scripted input are merged inside the game, so a
scripted release does not cancel a physical key held by the player. Menu requests
use the same selection state as pointer input; they do not require window focus.

## Screenshots without window capture

The in-game **F2** or **F12** key saves a numbered PNG in `screenshots/`.
The same GPU readback path is available without any input:

```sh
# Capture the main menu after the initial frames settle and exit.
cargo run -- --screenshot-path /tmp/racetral-menu.png

# Capture a chase view after bypassing the menu.
cargo run -- --skip-menu --chase --screenshot-delay 600 \
  --screenshot-path /tmp/racetral.png
```

`--screenshot-delay` is measured in rendered frames and defaults to 120.
Screenshots are written asynchronously; wait for the `Screenshot saved` log
message before reading the file. The socket `screenshot` command uses the same
path and does not require focus either. Add `--headless` to either CLI form (or
to the socket-enabled launch) when the test must not open a window.
