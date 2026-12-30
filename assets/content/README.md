# Content mods

The first playable content is data-driven. Edit `manifest.json` to select a
vehicle and map, then edit the JSON files in `vehicles/` and `maps/` and restart
the game to try changes without touching Rust.

- `vehicles/dune_rattler.json` describes the chassis, suspension, tires, engine,
  colors, and spawn offset. Dimensions are metres and forces are SI units.
- `maps/red_dunes.json` describes the periodic terrain, spawn, lighting, ramps,
  and static rocks. The terrain wraps at `size`; all dune waves use integer
  frequencies so opposite edges match. The vehicle spawn offset is added to the
  map spawn when placing the first car.

The procedural builders are the initial mesh format. Vehicle parts and map
features will gain external mesh loaders as the content pipeline grows; the
JSON schemas and content IDs are the stable modding boundary for this stage.
