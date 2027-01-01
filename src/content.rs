use std::{
    fs,
    path::{Path, PathBuf},
};

use bevy::prelude::*;
use serde::Deserialize;

/// The currently selected vehicle and map used by the gameplay systems.
/// Base content is loaded from ordinary JSON files at startup, keeping vehicles
/// and maps editable without a Rust rebuild.
/// The menu changes this resource only when free roam is started, so browsing
/// content never mutates a running vehicle or terrain.
#[derive(Resource, Clone, Debug)]
pub struct Content {
    pub vehicle: VehicleDefinition,
    pub map: MapDefinition,
}

/// All content available in the free-roam menu. Keeping the catalog separate
/// from the active selection lets the same JSON files drive both the menu and
/// gameplay without reloading or rebuilding content while browsing.
#[derive(Resource, Clone, Debug)]
pub struct ContentCatalog {
    pub vehicles: Vec<VehicleDefinition>,
    pub maps: Vec<MapDefinition>,
}

impl ContentCatalog {
    pub fn load() -> Result<Self, String> {
        let relative = PathBuf::from("assets/content");
        let root = if relative.is_dir() {
            relative
        } else {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/content")
        };
        Self::load_from(&root)
    }

    pub fn load_from(root: &Path) -> Result<Self, String> {
        let manifest: ContentManifest = read_json(&root.join("manifest.json"))?;
        let vehicle_paths = manifest.vehicle_paths()?;
        let map_paths = manifest.map_paths()?;
        if vehicle_paths.is_empty() {
            return Err("content manifest must list at least one vehicle".into());
        }
        if map_paths.is_empty() {
            return Err("content manifest must list at least one map".into());
        }

        let mut vehicles = Vec::with_capacity(vehicle_paths.len());
        for path in vehicle_paths {
            let vehicle: VehicleDefinition = read_json(&root.join(path))?;
            vehicle.validate()?;
            validate_vehicle_assets(root, &vehicle)?;
            if vehicles
                .iter()
                .any(|existing: &VehicleDefinition| existing.id == vehicle.id)
            {
                return Err(format!("duplicate vehicle id: {}", vehicle.id));
            }
            vehicles.push(vehicle);
        }

        let mut maps = Vec::with_capacity(map_paths.len());
        for path in map_paths {
            let map: MapDefinition = read_json(&root.join(path))?;
            map.validate()?;
            validate_map_assets(root, &map)?;
            if maps
                .iter()
                .any(|existing: &MapDefinition| existing.id == map.id)
            {
                return Err(format!("duplicate map id: {}", map.id));
            }
            maps.push(map);
        }

        Ok(Self { vehicles, maps })
    }

    pub fn default_content(&self) -> Content {
        Content {
            vehicle: self
                .vehicles
                .first()
                .expect("validated catalogs always contain a vehicle")
                .clone(),
            map: self
                .maps
                .first()
                .expect("validated catalogs always contain a map")
                .clone(),
        }
    }

    pub fn content(&self, vehicle_id: &str, map_id: &str) -> Result<Content, String> {
        let vehicle = self
            .vehicles
            .iter()
            .find(|vehicle| vehicle.id == vehicle_id)
            .ok_or_else(|| format!("unknown vehicle: {vehicle_id}"))?
            .clone();
        let map = self
            .maps
            .iter()
            .find(|map| map.id == map_id)
            .ok_or_else(|| format!("unknown map: {map_id}"))?
            .clone();
        Ok(Content { vehicle, map })
    }

    pub fn vehicle(&self, id: &str) -> Option<&VehicleDefinition> {
        self.vehicles.iter().find(|vehicle| vehicle.id == id)
    }

    pub fn map(&self, id: &str) -> Option<&MapDefinition> {
        self.maps.iter().find(|map| map.id == id)
    }
}

