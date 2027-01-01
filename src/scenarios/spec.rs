//! Engine-neutral physics scenario descriptions.
//!
//! This module deliberately contains no Avian or Bevy physics types.  A scenario
//! says what bodies, models, driver inputs, events and measurements are wanted;
//! each engine adapter decides how to realize collision, tire and track models.

use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, Deserialize)]
pub struct ScenarioFile {
    pub schema_version: u32,
    pub id: String,
    pub description: String,
    pub base: CaseSpec,
    #[serde(default)]
    pub cases: Vec<CaseOverride>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CaseSpec {
    pub id: String,
    #[serde(default)]
    pub description: Option<String>,
    pub world: WorldSpec,
    pub actors: Vec<ActorSpec>,
    #[serde(default)]
    pub controls: Vec<ControlSpec>,
    #[serde(default)]
    pub captures: Vec<CaptureSpec>,
    #[serde(default = "default_telemetry_every")]
    pub telemetry_every_ticks: u64,
    pub duration_ticks: u64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CaseOverride {
    pub id: String,
    #[serde(default)]
    pub description: Option<String>,
    /// Overrides the first actor's initial position.
    #[serde(default)]
    pub position: Option<[f32; 3]>,
    /// Overrides the first actor's initial XYZ Euler rotation in radians.
    #[serde(default)]
    pub rotation: Option<[f32; 3]>,
    /// Overrides the first actor's initial linear velocity.
    #[serde(default)]
    pub velocity: Option<[f32; 3]>,
    #[serde(default)]
    pub duration_ticks: Option<u64>,
    #[serde(default)]
    pub telemetry_every_ticks: Option<u64>,
    #[serde(default)]
    pub controls: Option<Vec<ControlSpec>>,
    #[serde(default)]
    pub captures: Option<Vec<CaptureSpec>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WorldSpec {
    #[serde(default = "default_gravity")]
    pub gravity: [f32; 3],
    pub terrain: TerrainSpec,
    #[serde(default)]
    pub obstacles: Vec<ObstacleSpec>,
}

fn default_gravity() -> [f32; 3] {
    [0.0, -9.81, 0.0]
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TerrainSpec {
    pub kind: TerrainKind,
    #[serde(default = "default_terrain_size")]
    pub size: f32,
    #[serde(default = "default_terrain_resolution")]
    pub resolution: u32,
    #[serde(default)]
    pub amplitude: f32,
    #[serde(default)]
    pub frequency: f32,
    #[serde(default)]
    pub spike_height: f32,
    #[serde(default = "default_spike_spacing")]
    pub spike_spacing: f32,
    #[serde(default)]
    pub seed: u32,
}

fn default_terrain_size() -> f32 {
    160.0
}
fn default_terrain_resolution() -> u32 {
    128
}
fn default_spike_spacing() -> f32 {
    2.0
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TerrainKind {
    #[default]
    Flat,
    Bumps,
    Spikes,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ObstacleSpec {
    pub id: String,
    #[serde(default)]
    pub kind: ObstacleKind,
    pub position: [f32; 3],
    #[serde(default)]
    pub rotation: [f32; 3],
    /// Full box dimensions in game coordinates (X, Y, Z).
    #[serde(default)]
    pub size: [f32; 3],
    #[serde(default)]
    pub radius: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
    #[serde(default = "default_obstacle_friction")]
    pub friction: f32,
    #[serde(default)]
    pub restitution: f32,
}

fn default_obstacle_friction() -> f32 {
    0.8
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ObstacleKind {
    #[default]
    Box,
    Cylinder,
    Sphere,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ActorSpec {
    pub id: String,
    pub kind: ActorKind,
    #[serde(default)]
    pub model: Option<PathBuf>,
    pub position: [f32; 3],
    #[serde(default)]
    pub rotation: [f32; 3],
    #[serde(default)]
    pub velocity: [f32; 3],
    #[serde(default)]
    pub angular_velocity: [f32; 3],
    /// Visual bounds are also a temporary loading fallback for the current
    /// adapter. They are not a required collider contract for other engines.
    #[serde(default)]
    pub dimensions: Option<[f32; 3]>,
    #[serde(default)]
    pub mass: Option<f32>,
    #[serde(default)]
    pub radius: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
    #[serde(default)]
    pub size: Option<[f32; 3]>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub soft_body: bool,
    #[serde(default)]
    pub wheels: Vec<WheelSpec>,
    #[serde(default)]
    pub tracks: Vec<TrackSpec>,
    #[serde(default)]
    pub suspension: Option<SuspensionSpec>,
    #[serde(default)]
    pub tire: Option<TireSpec>,
    #[serde(default)]
    pub drivetrain: Option<DrivetrainSpec>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ActorKind {
    WheeledVehicle,
    TrackedVehicle,
    Cylinder,
    Box,
    Sphere,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WheelSpec {
    pub id: String,
    /// Chassis-local mount, in game coordinates (X, Y, Z).
    pub mount: [f32; 3],
    pub radius: f32,
    pub width: f32,
    pub model: PathBuf,
    /// Dimensions of the source GLB. These are visual scaling metadata, not a
    /// requirement that an engine use a cylinder collider.
    #[serde(default = "default_source_dimension")]
    pub source_radius: f32,
    #[serde(default = "default_source_dimension")]
    pub source_width: f32,
    pub mass: f32,
    #[serde(default)]
    pub driven: bool,
    #[serde(default)]
    pub steering: bool,
    /// Initial rolling angular speed in the scenario's wheel convention.
    #[serde(default)]
    pub initial_omega: f32,
    /// Initial suspension compression in metres. The adapter places the wheel
    /// at `rest_length - initial_compression` along the chassis suspension axis.
    #[serde(default)]
    pub initial_compression: f32,
}

fn default_source_dimension() -> f32 {
    1.0
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TrackSpec {
    pub id: String,
    pub model: PathBuf,
    pub position: [f32; 3],
    #[serde(default)]
    pub rotation: [f32; 3],
    pub length: f32,
    pub width: f32,
    pub radius: f32,
    /// Signed drive fraction for a differential drivetrain.
    #[serde(default = "default_track_drive")]
    pub drive: f32,
    /// Initial compression used by adapters that approximate a track with
    /// sprung road wheels.
    #[serde(default)]
    pub initial_compression: f32,
}

fn default_track_drive() -> f32 {
    1.0
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SuspensionSpec {
    pub rest_length: f32,
    pub travel: f32,
    pub spring_rate: f32,
    pub damper: f32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TireSpec {
    pub friction: f32,
    #[serde(default)]
    pub rolling_resistance: f32,
    #[serde(default)]
    pub aerodynamic_drag: f32,
    /// Requests a soft tire representation. The current adapter reports when
    /// it can only provide its existing rigid-wheel approximation.
    #[serde(default)]
    pub soft: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DrivetrainSpec {
    /// Torque per driven wheel, in N·m. Propulsion is always requested through
    /// wheel/track spin; this is not a chassis force.
    pub torque_per_wheel: f32,
    /// Unpowered wheel-spin damping per second. Zero is free rolling.
    #[serde(default = "default_wheel_spin_damping")]
    pub wheel_spin_damping: f32,
}

fn default_wheel_spin_damping() -> f32 {
    1.8
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ControlSpec {
    pub tick: u64,
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub throttle: f32,
    #[serde(default)]
    pub steering: f32,
    #[serde(default)]
    pub brake: f32,
    #[serde(default)]
    pub handbrake: bool,
    /// Optional differential values for tracked vehicles.
    #[serde(default)]
    pub left_throttle: Option<f32>,
    #[serde(default)]
    pub right_throttle: Option<f32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CaptureSpec {
    pub name: String,
    /// Capture at an absolute fixed tick. Exactly one of tick and
    /// impact_delay_ticks must be set.
    #[serde(default)]
    pub tick: Option<u64>,
    /// Capture this many fixed ticks after the first significant actor/obstacle
    /// impact. Zero captures the impact frame itself.
    #[serde(default)]
    pub impact_delay_ticks: Option<u64>,
    pub camera: CameraSpec,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CameraSpec {
    /// Follow this actor with a yaw-only chase camera.
    #[serde(default)]
    pub follow: Option<String>,
    /// Fixed world-space eye and target. Both are required for a fixed camera.
    #[serde(default)]
    pub position: Option<[f32; 3]>,
    #[serde(default)]
    pub target: Option<[f32; 3]>,
    #[serde(default = "default_camera_distance")]
    pub distance: f32,
    #[serde(default = "default_camera_height")]
    pub height: f32,
    #[serde(default = "default_camera_look_height")]
    pub look_height: f32,
    #[serde(default)]
    pub yaw_offset: f32,
}

fn default_camera_distance() -> f32 {
    8.0
}
fn default_camera_height() -> f32 {
    3.5
}
fn default_camera_look_height() -> f32 {
    0.8
}
fn default_telemetry_every() -> u64 {
    6
}

#[derive(Clone, Debug)]
pub struct ScenarioLibrary {
    pub scenarios: Vec<ScenarioDefinition>,
}

#[derive(Clone, Debug)]
pub struct ScenarioDefinition {
    pub id: String,
    pub description: String,
    pub cases: Vec<CaseSpec>,
}

impl ScenarioLibrary {
    pub fn load_default() -> Result<Self, String> {
        let root = PathBuf::from("scenarios");
        let root = if root.is_dir() {
            root
        } else {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scenarios")
        };
        Self::load_from(&root)
    }

    pub fn load_from(root: &Path) -> Result<Self, String> {
        let manifest_path = root.join("manifest.json");
        let manifest: ScenarioManifest = read_json(&manifest_path)?;
        if manifest.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "unsupported scenario schema version {} (expected {SCHEMA_VERSION})",
                manifest.schema_version
            ));
        }
        let mut scenarios = Vec::new();
        let mut ids = std::collections::BTreeSet::new();
        for relative in &manifest.scenarios {
            let path = root.join(relative);
            let file: ScenarioFile = read_json(&path)?;
            if file.schema_version != SCHEMA_VERSION {
                return Err(format!(
                    "{} has schema version {}, expected {SCHEMA_VERSION}",
                    path.display(),
                    file.schema_version
                ));
            }
            if file.id.is_empty() || !ids.insert(file.id.clone()) {
                return Err(format!("duplicate or empty scenario id: {}", file.id));
            }
            let cases = expand_cases(&file)?;
            if cases.is_empty() {
                return Err(format!("scenario {} has no cases", file.id));
            }
            let mut case_ids = std::collections::BTreeSet::new();
            for case in &cases {
                if !case_ids.insert(case.id.clone()) {
                    return Err(format!(
                        "duplicate case id {} in scenario {}",
                        case.id, file.id
                    ));
                }
                validate_case(case)?;
            }
            scenarios.push(ScenarioDefinition {
                id: file.id,
                description: file.description,
                cases,
            });
        }
        if scenarios.is_empty() {
            return Err("scenario manifest lists no scenarios".into());
        }
        Ok(Self { scenarios })
    }

    pub fn scenario(&self, id: &str) -> Option<&ScenarioDefinition> {
        self.scenarios.iter().find(|scenario| scenario.id == id)
    }

    pub fn case(&self, scenario: &str, case: &str) -> Result<&CaseSpec, String> {
        let definition = self
            .scenario(scenario)
            .ok_or_else(|| format!("unknown scenario: {scenario}"))?;
        definition
            .cases
            .iter()
            .find(|candidate| candidate.id == case)
            .ok_or_else(|| format!("unknown case {case} in scenario {scenario}"))
    }
}

#[derive(Deserialize)]
struct ScenarioManifest {
    schema_version: u32,
    scenarios: Vec<PathBuf>,
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, String> {
    let bytes = fs::read(path)
        .map_err(|error| format!("could not read scenario {}: {error}", path.display()))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| format!("could not parse scenario {}: {error}", path.display()))
}

fn expand_cases(file: &ScenarioFile) -> Result<Vec<CaseSpec>, String> {
    if file.cases.is_empty() {
        return Ok(vec![file.base.clone()]);
    }
    let mut result = Vec::with_capacity(file.cases.len());
    for override_case in &file.cases {
        let mut case = file.base.clone();
        case.id = override_case.id.clone();
        case.description = override_case.description.clone();
        let actor = case
            .actors
            .first_mut()
            .ok_or_else(|| format!("case {} has no first actor", case.id))?;
        if let Some(position) = override_case.position {
            actor.position = position;
        }
        if let Some(rotation) = override_case.rotation {
            actor.rotation = rotation;
        }
        if let Some(velocity) = override_case.velocity {
            actor.velocity = velocity;
        }
        if let Some(duration) = override_case.duration_ticks {
            case.duration_ticks = duration;
        }
        if let Some(every) = override_case.telemetry_every_ticks {
            case.telemetry_every_ticks = every;
        }
        if let Some(controls) = &override_case.controls {
            case.controls = controls.clone();
        }
        if let Some(captures) = &override_case.captures {
            case.captures = captures.clone();
        }
        result.push(case);
    }
    Ok(result)
}

fn validate_case(case: &CaseSpec) -> Result<(), String> {
    if case.id.is_empty() {
        return Err("case id cannot be empty".into());
    }
    if case.duration_ticks == 0 {
        return Err(format!("case {} duration must be positive", case.id));
    }
    if case.telemetry_every_ticks == 0 {
        return Err(format!(
            "case {} telemetry interval must be positive",
            case.id
        ));
    }
    validate_world(&case.world)?;
    let mut actor_ids = std::collections::BTreeSet::new();
    for actor in &case.actors {
        if actor.id.is_empty() || !actor_ids.insert(actor.id.clone()) {
            return Err(format!("case {} has duplicate/empty actor id", case.id));
        }
        validate_actor(actor)?;
    }
    for control in &case.controls {
        if let Some(actor) = &control.actor
            && !actor_ids.contains(actor)
        {
            return Err(format!("control references unknown actor {actor}"));
        }
        if !control.throttle.is_finite()
            || !control.steering.is_finite()
            || !control.brake.is_finite()
            || control.throttle.abs() > 1.0
        {
            return Err("throttle must be finite and in -1..=1".into());
        }
        if control.steering.abs() > 1.0 || control.brake.abs() > 1.0 {
            return Err("steering and brake must be finite and in -1..=1".into());
        }
        if control
            .left_throttle
            .into_iter()
            .chain(control.right_throttle)
            .any(|value| !value.is_finite() || value.abs() > 1.0)
        {
            return Err("differential throttle must be finite and in -1..=1".into());
        }
    }
    let mut capture_names = std::collections::BTreeSet::new();
    for capture in &case.captures {
        if capture.name.is_empty() || !capture_names.insert(capture.name.clone()) {
            return Err(format!("case {} has duplicate/empty capture name", case.id));
        }
        if capture.tick.is_some() == capture.impact_delay_ticks.is_some() {
            return Err(format!(
                "capture {} needs exactly one of tick or impact_delay_ticks",
                capture.name
            ));
        }
        if let Some(tick) = capture.tick
            && tick >= case.duration_ticks
        {
            return Err(format!(
                "capture {} is beyond the case duration",
                capture.name
            ));
        }
        validate_camera(&capture.camera)?;
        if let Some(follow) = &capture.camera.follow
            && !actor_ids.contains(follow)
        {
            return Err(format!("capture references unknown actor {follow}"));
        }
    }
    Ok(())
}

fn validate_world(world: &WorldSpec) -> Result<(), String> {
    if world.gravity.iter().any(|value| !value.is_finite()) {
        return Err("gravity must be finite".into());
    }
    let terrain = &world.terrain;
    if !terrain.size.is_finite() || terrain.size < 16.0 {
        return Err("terrain size must be finite and at least 16 m".into());
    }
    if terrain.resolution < 8 || terrain.resolution > 1024 {
        return Err("terrain resolution must be in 8..=1024".into());
    }
    for value in [
        terrain.amplitude,
        terrain.frequency,
        terrain.spike_height,
        terrain.spike_spacing,
    ] {
        if !value.is_finite() || value < 0.0 {
            return Err("terrain parameters must be finite and non-negative".into());
        }
    }
    if terrain.spike_spacing == 0.0 && terrain.kind == TerrainKind::Spikes {
        return Err("spiky terrain needs a positive spike_spacing".into());
    }
    let mut ids = std::collections::BTreeSet::new();
    for obstacle in &world.obstacles {
        if obstacle.id.is_empty() || !ids.insert(obstacle.id.clone()) {
            return Err("obstacle ids must be non-empty and unique".into());
        }
        if obstacle
            .position
            .iter()
            .chain(&obstacle.rotation)
            .any(|v| !v.is_finite())
        {
            return Err(format!(
                "obstacle {} has a non-finite transform",
                obstacle.id
            ));
        }
        if !obstacle.friction.is_finite()
            || obstacle.friction < 0.0
            || !obstacle.restitution.is_finite()
            || !(0.0..=1.0).contains(&obstacle.restitution)
        {
            return Err(format!(
                "obstacle {} has invalid material values",
                obstacle.id
            ));
        }
        match obstacle.kind {
            ObstacleKind::Box => {
                if obstacle
                    .size
                    .iter()
                    .any(|value| !value.is_finite() || *value <= 0.0)
                {
                    return Err(format!("box obstacle {} needs positive size", obstacle.id));
                }
            }
            ObstacleKind::Cylinder => {
                if obstacle.radius.is_none_or(|v| !v.is_finite() || v <= 0.0)
                    || obstacle.height.is_none_or(|v| !v.is_finite() || v <= 0.0)
                {
                    return Err(format!(
                        "cylinder obstacle {} needs positive radius and height",
                        obstacle.id
                    ));
                }
            }
            ObstacleKind::Sphere => {
                if obstacle.radius.is_none_or(|v| !v.is_finite() || v <= 0.0) {
                    return Err(format!(
                        "sphere obstacle {} needs a positive radius",
                        obstacle.id
                    ));
                }
            }
        }
    }
    Ok(())
}

fn validate_actor(actor: &ActorSpec) -> Result<(), String> {
    if actor
        .position
        .iter()
        .chain(&actor.rotation)
        .any(|v| !v.is_finite())
        || actor
            .velocity
            .iter()
            .chain(&actor.angular_velocity)
            .any(|v| !v.is_finite())
    {
        return Err(format!("actor {} has a non-finite initial state", actor.id));
    }
    if let Some(mass) = actor.mass
        && (!mass.is_finite() || mass <= 0.0)
    {
        return Err(format!("actor {} mass must be positive", actor.id));
    }
    if let Some(dimensions) = actor.dimensions
        && dimensions
            .iter()
            .any(|value| !value.is_finite() || *value <= 0.0)
    {
        return Err(format!("actor {} has invalid visual dimensions", actor.id));
    }
    match actor.kind {
        ActorKind::WheeledVehicle | ActorKind::TrackedVehicle => {
            let model = actor
                .model
                .as_ref()
                .ok_or_else(|| format!("vehicle actor {} is missing its body model", actor.id))?;
            validate_asset_path(model)?;
            if actor.mass.is_none() {
                return Err(format!("vehicle actor {} needs mass", actor.id));
            }
            if actor.suspension.is_none() || actor.tire.is_none() || actor.drivetrain.is_none() {
                return Err(format!(
                    "vehicle actor {} needs suspension, tire and drivetrain descriptions",
                    actor.id
                ));
            }
            let suspension = actor.suspension.as_ref().unwrap();
            if suspension.rest_length <= 0.0
                || !suspension.rest_length.is_finite()
                || !suspension.travel.is_finite()
                || !suspension.spring_rate.is_finite()
                || !suspension.damper.is_finite()
                || suspension.travel < 0.0
                || suspension.travel >= suspension.rest_length
                || suspension.spring_rate <= 0.0
                || suspension.damper < 0.0
            {
                return Err(format!("actor {} has invalid suspension values", actor.id));
            }
            let tire = actor.tire.as_ref().unwrap();
            if !tire.friction.is_finite()
                || !tire.rolling_resistance.is_finite()
                || !tire.aerodynamic_drag.is_finite()
                || tire.friction < 0.0
                || tire.rolling_resistance < 0.0
                || tire.aerodynamic_drag < 0.0
            {
                return Err(format!("actor {} has invalid tire values", actor.id));
            }
            let drivetrain = actor.drivetrain.as_ref().unwrap();
            if drivetrain.torque_per_wheel < 0.0
                || !drivetrain.torque_per_wheel.is_finite()
                || drivetrain.wheel_spin_damping < 0.0
                || !drivetrain.wheel_spin_damping.is_finite()
            {
                return Err(format!("actor {} has invalid drivetrain values", actor.id));
            }
            match actor.kind {
                ActorKind::WheeledVehicle => {
                    if actor.wheels.is_empty() || !actor.tracks.is_empty() {
                        return Err(format!(
                            "wheeled actor {} needs wheels and no tracks",
                            actor.id
                        ));
                    }
                    let mut wheel_ids = std::collections::BTreeSet::new();
                    for wheel in &actor.wheels {
                        if wheel.id.is_empty() || !wheel_ids.insert(wheel.id.clone()) {
                            return Err(format!("actor {} has invalid wheel id", actor.id));
                        }
                        validate_wheel(wheel)?;
                        if wheel.initial_compression >= suspension.rest_length {
                            return Err(format!(
                                "wheel {} initial compression exceeds suspension travel",
                                wheel.id
                            ));
                        }
                    }
                }
                ActorKind::TrackedVehicle => {
                    if actor.tracks.is_empty() || !actor.wheels.is_empty() {
                        return Err(format!(
                            "tracked actor {} needs tracks and no wheels",
                            actor.id
                        ));
                    }
                    for track in &actor.tracks {
                        validate_asset_path(&track.model)?;
                        if track.length <= 0.0
                            || track.width <= 0.0
                            || track.radius <= 0.0
                            || !track.drive.is_finite()
                            || !track.initial_compression.is_finite()
                            || track.initial_compression < 0.0
                            || track.initial_compression >= suspension.rest_length
                        {
                            return Err(format!("actor {} has invalid track dimensions", actor.id));
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
        ActorKind::Cylinder => {
            if actor.radius.is_none_or(|v| !v.is_finite() || v <= 0.0)
                || actor.height.is_none_or(|v| !v.is_finite() || v <= 0.0)
            {
                return Err(format!(
                    "cylinder actor {} needs radius and height",
                    actor.id
                ));
            }
        }
        ActorKind::Sphere => {
            if actor.radius.is_none_or(|v| !v.is_finite() || v <= 0.0) {
                return Err(format!("sphere actor {} needs a positive radius", actor.id));
            }
        }
        ActorKind::Box => {
            let size = actor
                .size
                .or(actor.dimensions)
                .ok_or_else(|| format!("box actor {} needs size or dimensions", actor.id))?;
            if size.iter().any(|v| !v.is_finite() || *v <= 0.0) {
                return Err(format!("box actor {} has invalid size", actor.id));
            }
        }
    }
    Ok(())
}

fn validate_wheel(wheel: &WheelSpec) -> Result<(), String> {
    validate_asset_path(&wheel.model)?;
    if wheel.radius <= 0.0
        || wheel.width <= 0.0
        || wheel.source_radius <= 0.0
        || wheel.source_width <= 0.0
        || wheel.mass <= 0.0
        || wheel.mount.iter().any(|v| !v.is_finite())
        || !wheel.radius.is_finite()
        || !wheel.width.is_finite()
        || !wheel.source_radius.is_finite()
        || !wheel.source_width.is_finite()
        || !wheel.mass.is_finite()
        || !wheel.initial_omega.is_finite()
        || !wheel.initial_compression.is_finite()
        || wheel.initial_compression < 0.0
    {
        return Err(format!("wheel {} has invalid dimensions/mass", wheel.id));
    }
    Ok(())
}

fn validate_camera(camera: &CameraSpec) -> Result<(), String> {
    if camera.follow.is_some() == (camera.position.is_some() || camera.target.is_some()) {
        return Err("camera needs follow or a fixed position/target, not both".into());
    }
    if camera.position.is_some() != camera.target.is_some() {
        return Err("fixed camera needs both position and target".into());
    }
    if camera.distance <= 0.0
        || !camera.distance.is_finite()
        || !camera.height.is_finite()
        || !camera.look_height.is_finite()
        || !camera.yaw_offset.is_finite()
    {
        return Err("camera has invalid follow parameters".into());
    }
    Ok(())
}

pub fn validate_asset_path(path: &Path) -> Result<(), String> {
    if path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(format!(
            "scenario asset path must be relative to assets/: {}",
            path.display()
        ));
    }
    Ok(())
}

pub fn validate_assets_exist(assets_root: &Path, case: &CaseSpec) -> Result<(), String> {
    for actor in &case.actors {
        let mut paths = Vec::new();
        if let Some(model) = &actor.model {
            paths.push(model.clone());
        }
        paths.extend(actor.wheels.iter().map(|wheel| wheel.model.clone()));
        paths.extend(actor.tracks.iter().map(|track| track.model.clone()));
        for path in paths {
            validate_asset_path(&path)?;
            if !assets_root.join(&path).is_file() {
                return Err(format!("scenario asset does not exist: {}", path.display()));
            }
        }
    }
    Ok(())
}

/// A compact, deterministic summary of the raw telemetry. Engines are not
/// asked to pass/fail a scenario here; future analysis can compare these values
/// across implementations without changing the scenario description.
#[derive(Clone, Debug, Default, Serialize)]
pub struct DiagnosticSummary {
    pub samples: usize,
    pub finite: bool,
    pub impacts: usize,
    pub max_deformation: f32,
    pub actors: BTreeMap<String, ActorDiagnostics>,
    pub wheels: BTreeMap<String, WheelDiagnostics>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ActorDiagnostics {
    pub min_height: f32,
    pub max_height: f32,
    pub max_speed: f32,
    pub max_vertical_speed: f32,
    pub min_up_y: f32,
    pub max_up_y: f32,
    pub distance_travelled: f32,
    pub final_position: [f32; 3],
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct WheelDiagnostics {
    pub min_omega: f32,
    pub max_omega: f32,
    pub max_load: f32,
    pub contact_samples: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct TelemetrySample {
    pub tick: u64,
    pub time_seconds: f64,
    pub actors: Vec<ActorTelemetry>,
    pub wheels: Vec<WheelTelemetry>,
    pub impacts: Vec<ImpactTelemetry>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ActorTelemetry {
    pub id: String,
    pub kind: String,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub linear_velocity: [f32; 3],
    pub angular_velocity: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
    pub deformation: Option<f32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct WheelTelemetry {
    pub actor: String,
    pub id: String,
    pub index: usize,
    pub omega: f32,
    pub angle: f32,
    pub suspension_length: f32,
    pub compression: f32,
    pub load: f32,
    pub contact: bool,
    pub position: [f32; 3],
}

#[derive(Clone, Debug, Serialize)]
pub struct ImpactTelemetry {
    pub tick: u64,
    pub actor: String,
    pub obstacle: String,
    pub speed: f32,
    pub point: [f32; 3],
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scenario_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scenarios")
    }

    #[test]
    fn built_in_library_and_assets_are_valid() {
        let root = scenario_root();
        let library = ScenarioLibrary::load_from(&root).expect("built-in scenarios");
        assert_eq!(library.scenarios.len(), 5);
        assert_eq!(library.scenario("sedan_crash").unwrap().cases.len(), 6);
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        for scenario in &library.scenarios {
            for case in &scenario.cases {
                validate_assets_exist(&assets, case).unwrap_or_else(|error| {
                    panic!("{}/{} has invalid assets: {error}", scenario.id, case.id)
                });
            }
        }
    }

    #[test]
    fn sedan_overrides_are_independent_and_keep_base_position() {
        let file: ScenarioFile = read_json(&scenario_root().join("sedan_crash.json")).unwrap();
        let cases = expand_cases(&file).unwrap();
        assert_eq!(cases.len(), 6);
        assert_eq!(file.base.actors[0].position, [0.0, 0.61, 12.0]);
        assert_eq!(cases[0].actors[0].position, file.base.actors[0].position);
        assert_ne!(cases[0].actors[0].velocity, cases[3].actors[0].velocity);
        assert!(cases.iter().all(|case| case.actors[0].wheels.len() == 4));
    }

    #[test]
    fn rolling_car_is_explicitly_free_rolling() {
        let library = ScenarioLibrary::load_from(&scenario_root()).unwrap();
        let case = library.case("car_rolling", "car_flat").unwrap();
        let actor = &case.actors[0];
        assert_eq!(actor.drivetrain.as_ref().unwrap().wheel_spin_damping, 0.0);
        assert!(actor.wheels.iter().all(|wheel| !wheel.driven));
        assert!(actor.wheels.iter().all(|wheel| wheel.initial_omega > 0.0));
    }
}
