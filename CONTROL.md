# Programmatic control and screenshots

Racetral can be driven entirely from a local script. It does **not** need a
focused window, synthetic key events, xdotool, or a window-manager capture API.

## Start the local control channel

```sh
cargo run -- --control-socket /tmp/racetral.sock
```

The socket is a Unix-domain socket bound to an explicit local path. It is not a
network listener. The game prints the path when the channel is ready.

Send one newline-terminated command per connection, or reuse a connection for
multiple commands. `tools/control.py` is a small standard-library client:

```sh
python3 tools/control.py /tmp/racetral.sock status
python3 tools/control.py /tmp/racetral.sock throttle 1
sleep 2
python3 tools/control.py /tmp/racetral.sock steer -0.5
python3 tools/control.py /tmp/racetral.sock throttle 0
python3 tools/control.py /tmp/racetral.sock steer 0
python3 tools/control.py /tmp/racetral.sock camera chase
python3 tools/control.py /tmp/racetral.sock screenshot /tmp/racetral.png
python3 tools/control.py /tmp/racetral.sock quit
```

A status response includes speed and world position, for example:

```text
ok speed=6.51 x=2.42 y=1.08 z=-16.10 gear=D
```

## Commands

| Command | Effect |
| --- | --- |
| `throttle -1..1` | Continuous forward/reverse throttle axis |
| `steer -1..1` | Continuous steering axis; positive is left |
| `brake 0..1` | Continuous brake axis without engaging reverse |
| `handbrake 0|1` | Set the handbrake |
| `camera first|chase|toggle` | Set or toggle the camera |
| `recover` | Flip the vehicle upright at its current position |
| `screenshot [path]` | Capture the current render target asynchronously |
| `status` | Return speed, position, and gear |
| `quit` | Exit the game |
| `key NAME down|up|tap` | Send a raw supported key (`w`, `a`, `s`, `d`, `c`, `r`, `space`, `f2`, `f12`, arrows, `escape`) |

Continuous axes remain active until changed. Use `throttle 0` and `steer 0` to
release them. Keyboard and scripted input are merged inside the game, so a
scripted release does not cancel a physical key held by the player.

## Screenshots without window capture

The in-game **F2** or **F12** key saves a numbered PNG in `screenshots/`.
The same GPU readback path is available without any input:

```sh
# Capture after the initial frames settle and exit.
cargo run -- --screenshot-path /tmp/racetral.png

# Capture a chase view after a longer driving/test sequence.
cargo run -- --chase --screenshot-delay 600 --screenshot-path /tmp/racetral.png
```

`--screenshot-delay` is measured in rendered frames and defaults to 120.
Screenshots are written asynchronously; wait for the `Screenshot saved` log
message before reading the file. The socket `screenshot` command uses the same
path and does not require focus either.