fn validate_asset(assets_root: &Path, kind: &str, path: &Path) -> Result<(), String> {
    if path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(format!(
            "{kind} asset must be a relative path inside assets/"
        ));
    }
    let full_path = assets_root.join(path);
    if !full_path.is_file() {
        return Err(format!(
            "{kind} asset does not exist: {}",
            full_path.display()
        ));
    }
    Ok(())
}

fn validate_vehicle_assets(root: &Path, vehicle: &VehicleDefinition) -> Result<(), String> {
    let assets_root = root.parent().unwrap_or(root);
    let mut paths = vec![
        ("vehicle body", &vehicle.model),
        ("wheel", &vehicle.wheel_model),
    ];
    paths.extend(vehicle.preview.iter().map(|path| ("vehicle preview", path)));
    paths.extend(
        vehicle
            .fixtures
            .iter()
            .map(|fixture| ("fixture", &fixture.asset)),
    );
    if let Some(suspension) = &vehicle.suspension_assets {
        paths.push(("suspension hub", &suspension.hub));
        paths.push(("suspension link", &suspension.link));
        paths.push(("suspension coilover", &suspension.coilover));
        if let Some(axle) = &suspension.axle {
            paths.push(("suspension axle", axle));
        }
    }
    if let Some(corners) = &vehicle.wheel_corners {
        for corner in corners {
            if let Some(model) = &corner.model {
                paths.push(("wheel corner", model));
            }
        }
    }
    for (kind, path) in paths {
        validate_asset(assets_root, kind, path)?;
    }
    Ok(())
}

fn validate_map_assets(root: &Path, map: &MapDefinition) -> Result<(), String> {
    let assets_root = root.parent().unwrap_or(root);
    if let Some(preview) = &map.preview {
        validate_asset(assets_root, "map preview", preview)?;
    }
    for rock in &map.rocks {
        validate_asset(assets_root, "rock", &rock.model)?;
    }
    Ok(())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, String> {
    let bytes = fs::read(path)
        .map_err(|error| format!("could not read content {}: {error}", path.display()))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| format!("could not parse content {}: {error}", path.display()))
}

#[derive(Deserialize)]
struct ContentManifest {
    /// Legacy single-content manifest fields remain accepted so existing mods
    /// do not need to be migrated when the menu is added.
    vehicle: Option<PathBuf>,
    map: Option<PathBuf>,
    #[serde(default)]
    vehicles: Option<Vec<PathBuf>>,
    #[serde(default)]
    maps: Option<Vec<PathBuf>>,
}

impl ContentManifest {
    fn vehicle_paths(&self) -> Result<Vec<PathBuf>, String> {
        Self::paths(&self.vehicles, &self.vehicle, "vehicle")
    }

    fn map_paths(&self) -> Result<Vec<PathBuf>, String> {
        Self::paths(&self.maps, &self.map, "map")
    }

