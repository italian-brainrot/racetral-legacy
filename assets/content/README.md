# Content mods

The base game content is loaded from ordinary JSON files at startup. Edit
`manifest.json` to select a vehicle and map, then edit the JSON files in
`vehicles/` and `maps/` and restart the game to try changes without touching
Rust.

## Vehicles

`vehicles/dune_rattler.json` describes the chassis physics, suspension, tires,
engine, colours, spawn offset, and visual assets. Dimensions are metres and
forces are SI units.

- `model` is the Blender-exported body GLB.
- `wheel_model` is a reusable wheel GLB. The supplied wheel is a unit wheel;
  `wheel_model_radius` and `wheel_model_width` describe its source dimensions.
- `fixtures` instances reusable GLB scenes such as the roll cage, seats, and
  light bar. The spare uses `wheel_model` as well, with a fixture transform.
  Each entry accepts `asset`, `position`, `rotation`, and `scale`.
- `collider_size` is `[width, height, length]` in game coordinates. It is only
  a temporary loading fallback; solid body and fixture collision is generated
  from the imported GLB meshes after they load. It can be omitted for a new
  vehicle, but an approximate fallback is useful while its assets load.
- `body_color` and `accent_color` override Blender materials named
  `Paint_Body` and `Paint_Accent`.

Model and fixture paths are relative to `assets/`, not to the JSON file. The
editable Blender sources and the complete authoring/export workflow are
documented in `../blender/README.md`, including the `racetral_collision` and
`racetral_soft_body` object extras used to generate physics from the model.

## Maps

`maps/red_dunes.json` describes the periodic terrain, spawn, lighting, ramps,
and static rocks. The terrain wraps at `size`; all dune waves use integer
frequencies so opposite edges match. The vehicle spawn offset is added to the
map spawn when placing the first car.

The JSON schemas and content IDs are the stable modding boundary. Blender is
the authoring tool for vehicle meshes; glTF is the runtime interchange format.
