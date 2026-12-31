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