    fn paths(
        multiple: &Option<Vec<PathBuf>>,
        single: &Option<PathBuf>,
        kind: &str,
    ) -> Result<Vec<PathBuf>, String> {
        match (multiple, single) {
            (Some(_), Some(_)) => Err(format!(
                "content manifest cannot combine {kind}s and {kind} fields"
            )),
            (Some(paths), None) => Ok(paths.clone()),
            (None, Some(path)) => Ok(vec![path.clone()]),
            (None, None) => Err(format!(
                "content manifest is missing the {kind} or {kind}s field"
            )),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct VehicleDefinition {
    pub id: String,
    pub name: String,
    pub description: String,
    pub mass: f32,
    pub engine_torque: f32,
    /// Unpowered wheel-spin damping per second. Zero gives a free-rolling
    /// drivetrain; the legacy gameplay default remains 1.8.
    #[serde(default = "default_wheel_spin_damping")]
    pub wheel_spin_damping: f32,
    /// Load-based rolling resistance coefficient (dimensionless).
    #[serde(default = "default_rolling_resistance")]
    pub rolling_resistance: f32,
    /// Quadratic air-drag coefficient in kg/m. Zero disables air drag.
    #[serde(default)]
    pub aerodynamic_drag: f32,
    pub wheel_radius: f32,
    pub wheel_width: f32,
    pub wheelbase: f32,
    pub track_width: f32,
    /// Optional explicit chassis-space wheel mounts, ordered front-left,
    /// front-right, rear-left, rear-right. Legacy files derive these from
    /// track_width, wheelbase, and the standard mount height.
    #[serde(default, rename = "wheel_mounts")]
    pub wheel_mount_positions: Option<Vec<[f32; 3]>>,
    pub suspension_rest_length: f32,
    pub suspension_travel: f32,
    /// The suspension architecture used by the four wheel corners. The
    /// current solver implements independent double wishbones; keeping this
    /// in content prevents a dependent-axle model from being silently treated
    /// as four unrelated raycast wheels.
    #[serde(default)]
    pub suspension_type: SuspensionType,
    /// Mass of one unsprung wheel/tire assembly. The chassis `mass` remains
    /// the authored chassis mass; wheel bodies have their own mass.
    #[serde(default = "default_wheel_mass")]
    pub wheel_mass: f32,
    pub spring_rate: f32,
    pub damper: f32,
    pub tire_friction: f32,
    pub steering_angle: f32,
    pub body_color: String,
    pub accent_color: String,
    pub spawn: [f32; 2],
    /// glTF scene paths are relative to `assets/`, not to this JSON file.
    pub model: PathBuf,
    /// Optional menu thumbnail, also relative to `assets/`. Without one the
    /// menu draws a colour-matched placeholder instead of failing to load.
    #[serde(default)]
    pub preview: Option<PathBuf>,
    pub wheel_model: PathBuf,
    /// Optional per-corner overrides for vehicles with different front/rear
    /// wheels or a non-standard drivetrain. The array order remains front-left,
    /// front-right, rear-left, rear-right. Ordinary vehicles can omit it.
    #[serde(default)]
    pub wheel_corners: Option<Vec<WheelCornerDefinition>>,
    /// Dimensions of the source wheel in its own coordinate system.  Shared
    /// wheels use a unit radius and width, so these default to 1.0.
    #[serde(default = "default_wheel_model_radius")]
    pub wheel_model_radius: f32,
    #[serde(default = "default_wheel_model_width")]
    pub wheel_model_width: f32,
    /// Temporary loading fallback; model-derived compound collision replaces
    /// this box after the asynchronous glTF scenes are initialized.
    #[serde(default = "default_collider_size")]
    pub collider_size: [f32; 3],
    #[serde(default)]
    pub fixtures: Vec<FixtureDefinition>,
    /// Animated independent-suspension parts. Older vehicle files omit this
    /// block and use Racetral's shared double-wishbone assets.
    #[serde(default)]
    pub suspension_assets: Option<SuspensionAssets>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct WheelCornerDefinition {
    #[serde(default)]
    pub id: Option<String>,
    pub mount: [f32; 3],
    pub radius: f32,
    pub width: f32,
    #[serde(default)]
    pub model: Option<PathBuf>,
    #[serde(default)]
    pub source_radius: Option<f32>,
    #[serde(default)]
    pub source_width: Option<f32>,
    #[serde(default)]
    pub mass: Option<f32>,
    /// `None` retains the legacy rear-wheel-drive/front-steering convention.
    #[serde(default)]
    pub driven: Option<bool>,
    #[serde(default)]
    pub steering: Option<bool>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct SuspensionAssets {
    pub hub: PathBuf,
    pub link: PathBuf,
    pub coilover: PathBuf,
    /// Rear independent suspensions use half-shafts; front-wheel-drive and
    /// front-engine layouts can omit this asset.
    #[serde(default)]
    pub axle: Option<PathBuf>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct FixtureDefinition {
    pub asset: PathBuf,
    #[serde(default)]
    pub position: [f32; 3],
    /// XYZ Euler angles in radians, in the vehicle's Bevy coordinate system.
    #[serde(default)]
    pub rotation: [f32; 3],
    #[serde(default = "default_unit_scale")]
    pub scale: [f32; 3],
}

fn default_wheel_spin_damping() -> f32 {
    1.8
}

fn default_rolling_resistance() -> f32 {
    0.012
}

fn default_wheel_mass() -> f32 {
    35.0
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SuspensionType {
    /// Each corner has its own upper and lower wishbone and a coilover.
    /// The wheel body translates on a chassis-local prismatic joint.
    #[default]
    IndependentDoubleWishbone,
}

fn default_wheel_model_radius() -> f32 {
    1.0
}

fn default_wheel_model_width() -> f32 {
    1.0
}

fn default_collider_size() -> [f32; 3] {
    [1.62, 0.54, 3.28]
}

fn default_unit_scale() -> [f32; 3] {
    [1.0; 3]
}

impl VehicleDefinition {
    pub fn validate(&self) -> Result<(), String> {
        let positive = [
            ("mass", self.mass),
            ("wheel radius", self.wheel_radius),
            ("wheel width", self.wheel_width),
            ("wheelbase", self.wheelbase),
            ("track width", self.track_width),
            ("suspension rest length", self.suspension_rest_length),
            ("wheel mass", self.wheel_mass),
            ("spring rate", self.spring_rate),
            ("damper", self.damper),
            ("tire friction", self.tire_friction),
        ];
        for (name, value) in positive {
            if !value.is_finite() || value <= 0.0 {
                return Err(format!("vehicle {name} must be finite and positive"));
            }
        }
        if self.suspension_travel < 0.0 || !self.suspension_travel.is_finite() {
            return Err("vehicle suspension travel must be finite and non-negative".into());
        }
        if self.suspension_travel >= self.suspension_rest_length {
            return Err(
                "vehicle suspension travel must be smaller than its rest length so the compressed length stays positive"
                    .into(),
            );
        }
        for (name, value) in [
            ("engine torque", self.engine_torque),
            ("wheel_spin_damping", self.wheel_spin_damping),
            ("rolling resistance", self.rolling_resistance),
            ("aerodynamic drag", self.aerodynamic_drag),
        ] {
            if !value.is_finite() || value < 0.0 {
                return Err(format!("vehicle {name} must be finite and non-negative"));
            }
        }
        if self.spawn.iter().any(|v| !v.is_finite()) {
            return Err("vehicle spawn must be finite".into());
        }
        if let Some(mounts) = &self.wheel_mount_positions {
            if mounts.len() != 4 {
                return Err("vehicle wheel_mounts must contain exactly four positions".into());
            }
            if mounts.iter().flatten().any(|value| !value.is_finite()) {
                return Err("vehicle wheel mounts must be finite".into());
            }
        }
        if self.wheel_mount_positions.is_some() && self.wheel_corners.is_some() {
            return Err("use either wheel_mounts or wheel_corners, not both".into());
        }
        if let Some(corners) = &self.wheel_corners {
            if corners.len() != 4 {
                return Err("vehicle wheel_corners must contain exactly four entries".into());
            }
            for (index, corner) in corners.iter().enumerate() {
                if corner.mount.iter().any(|value| !value.is_finite())
                    || !corner.radius.is_finite()
                    || !corner.width.is_finite()
                    || corner.radius <= 0.0
                    || corner.width <= 0.0
                    || corner
                        .mass
                        .is_some_and(|mass| !mass.is_finite() || mass <= 0.0)
                    || corner
                        .source_radius
                        .is_some_and(|value| !value.is_finite() || value <= 0.0)
                    || corner
                        .source_width
                        .is_some_and(|value| !value.is_finite() || value <= 0.0)
                {
                    return Err(format!("vehicle wheel corner {index} is invalid"));
                }
            }
        }
        for (name, value) in [
            ("wheel model radius", self.wheel_model_radius),
            ("wheel model width", self.wheel_model_width),
        ] {
            if !value.is_finite() || value <= 0.0 {
                return Err(format!("vehicle {name} must be finite and positive"));
            }
        }
        if self
            .collider_size
            .iter()
            .any(|value| !value.is_finite() || *value <= 0.0)
        {
            return Err("vehicle collider size must be finite and positive".into());
        }
        for fixture in &self.fixtures {
            if fixture
                .position
                .iter()
                .chain(&fixture.rotation)
                .any(|value| !value.is_finite())
                || fixture
                    .scale
                    .iter()
                    .any(|value| !value.is_finite() || *value <= 0.0)
            {
                return Err(format!(
                    "vehicle fixture {} is invalid",
                    fixture.asset.display()
                ));
            }
        }
        Ok(())
    }

    pub fn wheel_mounts(&self) -> [Vec3; 4] {
        if let Some(corners) = &self.wheel_corners {
            let mut mounts = [Vec3::ZERO; 4];
            for (mount, corner) in mounts.iter_mut().zip(corners) {
                *mount = Vec3::from_array(corner.mount);
            }
            return mounts;
        }
        if let Some(positions) = &self.wheel_mount_positions {
            let mut mounts = [Vec3::ZERO; 4];
            for (mount, position) in mounts.iter_mut().zip(positions) {
                *mount = Vec3::from_array(*position);
            }
            return mounts;
        }
        let half_track = self.track_width * 0.5;
        let half_wheelbase = self.wheelbase * 0.5;
        // Local forward is -Z. Rear wheels are driven in this first vehicle.
        [
            Vec3::new(-half_track, -0.12, -half_wheelbase),
            Vec3::new(half_track, -0.12, -half_wheelbase),
            Vec3::new(-half_track, -0.12, half_wheelbase),
            Vec3::new(half_track, -0.12, half_wheelbase),
        ]
    }

    pub fn wheel_radius(&self, index: usize) -> f32 {
        self.wheel_corners
            .as_ref()
            .and_then(|corners| corners.get(index))
            .map_or(self.wheel_radius, |corner| corner.radius)
    }

    pub fn wheel_width(&self, index: usize) -> f32 {
        self.wheel_corners
            .as_ref()
            .and_then(|corners| corners.get(index))
            .map_or(self.wheel_width, |corner| corner.width)
    }

    pub fn wheel_model(&self, index: usize) -> &Path {
        self.wheel_corners
            .as_ref()
            .and_then(|corners| corners.get(index))
            .and_then(|corner| corner.model.as_deref())
            .unwrap_or(&self.wheel_model)
    }

    pub fn wheel_source_radius(&self, index: usize) -> f32 {
        self.wheel_corners
            .as_ref()
            .and_then(|corners| corners.get(index))
            .and_then(|corner| corner.source_radius)
            .unwrap_or(self.wheel_model_radius)
    }

    pub fn wheel_source_width(&self, index: usize) -> f32 {
        self.wheel_corners
            .as_ref()
            .and_then(|corners| corners.get(index))
            .and_then(|corner| corner.source_width)
            .unwrap_or(self.wheel_model_width)
    }

    pub fn wheel_id(&self, index: usize) -> Option<&str> {
        self.wheel_corners
            .as_ref()
            .and_then(|corners| corners.get(index))
            .and_then(|corner| corner.id.as_deref())
    }

    pub fn wheel_mass(&self, index: usize) -> f32 {
        self.wheel_corners
            .as_ref()
            .and_then(|corners| corners.get(index))
            .and_then(|corner| corner.mass)
            .unwrap_or(self.wheel_mass)
    }

    pub fn wheel_driven(&self, index: usize) -> bool {
        self.wheel_corners
            .as_ref()
            .and_then(|corners| corners.get(index))
            .and_then(|corner| corner.driven)
            .unwrap_or(index >= 2)
    }

    pub fn wheel_steering(&self, index: usize) -> bool {
        self.wheel_corners
            .as_ref()
            .and_then(|corners| corners.get(index))
            .and_then(|corner| corner.steering)
            .unwrap_or(index < 2)
    }

    /// Wheel-center position at a given suspension length in chassis space.
    /// Positive length extends the wheel down along the chassis' local -Y.
    pub fn wheel_center(&self, index: usize, length: f32) -> Vec3 {
        self.wheel_mounts()[index] - Vec3::Y * length
    }

    pub fn minimum_suspension_length(&self) -> f32 {
        self.suspension_rest_length - self.suspension_travel
    }

    pub fn maximum_suspension_length(&self) -> f32 {
        self.suspension_rest_length + self.suspension_travel
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct MapDefinition {
    pub id: String,
    pub name: String,
    pub size: f32,
    pub grid_resolution: u32,
    pub seed: u32,
    pub spawn: [f32; 2],
    /// Optional menu thumbnail. If omitted, a shaded relief preview is
    /// generated from the map's terrain and landmarks.
    #[serde(default)]
    pub preview: Option<PathBuf>,
    pub sky_color: String,
    pub fog_color: String,
    pub sun_color: String,
    pub terrain: TerrainDefinition,
    /// Surface physics and rendering are map data, so mods can add asphalt
    /// without changing the vehicle or the terrain builder.
    #[serde(default)]
    pub surface: SurfaceDefinition,
    #[serde(default)]
    pub ramps: Vec<RampDefinition>,
    #[serde(default)]
    pub rocks: Vec<RockDefinition>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceType {
    #[default]
    Dirt,
    Asphalt,
}

impl SurfaceType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dirt => "DIRT",
            Self::Asphalt => "ASPHALT",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TerrainTexture {
    #[default]
    Desert,
    AsphaltGrid,
}

#[derive(Clone, Debug, Deserialize)]
pub struct SurfaceDefinition {
    #[serde(default)]
    pub kind: SurfaceType,
    /// Multiplier applied to the vehicle's tire friction on this surface.
    #[serde(default = "default_surface_grip_multiplier")]
    pub grip_multiplier: f32,
    /// Optional rendering preset. If omitted, the surface kind selects the
    /// appropriate preset (desert dirt or asphalt grid).
    #[serde(default)]
    pub texture: Option<TerrainTexture>,
    /// World-space metres per repeating texture tile. If omitted, legacy maps
    /// retain 64 repeats across the map. Explicit values are rounded to a
    /// whole number of repeats so the periodic texture meets at map seams.
    #[serde(default)]
    pub texture_tile_size: Option<f32>,
}

impl Default for SurfaceDefinition {
    fn default() -> Self {
        Self {
            kind: SurfaceType::Dirt,
            grip_multiplier: default_surface_grip_multiplier(),
            texture: None,
            texture_tile_size: None,
        }
    }
}

impl SurfaceDefinition {
    pub fn texture(&self) -> TerrainTexture {
        self.texture.unwrap_or(match self.kind {
            SurfaceType::Dirt => TerrainTexture::Desert,
            SurfaceType::Asphalt => TerrainTexture::AsphaltGrid,
        })
    }

    pub fn texture_repeats(&self, map_size: f32) -> f32 {
        self.texture_tile_size
            .map_or(64.0, |tile_size| (map_size / tile_size).round().max(1.0))
    }
}

fn default_surface_grip_multiplier() -> f32 {
    1.0
}

#[derive(Clone, Debug, Deserialize)]
pub struct TerrainDefinition {
    pub base_height: f32,
    pub dune_height: f32,
    pub roughness: f32,
    pub flat_spawn_radius: f32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RampDefinition {
    pub position: [f32; 2],
    pub size: [f32; 2],
    pub height: f32,
    pub rotation: f32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RockDefinition {
    pub position: [f32; 2],
    /// Blender-exported GLB scene, relative to `assets/`.
    pub model: PathBuf,
    /// XYZ Euler angles in radians, in the game's coordinate system.
    #[serde(default)]
    pub rotation: [f32; 3],
    #[serde(default = "default_unit_scale")]
    pub scale: [f32; 3],
}

impl MapDefinition {
    fn validate(&self) -> Result<(), String> {
        if !self.size.is_finite() || self.size < 32.0 {
            return Err("map size must be finite and at least 32 metres".into());
        }
        if self.grid_resolution < 16 || self.grid_resolution > 512 {
            return Err("map grid resolution must be between 16 and 512".into());
        }
        if self.terrain.flat_spawn_radius < 0.0
            || self.terrain.flat_spawn_radius >= self.size * 0.45
        {
            return Err("map flat spawn radius is outside the usable range".into());
        }
        if !self.surface.grip_multiplier.is_finite() || self.surface.grip_multiplier < 0.0 {
            return Err("map surface grip multiplier must be finite and non-negative".into());
        }
        if let Some(tile_size) = self.surface.texture_tile_size {
            if !tile_size.is_finite() || tile_size <= 0.0 {
                return Err("map surface texture tile size must be finite and positive".into());
            }
            let repeats = self.size / tile_size;
            if !repeats.is_finite() || repeats > 4096.0 {
                return Err("map surface texture repeats are outside the usable range".into());
            }
        }
        for ramp in &self.ramps {
            if ramp.size[0] <= 0.0
                || ramp.size[1] <= 0.0
                || ramp.height <= 0.0
                || ramp
                    .position
                    .iter()
                    .chain(&ramp.size)
                    .any(|v| !v.is_finite())
            {
                return Err("map contains an invalid ramp".into());
            }
        }
        for rock in &self.rocks {
            if rock.position.iter().any(|v| !v.is_finite())
                || rock.rotation.iter().any(|v| !v.is_finite())
                || rock.scale.iter().any(|v| !v.is_finite() || *v <= 0.0)
            {
                return Err("map contains an invalid rock transform".into());
            }
        }
        Ok(())
    }

    pub fn wrap_x(&self, x: f32) -> f32 {
        let half = self.size * 0.5;
        (x + half).rem_euclid(self.size) - half
    }

    pub fn wrap_z(&self, z: f32) -> f32 {
        self.wrap_x(z)
    }

    pub fn wrap_position(&self, position: Vec3) -> Vec3 {
        Vec3::new(self.wrap_x(position.x), position.y, self.wrap_z(position.z))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_is_seamless() {
        let map = MapDefinition {
            id: "test".into(),
            name: "Test".into(),
            size: 100.0,
            grid_resolution: 16,
            seed: 1,
            spawn: [0.0, 0.0],
            preview: None,
            sky_color: "#fff".into(),
            fog_color: "#fff".into(),
            sun_color: "#fff".into(),
            terrain: TerrainDefinition {
                base_height: 0.0,
                dune_height: 1.0,
                roughness: 0.0,
                flat_spawn_radius: 1.0,
            },
            surface: SurfaceDefinition::default(),
            ramps: vec![],
            rocks: vec![],
        };
        assert_eq!(map.wrap_x(-50.0), -50.0);
        assert_eq!(map.wrap_x(50.0), -50.0);
        assert!((map.wrap_x(51.0) + 49.0).abs() < 0.001);
    }

    #[test]
    fn manifest_accepts_legacy_single_content_and_catalog_lists() {
        let legacy: ContentManifest =
            serde_json::from_str(r#"{"vehicle":"vehicles/old.json","map":"maps/old.json"}"#)
                .unwrap();
        assert_eq!(
            legacy.vehicle_paths().unwrap(),
            vec![PathBuf::from("vehicles/old.json")]
        );
        assert_eq!(
            legacy.map_paths().unwrap(),
            vec![PathBuf::from("maps/old.json")]
        );

        let catalog: ContentManifest = serde_json::from_str(
            r#"{"vehicles":["vehicles/a.json","vehicles/b.json"],"maps":["maps/a.json"]}"#,
        )
        .unwrap();
        assert_eq!(catalog.vehicle_paths().unwrap().len(), 2);
        assert_eq!(catalog.map_paths().unwrap().len(), 1);
    }

    #[test]
    fn surface_defaults_and_asphalt_presets_are_backward_compatible() {
        let legacy: SurfaceDefinition = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.kind, SurfaceType::Dirt);
        assert_eq!(legacy.grip_multiplier, 1.0);
        assert_eq!(legacy.texture(), TerrainTexture::Desert);
        assert_eq!(legacy.texture_repeats(320.0), 64.0);

        let asphalt: SurfaceDefinition = serde_json::from_str(
            r#"{"kind":"asphalt","grip_multiplier":1.35,"texture_tile_size":5.0}"#,
        )
        .unwrap();
        assert_eq!(asphalt.kind, SurfaceType::Asphalt);
        assert_eq!(asphalt.texture(), TerrainTexture::AsphaltGrid);
        assert_eq!(asphalt.texture_repeats(320.0), 64.0);
    }

    #[test]
    fn legacy_vehicle_defaults_include_independent_suspension() {
        let mut value: serde_json::Value =
            serde_json::from_str(include_str!("../assets/content/vehicles/dune_rattler.json"))
                .unwrap();
        let object = value.as_object_mut().unwrap();
        object.remove("suspension_type");
        object.remove("wheel_mass");
        object.remove("suspension_assets");
        let legacy: VehicleDefinition = serde_json::from_value(value).unwrap();
        assert_eq!(
            legacy.suspension_type,
            SuspensionType::IndependentDoubleWishbone
        );
        assert_eq!(legacy.wheel_mass, 35.0);
        assert_eq!(legacy.wheel_spin_damping, 1.8);
        assert!(legacy.suspension_assets.is_none());
    }

    #[test]
    fn suspension_travel_cannot_invert_the_mechanical_limits() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/content");
        let catalog = ContentCatalog::load_from(&root).unwrap();
        let mut vehicle = catalog.vehicle("dune_rattler").unwrap().clone();
        vehicle.suspension_travel = vehicle.suspension_rest_length;
        assert!(vehicle.validate().is_err());
    }

    #[test]
    fn catalog_selects_content_by_id() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/content");
        let catalog = ContentCatalog::load_from(&root).unwrap();
        let selected = catalog.content("dune_rattler", "red_dunes").unwrap();
        assert_eq!(selected.vehicle.id, "dune_rattler");
        assert_eq!(selected.map.id, "red_dunes");
        assert!(catalog.content("missing", "red_dunes").is_err());
        assert!(catalog.content("dune_rattler", "missing").is_err());
    }

    #[test]
    fn blender_vehicle_content_and_assets_are_valid() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/content");
        let content = ContentCatalog::load_from(&root)
            .expect("base content should load")
            .default_content();
        assert!(content.vehicle.model.ends_with("dune_rattler.glb"));
        assert!(content.vehicle.wheel_model.ends_with("offroad_wheel.glb"));
        assert!(
            content
                .vehicle
                .preview
                .as_ref()
                .is_some_and(|path| { root.parent().unwrap().join(path).is_file() })
        );
        assert_eq!(content.vehicle.fixtures.len(), 5);
        assert_eq!(
            content.vehicle.suspension_type,
            SuspensionType::IndependentDoubleWishbone
        );
        assert!(content.vehicle.wheel_mass > 0.0);
        let suspension = content.vehicle.suspension_assets.as_ref().unwrap();
        for path in [
            &suspension.hub,
            &suspension.link,
            &suspension.coilover,
            suspension.axle.as_ref().unwrap(),
        ] {
            assert!(root.parent().unwrap().join(path).is_file());
        }
        assert!(content.vehicle.fixtures.iter().all(|fixture| {
            let path = root.parent().unwrap().join(&fixture.asset);
            path.is_file()
        }));
        assert_eq!(content.map.rocks.len(), 4);
        assert!(content.map.rocks.iter().all(|rock| {
            let path = root.parent().unwrap().join(&rock.model);
            path.is_file() && path.extension().is_some_and(|extension| extension == "glb")
        }));
    }
}
