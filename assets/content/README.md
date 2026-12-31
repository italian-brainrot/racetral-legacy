# Content mods

The base game content is loaded from ordinary JSON files at startup.
`manifest.json` lists every vehicle and map available in the Free roam menu:

```json
{
  "vehicles": ["vehicles/dune_rattler.json"],
  "maps": ["maps/red_dunes.json", "maps/grid_map.json"]
}
```

Add another JSON file to the appropriate array to make it selectable in the
menu's vehicle or map preview grid. Edit the JSON files in `vehicles/` and
`maps/` and restart the game to try changes without touching Rust. The older
single `vehicle`/`map` manifest fields are still accepted for existing mods.

## Vehicles

`vehicles/dune_rattler.json` describes the chassis physics, suspension, tires,
engine, colours, spawn offset, and visual assets. Dimensions are metres and
forces are SI units.

- `engine_torque` is the torque sent to each driven wheel before the speed-based
  torque curve. Increase it to improve launch and pulling power.
- `rolling_resistance` is a dimensionless, load-based tire resistance coefficient.
  It opposes forward and reverse motion without growing with speed.
- `aerodynamic_drag` is the quadratic air-drag coefficient in kg/m. It limits
  high-speed running while leaving low-speed acceleration responsive; `0.0`
  disables air drag. Older vehicle files default to no air drag and a rolling
  resistance of `0.012`.

- `model` is the Blender-exported body GLB.
- `preview` is an optional PNG thumbnail relative to `assets/`, for example
  `previews/vehicles/dune_rattler.png`. If it is omitted, the menu draws a
  colour-matched fallback so older mods remain usable.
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
- `suspension_type` is `independent_double_wishbone` for the current four-
  corner independent solver. `wheel_mass` is the mass of one unsprung wheel;
  `mass` remains the chassis mass.
- `suspension_rest_length` and `suspension_travel` define the actual joint
  limits. Travel must be smaller than rest length so compressed length stays
  positive. `spring_rate` and `damper` feed the implicit suspension motor.
- `wheel_mounts` optionally supplies exactly four chassis-space mount positions
  in front-left, front-right, rear-left, rear-right order. Legacy files derive
  the layout from `track_width`, `wheelbase`, and mount height `-0.12`.
- `suspension_assets` optionally overrides the shared `hub`, `link`,
  `coilover`, and rear `axle` GLBs. If omitted, the shared independent
  double-wishbone assets are used. See `../../docs/VEHICLES.md` for the complete
  authoring and physics requirements.

Model and fixture paths are relative to `assets/`, not to the JSON file. The
editable Blender sources and the complete authoring/export workflow are
documented in `../blender/README.md`, including the `racetral_collision` and
`racetral_soft_body` object extras used to generate physics from the model.

## Maps

`maps/red_dunes.json` describes the periodic terrain, spawn, lighting, ramps,
and static rocks. The terrain wraps at `size`; all dune waves use integer
frequencies so opposite edges match. The runtime draws and collides a canonical
tile plus its eight immediate neighbours, including copies of every rock, so
there is no visible or physical cliff at an edge. Ramps are evaluated in the
same periodic images, including ramps crossing a seam. For small maps, fog is
shortened enough to keep the finite 3×3 render set covering the visible range.
The vehicle spawn offset is added to the map spawn when placing the first car.
The selected vehicle and map are applied when **Start free roam** is pressed on
the review screen; browsing the menu does not alter gameplay.

### Map surfaces

Every map has an optional `surface` block. Existing maps default to dirt with
the original desert texture and a grip multiplier of `1.0`. A surface can select
its physics and rendering preset independently:

```json
"surface": {
  "kind": "asphalt",
  "grip_multiplier": 1.35,
  "texture": "asphalt_grid",
  "texture_tile_size": 5.0
}
```

- `kind` is `dirt` or `asphalt`. It controls the HUD surface label and the
  default texture preset.
- `grip_multiplier` multiplies the selected vehicle's `tire_friction` for
  longitudinal force, lateral force, and the friction circle. `1.0` is the
  vehicle's baseline grip; `0.0` is allowed for a low-grip mod surface.
- `texture` is `desert` or `asphalt_grid`. If omitted, `kind` chooses the
  corresponding preset.
- `texture_tile_size` is the desired world-space size of one repeating texture
  tile in metres. If omitted, legacy behavior uses 64 repeats across the map.
  Explicit values are rounded to a whole number of repeats so periodic map
  edges retain the same texture phase.

`maps/grid_map.json` is a completely flat, seamless 320 m grid map with no
ramps or rocks. Its asphalt uses a 5 m grid texture and 1.35 grip multiplier.
The terrain height and collision mesh remain at the authored `base_height`.

A map can optionally set `preview` to a PNG relative to `assets/`. If omitted,
the menu generates a shaded-relief thumbnail from `height_at`, including the
map's ramps, rocks, and spawn marker, so new maps get a preview automatically.

Each rock is a Blender-exported GLB instance rather than a procedural mesh:

```json
{
  "position": [-24.0, -18.0],
  "model": "models/shared/rocks/rock_a.glb",
  "rotation": [0.0, 0.35, 0.0],
  "scale": [1.0, 1.0, 1.0]
}
```

`position` is `[x, z]` in metres and is placed on the analytic terrain height.
Positions are wrapped into the canonical tile, and each rock is instanced in
all periodic tiles with matching triangle-mesh collision. `model` is relative
to `assets/`; `rotation` is XYZ Euler radians in game
coordinates, and `scale` defaults to `[1, 1, 1]`. Author static models with
their base at Blender Z=0. The runtime generates exact triangle-mesh collision
from the imported GLB primitives, including concavities and instance transforms;
there is no separate radius/height cylinder.

The JSON schemas and content IDs are the stable modding boundary. Blender is
the authoring tool for vehicle and static prop meshes; glTF is the runtime
interchange format. See `../blender/README.md` for the editable `.blend`
libraries and export commands.
