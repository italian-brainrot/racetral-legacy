# Racetral working memory

## Milestone 1

- Bevy 0.20 + Avian 0.8, custom 120 Hz raycast vehicle physics.
- One JSON-driven pickup (`dune_rattler`) and periodic desert map (`red_dunes`).
- Free roam only; no AI or race modes yet.
- First-person is the default camera; chase view is available with C or `--chase`.
- Procedural low-poly art, suspension/tire forces, visual spring-damper deformation.
- Content selection is in `assets/content/manifest.json`.

## Tools

- `cargo run -- --screenshot-path /tmp/view.png` captures through Bevy's GPU
  readback and exits; `--chase` and `--screenshot-delay N` are also supported.
- F2/F12 saves interactive screenshots.
- `cargo run -- --control-socket /tmp/racetral.sock` enables local programmatic
  control. See `CONTROL.md` and `tools/control.py`; no window focus is needed.

## Validation

- `cargo test` (9 tests)
- `cargo clippy --all-targets -- -D warnings`
- Live socket test verified acceleration, steering, braking, status, screenshot,
  camera/recovery commands, and clean quit without synthetic window input.

## Next physics/graphics work

- Tune suspension/tire feel over jumps and rough terrain.
- Improve cockpit framing, terrain detail, and impact response.
- Add general triangle-map features (overhangs/caves), AI, and game modes in
  later milestones. Wheels should only detach after genuinely extreme impacts.
