//! Current Avian/Bevy adapter for the engine-neutral scenario runner.
//!
//! This is intentionally an adapter, not a second scenario language.  In
//! particular, scenario JSON never contains Avian forces, contact hooks or
//! collider constructors.  The current adapter reuses the game's vehicle and
//! soft-body systems and clearly reports where its rigid wheel proxies are not
//! the requested soft tire or continuous-track model.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

use avian3d::{
    parry::{
        math::Vector as ParryVector,
        shape::{HeightField, HeightFieldFlags, SharedShape},
        utils::Array2,
    },
    prelude::*,
};
use bevy::{
    asset::LoadState,
    gltf::{GltfPlugin, convert_coordinates::GltfConvertCoordinates},
    prelude::*,
    render::view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    time::TimeUpdateStrategy,
    ui::IsDefaultUiCamera,
    window::ExitCondition,
    winit::WinitPlugin,
};

use crate::{
    content::{
        Content, FixtureDefinition, MapDefinition, SurfaceDefinition, SuspensionType,
        TerrainDefinition, VehicleDefinition, WheelCornerDefinition,
    },
    graphics::hex_color,
    input::GameInput,
    screenshot::{ScreenshotTarget, create_headless_target},
    softbody::{DeformableBody, DeformableVehiclePart},
    suspension::{
        SuspensionLink, WheelBody, WheelHubVisual, WheelSpin,
        update_suspension_motor_targets_substep, update_suspension_visuals,
    },
    vehicle::{
        FIXED_HZ, Vehicle, VehicleCollision, apply_impact_requests, apply_vehicle_paint,
        initialize_vehicle_visuals, spawn_vehicle_with_rotation, vehicle_physics,
    },
};

use super::{
    CaptureRecord, ScenarioReport,
    spec::{
        ActorKind, ActorSpec, ActorTelemetry, CameraSpec, CaseSpec, ControlSpec, DiagnosticSummary,
        ImpactTelemetry, ObstacleKind, ScenarioLibrary, TelemetrySample, TerrainKind, TerrainSpec,
        WheelDiagnostics, WheelSpec, WheelTelemetry, validate_assets_exist,
    },
};

const READY_QUIET_FRAMES: u32 = 20;
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(45);
const RUN_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Resource, Clone)]
struct CaptureSender(Sender<()>);

#[derive(Component, Clone)]
struct ScenarioActor {
    id: String,
    kind: ActorKind,
    initial_omega: [f32; 4],
    initial_compression: [f32; 4],
    initialized: bool,
    proxy: bool,
}

#[derive(Component)]
struct ScenarioObstacle {
    id: String,
}

#[derive(Component)]
struct ScenarioCamera;

#[derive(Resource)]
struct Runtime {
    case: CaseSpec,
    output_dir: PathBuf,
    screenshots: bool,
    definitions: HashMap<String, VehicleDefinition>,
    actor_entities: HashMap<String, Entity>,
    obstacle_entities: HashMap<String, Entity>,
    ready: bool,
    warmup_done: bool,
    ready_quiet_frames: u32,
    tick: u64,
    finished: bool,
    failed: Option<String>,
    impact_tick: Option<u64>,
    impacts: Vec<ImpactTelemetry>,
    last_impacts: HashMap<(Entity, String), u64>,
    captures: Vec<CaptureRecord>,
    capture_requested: Vec<bool>,
    active_capture: Option<usize>,
    capture_pending: bool,
    telemetry: Vec<TelemetrySample>,
    warnings: Vec<String>,
}

impl Runtime {
    fn new(
        _scenario_id: String,
        case: CaseSpec,
        output_dir: PathBuf,
        screenshots: bool,
        definitions: HashMap<String, VehicleDefinition>,
    ) -> Self {
        let mut warnings = Vec::new();
        let mut vehicle_count = 0;
        for actor in &case.actors {
            match actor.kind {
                ActorKind::WheeledVehicle | ActorKind::TrackedVehicle => vehicle_count += 1,
                _ => {}
            }
            if actor.tire.as_ref().is_some_and(|tire| tire.soft) {
                warnings.push(format!(
                    "{} requests soft tires; the Avian adapter currently uses rigid cylinder tire proxies",
                    actor.id
                ));
            }
            if actor.kind == ActorKind::TrackedVehicle {
                warnings.push(format!(
                    "{} requests continuous tracks; the Avian adapter uses hidden rigid wheel proxies with visual track meshes",
                    actor.id
                ));
            }
            if actor.soft_body {
                warnings.push(format!(
                    "{} uses the current chassis-attached bounded mass-spring soft-body approximation",
                    actor.id
                ));
            }
        }
        if vehicle_count > 1 {
            warnings.push(
                "The current adapter has one global driver input; use one vehicle per case for deterministic multi-vehicle runs"
                    .into(),
            );
        }
        let captures = case
            .captures
            .iter()
            .enumerate()
            .map(|(index, capture)| CaptureRecord {
                name: capture.name.clone(),
                requested_tick: 0,
                path: output_dir
                    .join("captures")
                    .join(format!("{index:02}_{}.png", sanitize(&capture.name))),
                status: "waiting".into(),
            })
            .collect::<Vec<_>>();
        let capture_requested = vec![false; case.captures.len()];
        Self {
            case,
            output_dir,
            screenshots,
            definitions,
            actor_entities: HashMap::new(),
            obstacle_entities: HashMap::new(),
            ready: false,
            warmup_done: false,
            ready_quiet_frames: 0,
            tick: 0,
            finished: false,
            failed: None,
            impact_tick: None,
            impacts: Vec::new(),
            last_impacts: HashMap::new(),
            captures,
            capture_requested,
            active_capture: None,
            capture_pending: false,
            telemetry: Vec::new(),
            warnings,
        }
    }
}

fn actor_kind_label(kind: ActorKind) -> &'static str {
    match kind {
        ActorKind::WheeledVehicle => "wheeled_vehicle",
        ActorKind::TrackedVehicle => "tracked_vehicle",
        ActorKind::Cylinder => "cylinder",
        ActorKind::Box => "box",
        ActorKind::Sphere => "sphere",
    }
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '_' | '-') {
                character
            } else {
                '_'
            }
        })
        .collect()
}

/// The current Bevy/Avian implementation of the scenario adapter boundary.
pub struct AvianAdapter;

impl super::PhysicsEngine for AvianAdapter {
    fn name(&self) -> &'static str {
        "avian"
    }

    fn run_case(
        &self,
        library: &ScenarioLibrary,
        scenario_id: &str,
        case_id: &str,
        output_root: &Path,
        screenshots: bool,
    ) -> Result<ScenarioReport, String> {
        run_case(library, scenario_id, case_id, output_root, screenshots)
    }
}

/// Run one case with the current engine. The returned report and all output
/// files are written even when a scenario fails, making failures comparable.
pub fn run_case(
    library: &ScenarioLibrary,
    scenario_id: &str,
    case_id: &str,
    output_root: &Path,
    screenshots: bool,
) -> Result<ScenarioReport, String> {
    let case = library.case(scenario_id, case_id)?.clone();
    let assets_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
    validate_assets_exist(&assets_root, &case)?;
    let output_dir = output_root.join(scenario_id).join(case_id);
    fs::create_dir_all(&output_dir)
        .map_err(|error| format!("could not create {}: {error}", output_dir.display()))?;

    let mut definitions = HashMap::new();
    let mut content = Content {
        vehicle: placeholder_vehicle(),
        map: scenario_map(),
    };
    let mut first_vehicle = true;
    for actor in &case.actors {
        if matches!(
            actor.kind,
            ActorKind::WheeledVehicle | ActorKind::TrackedVehicle
        ) {
            let definition = definition_for_actor(actor)?;
            if first_vehicle {
                content.vehicle = definition.clone();
                first_vehicle = false;
            }
            definitions.insert(actor.id.clone(), definition);
        }
    }
    let runtime = Runtime::new(
        scenario_id.to_owned(),
        case.clone(),
        output_dir.clone(),
        screenshots,
        definitions,
    );
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut app = build_app(runtime, content, sender);
    app.finish();
    app.cleanup();

    let started = Instant::now();
    let mut pause_once = false;
    let mut capture_started: Option<Instant> = None;
    loop {
        let (ready, pending, finished, failed) = {
            let runtime = app.world().resource::<Runtime>();
            (
                runtime.ready,
                runtime.capture_pending,
                runtime.finished,
                runtime.failed.clone(),
            )
        };
        if failed.is_some() || (finished && !pending) {
            break;
        }
        if started.elapsed() > RUN_TIMEOUT {
            let mut runtime = app.world_mut().resource_mut::<Runtime>();
            runtime.failed = Some(format!(
                "scenario exceeded {} seconds",
                RUN_TIMEOUT.as_secs()
            ));
            runtime.finished = true;
            break;
        }
        if pending && capture_started.is_none() {
            capture_started = Some(Instant::now());
        }
        if !pending {
            capture_started = None;
        }
        if capture_started.is_some_and(|start| start.elapsed() > CAPTURE_TIMEOUT) {
            let mut runtime = app.world_mut().resource_mut::<Runtime>();
            runtime.failed = Some("screenshot readback timed out".into());
            runtime.finished = true;
            break;
        }

        let strategy = if !ready || pending || pause_once || finished {
            TimeUpdateStrategy::ManualDuration(Duration::ZERO)
        } else {
            TimeUpdateStrategy::FixedTimesteps(1)
        };
        *app.world_mut().resource_mut::<TimeUpdateStrategy>() = strategy;
        app.update();
        pause_once = false;

        let mut captured = false;
        while receiver.try_recv().is_ok() {
            captured = true;
        }
        if captured {
            let mut runtime = app.world_mut().resource_mut::<Runtime>();
            runtime.capture_pending = false;
            if let Some(index) = runtime.active_capture.take()
                && index != usize::MAX
            {
                runtime.captures[index].status = "saved".into();
            }
            runtime.capture_pending = false;
            pause_once = true;
        }
    }

    let runtime = app.world().resource::<Runtime>();
    let status = if runtime.failed.is_some() {
        "failed"
    } else {
        "completed"
    };
    let mut summary = summarize(&runtime.telemetry, &runtime.impacts);
    summary.finite &= runtime.failed.is_none();
    let report = ScenarioReport {
        schema_version: super::spec::SCHEMA_VERSION,
        engine: "avian".into(),
        scenario: scenario_id.into(),
        case: case_id.into(),
        status: status.into(),
        fixed_hz: FIXED_HZ,
        requested_ticks: case.duration_ticks,
        completed_ticks: runtime.tick,
        telemetry_path: output_dir.join("telemetry.jsonl"),
        captures: runtime.captures.clone(),
        warnings: runtime.warnings.clone(),
        summary,
        error: runtime.failed.clone(),
    };
    write_outputs(&output_dir, &report, &runtime.telemetry)?;
    Ok(report)
}

fn write_outputs(
    output_dir: &Path,
    report: &ScenarioReport,
    telemetry: &[TelemetrySample],
) -> Result<(), String> {
    let mut lines = String::new();
    for sample in telemetry {
        lines.push_str(&serde_json::to_string(sample).map_err(|error| error.to_string())?);
        lines.push('\n');
    }
    fs::write(&report.telemetry_path, lines)
        .map_err(|error| format!("could not write telemetry: {error}"))?;
    let _ = fs::remove_file(output_dir.join(".warmup.png"));
    let report_path = output_dir.join("report.json");
    fs::write(
        &report_path,
        serde_json::to_string_pretty(report).map_err(|error| error.to_string())?,
    )
    .map_err(|error| format!("could not write report {}: {error}", report_path.display()))?;
    Ok(())
}

fn build_app(runtime: Runtime, content: Content, sender: Sender<()>) -> App {
    let window_plugin = WindowPlugin {
        primary_window: None,
        exit_condition: ExitCondition::DontExit,
        ..default()
    };
    let default_plugins = DefaultPlugins
        .set(AssetPlugin {
            file_path: asset_root(),
            ..default()
        })
        .set(window_plugin)
        .set(GltfPlugin {
            convert_coordinates: GltfConvertCoordinates {
                rotate_scene_entity: true,
                rotate_meshes: false,
            },
            ..default()
        })
        .disable::<WinitPlugin>();
    // Keep the same renderer and glTF coordinate contract as the game. The
    // custom runner below owns app.update(), so no ScheduleRunner is needed.
    let mut app = App::new();
    app.add_plugins((default_plugins, PhysicsPlugins::default()))
        .insert_resource(runtime)
        .insert_resource(content)
        .insert_resource(GameInput::default())
        .insert_resource(Time::<Fixed>::from_hz(FIXED_HZ))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO))
        .insert_resource(SubstepCount(4))
        .insert_resource(ScreenshotTarget::default())
        .insert_resource(CaptureSender(sender))
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (
                initialize_vehicle_visuals,
                apply_vehicle_paint,
                update_suspension_visuals,
                hide_track_proxy_visuals,
                check_ready,
                warmup_capture,
                process_captures,
            )
                .chain(),
        )
        .add_systems(
            FixedPostUpdate,
            (
                apply_initial_state.before(vehicle_physics),
                scenario_controls.before(vehicle_physics),
                vehicle_physics.before(PhysicsSystems::StepSimulation),
                apply_impact_requests
                    .after(vehicle_physics)
                    .before(PhysicsSystems::StepSimulation),
            ),
        )
        .add_systems(
            SubstepSchedule,
            update_suspension_motor_targets_substep
                .after(avian3d::dynamics::solver::schedule::SubstepSolverSystems::WarmStart)
                .before(
                    avian3d::dynamics::solver::schedule::SubstepSolverSystems::SolveConstraints,
                ),
        )
        .add_systems(
            FixedPostUpdate,
            (
                crate::softbody::soft_body_physics.after(PhysicsSystems::Writeback),
                observe.after(crate::softbody::soft_body_physics),
            ),
        );
    app
}

fn asset_root() -> String {
    let local = PathBuf::from("assets");
    let root = if local.is_dir() {
        local
    } else {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets")
    };
    root.canonicalize()
        .unwrap_or(root)
        .to_string_lossy()
        .into_owned()
}

fn placeholder_vehicle() -> VehicleDefinition {
    VehicleDefinition {
        id: "scenario_placeholder".into(),
        name: "Scenario placeholder".into(),
        description: "Unused when a case contains only rigid primitives".into(),
        mass: 1.0,
        engine_torque: 0.0,
        wheel_spin_damping: 0.0,
        rolling_resistance: 0.0,
        aerodynamic_drag: 0.0,
        wheel_radius: 1.0,
        wheel_width: 1.0,
        wheelbase: 1.0,
        track_width: 1.0,
        wheel_mount_positions: None,
        suspension_rest_length: 1.0,
        suspension_travel: 0.0,
        suspension_type: SuspensionType::IndependentDoubleWishbone,
        wheel_mass: 1.0,
        spring_rate: 1.0,
        damper: 1.0,
        tire_friction: 1.0,
        steering_angle: 0.1,
        body_color: "#C87533".into(),
        accent_color: "#26343A".into(),
        spawn: [0.0, 0.0],
        model: PathBuf::from("models/shared/offroad_wheel.glb"),
        preview: None,
        wheel_model: PathBuf::from("models/shared/offroad_wheel.glb"),
        wheel_corners: None,
        wheel_model_radius: 1.0,
        wheel_model_width: 1.0,
        collider_size: [1.0; 3],
        fixtures: vec![],
        suspension_assets: None,
    }
}

fn scenario_map() -> MapDefinition {
    MapDefinition {
        id: "scenario".into(),
        name: "Scenario".into(),
        // Soft-body wrapping is disabled in this adapter. A large value keeps
        // its teleport heuristic from mistaking ordinary scenario motion for a
        // periodic-map wrap.
        size: 100_000.0,
        grid_resolution: 16,
        seed: 0,
        spawn: [0.0, 0.0],
        preview: None,
        sky_color: "#A9C7E8".into(),
        fog_color: "#C4D5E5".into(),
        sun_color: "#FFF1D6".into(),
        terrain: TerrainDefinition {
            base_height: 0.0,
            dune_height: 0.0,
            roughness: 0.0,
            flat_spawn_radius: 0.0,
        },
        surface: SurfaceDefinition {
            grip_multiplier: 1.0,
            ..default()
        },
        ramps: vec![],
        rocks: vec![],
    }
}

fn setup(
    mut commands: Commands,
    mut runtime: ResMut<Runtime>,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let target = create_headless_target(&mut images);
    commands.insert_resource(ScreenshotTarget(target.clone()));
    commands.insert_resource(ClearColor(hex_color("#A9C7E8")));
    commands.insert_resource(GlobalAmbientLight {
        color: hex_color("#FFF1D6"),
        brightness: 180.0,
        ..default()
    });
    commands.spawn((
        DirectionalLight {
            illuminance: 4_200.0,
            color: hex_color("#FFF1D6"),
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(35.0, 55.0, 25.0).looking_at(Vec3::ZERO, Vec3::Y),
        Name::new("Scenario sun"),
    ));
    let camera_entity = commands
        .spawn((
            Camera3d::default(),
            target,
            IsDefaultUiCamera,
            ScenarioCamera,
            Transform::from_xyz(12.0, 8.0, 18.0).looking_at(Vec3::ZERO, Vec3::Y),
            Name::new("Scenario camera"),
        ))
        .id();

    let terrain = ScenarioTerrain::new(&runtime.case.world.terrain);
    let (terrain_mesh, vertices) = terrain.geometry();
    let terrain_collider = terrain.collider(&vertices);
    let terrain_material = materials.add(StandardMaterial {
        base_color: match terrain.spec.kind {
            TerrainKind::Flat => hex_color("#777C80"),
            TerrainKind::Bumps => hex_color("#8A7355"),
            TerrainKind::Spikes => hex_color("#75634D"),
        },
        perceptual_roughness: 0.95,
        ..default()
    });
    commands.spawn((
        RigidBody::Static,
        terrain_collider,
        Mesh3d(meshes.add(terrain_mesh)),
        MeshMaterial3d(terrain_material),
        Name::new("Scenario terrain"),
    ));

    for obstacle in runtime.case.world.obstacles.clone() {
        let entity = spawn_obstacle(&mut commands, &mut meshes, &mut materials, &obstacle);
        runtime.obstacle_entities.insert(obstacle.id, entity);
    }

    let actors = runtime.case.actors.clone();
    let definitions = runtime.definitions.clone();
    if let Some(first_actor) = actors.first() {
        let position = Vec3::from_array(first_actor.position);
        commands.entity(camera_entity).insert(
            Transform::from_translation(position + Vec3::new(8.0, 5.0, 10.0))
                .looking_at(position, Vec3::Y),
        );
    }
    for actor in actors {
        let entity = match actor.kind {
            ActorKind::WheeledVehicle | ActorKind::TrackedVehicle => {
                let definition = definitions
                    .get(&actor.id)
                    .expect("vehicle definitions are built before setup")
                    .clone();
                let position = Vec3::from_array(actor.position);
                let rotation = euler(actor.rotation);
                let root = spawn_vehicle_with_rotation(
                    &mut commands,
                    &asset_server,
                    &mut materials,
                    definition,
                    position,
                    rotation,
                );
                commands.entity(root).insert((
                    LinearVelocity(Vec3::from_array(actor.velocity)),
                    AngularVelocity(Vec3::from_array(actor.angular_velocity)),
                ));
                root
            }
            ActorKind::Cylinder | ActorKind::Box | ActorKind::Sphere => {
                spawn_rigid_actor(&mut commands, &mut meshes, &mut materials, &actor)
            }
        };
        let (mut initial_omega, mut initial_compression) = ([0.0; 4], [0.0; 4]);
        if actor.kind == ActorKind::WheeledVehicle {
            for (index, wheel) in actor.wheels.iter().take(4).enumerate() {
                initial_omega[index] = wheel.initial_omega;
                initial_compression[index] = wheel.initial_compression;
            }
        } else if actor.kind == ActorKind::TrackedVehicle {
            let mut ordered_tracks = actor.tracks.clone();
            ordered_tracks.sort_by(|a, b| a.position[0].total_cmp(&b.position[0]));
            for (index, compression) in initial_compression.iter_mut().enumerate() {
                *compression = ordered_tracks
                    .get(index % ordered_tracks.len())
                    .map_or(0.0, |track| track.initial_compression);
            }
        }
        let proxy = actor.kind == ActorKind::TrackedVehicle;
        commands.entity(entity).insert(ScenarioActor {
            id: actor.id.clone(),
            kind: actor.kind,
            initial_omega,
            initial_compression,
            initialized: false,
            proxy,
        });
        runtime.actor_entities.insert(actor.id, entity);
    }
}

fn euler(angles: [f32; 3]) -> Quat {
    Quat::from_euler(EulerRot::XYZ, angles[0], angles[1], angles[2])
}

fn spawn_obstacle(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    obstacle: &super::spec::ObstacleSpec,
) -> Entity {
    let (collider, mesh) = match obstacle.kind {
        ObstacleKind::Box => (
            Collider::cuboid(obstacle.size[0], obstacle.size[1], obstacle.size[2]),
            Cuboid::new(obstacle.size[0], obstacle.size[1], obstacle.size[2]).into(),
        ),
        ObstacleKind::Cylinder => {
            let radius = obstacle.radius.unwrap();
            let height = obstacle.height.unwrap();
            (
                Collider::cylinder(radius, height),
                Cylinder::new(radius, height)
                    .mesh()
                    .resolution(32)
                    .segments(2)
                    .build(),
            )
        }
        ObstacleKind::Sphere => {
            let radius = obstacle.radius.unwrap();
            (
                Collider::sphere(radius),
                Sphere::new(radius)
                    .mesh()
                    .kind(bevy::mesh::SphereKind::Uv {
                        sectors: 32,
                        stacks: 16,
                    })
                    .build(),
            )
        }
    };
    let material = materials.add(StandardMaterial {
        base_color: hex_color("#9A9A96"),
        perceptual_roughness: 0.82,
        ..default()
    });
    commands
        .spawn((
            RigidBody::Static,
            collider,
            Friction::new(obstacle.friction),
            Restitution::new(obstacle.restitution),
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(material),
            Transform::from_translation(Vec3::from_array(obstacle.position))
                .with_rotation(euler(obstacle.rotation)),
            ScenarioObstacle {
                id: obstacle.id.clone(),
            },
            Name::new(format!("Scenario obstacle {}", obstacle.id)),
        ))
        .id()
}

fn spawn_rigid_actor(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    actor: &ActorSpec,
) -> Entity {
    let (collider, mesh) = match actor.kind {
        ActorKind::Cylinder => {
            let radius = actor.radius.unwrap();
            let height = actor.height.unwrap();
            (
                Collider::cylinder(radius, height),
                Cylinder::new(radius, height)
                    .mesh()
                    .resolution(48)
                    .segments(2)
                    .build(),
            )
        }
        ActorKind::Box => {
            let size = actor.size.or(actor.dimensions).unwrap();
            (
                Collider::cuboid(size[0], size[1], size[2]),
                Cuboid::new(size[0], size[1], size[2]).into(),
            )
        }
        ActorKind::Sphere => {
            let radius = actor.radius.unwrap();
            (
                Collider::sphere(radius),
                Sphere::new(radius)
                    .mesh()
                    .kind(bevy::mesh::SphereKind::Uv {
                        sectors: 32,
                        stacks: 16,
                    })
                    .build(),
            )
        }
        _ => unreachable!(),
    };
    let color = actor
        .color
        .as_deref()
        .map(hex_color)
        .unwrap_or(hex_color("#C87533"));
    let material = materials.add(StandardMaterial {
        base_color: color,
        perceptual_roughness: 0.65,
        ..default()
    });
    let mut entity = commands.spawn((
        RigidBody::Dynamic,
        collider,
        ColliderDensity(1.0),
        Friction::new(0.8),
        Restitution::new(0.0),
        LinearVelocity(Vec3::from_array(actor.velocity)),
        AngularVelocity(Vec3::from_array(actor.angular_velocity)),
        Transform::from_translation(Vec3::from_array(actor.position))
            .with_rotation(euler(actor.rotation)),
        Mesh3d(meshes.add(mesh)),
        MeshMaterial3d(material),
        Visibility::Visible,
        InheritedVisibility::default(),
        SleepingDisabled,
        Name::new(format!("Scenario actor {}", actor.id)),
    ));
    if let Some(mass) = actor.mass {
        entity.insert(Mass(mass));
    }
    entity.id()
}

fn definition_for_actor(actor: &ActorSpec) -> Result<VehicleDefinition, String> {
    let suspension = actor.suspension.as_ref().ok_or("missing suspension")?;
    let tire = actor.tire.as_ref().ok_or("missing tire")?;
    let drivetrain = actor.drivetrain.as_ref().ok_or("missing drivetrain")?;
    let (wheels, fixtures) = match actor.kind {
        ActorKind::WheeledVehicle => {
            if actor.wheels.len() != 4 {
                return Err(format!(
                    "Avian adapter requires exactly four wheels for {}; got {}",
                    actor.id,
                    actor.wheels.len()
                ));
            }
            (actor.wheels.clone(), Vec::new())
        }
        ActorKind::TrackedVehicle => tracked_proxy(actor),
        _ => return Err(format!("actor {} is not a vehicle", actor.id)),
    };
    let first = &wheels[0];
    let mounts = wheels.iter().map(|wheel| wheel.mount).collect::<Vec<_>>();
    let min_x = mounts
        .iter()
        .map(|mount| mount[0])
        .fold(f32::INFINITY, f32::min);
    let max_x = mounts
        .iter()
        .map(|mount| mount[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let min_z = mounts
        .iter()
        .map(|mount| mount[2])
        .fold(f32::INFINITY, f32::min);
    let max_z = mounts
        .iter()
        .map(|mount| mount[2])
        .fold(f32::NEG_INFINITY, f32::max);
    let corners = wheels
        .iter()
        .map(|wheel| WheelCornerDefinition {
            id: Some(wheel.id.clone()),
            mount: wheel.mount,
            radius: wheel.radius,
            width: wheel.width,
            model: Some(wheel.model.clone()),
            source_radius: Some(wheel.source_radius),
            source_width: Some(wheel.source_width),
            mass: Some(wheel.mass),
            driven: Some(wheel.driven),
            steering: Some(wheel.steering),
        })
        .collect();
    let dimensions = actor.dimensions.unwrap_or([2.0, 1.5, 5.0]);
    let definition = VehicleDefinition {
        id: actor.id.clone(),
        name: actor.id.clone(),
        description: "engine-neutral physics scenario".into(),
        mass: actor.mass.unwrap(),
        engine_torque: drivetrain.torque_per_wheel,
        wheel_spin_damping: drivetrain.wheel_spin_damping,
        rolling_resistance: tire.rolling_resistance,
        aerodynamic_drag: tire.aerodynamic_drag,
        wheel_radius: first.radius,
        wheel_width: first.width,
        wheelbase: (max_z - min_z).max(0.1),
        track_width: (max_x - min_x).max(0.1),
        wheel_mount_positions: None,
        suspension_rest_length: suspension.rest_length,
        suspension_travel: suspension.travel,
        suspension_type: SuspensionType::IndependentDoubleWishbone,
        wheel_mass: first.mass,
        spring_rate: suspension.spring_rate,
        damper: suspension.damper,
        tire_friction: tire.friction,
        steering_angle: 0.55,
        body_color: actor.color.clone().unwrap_or_else(|| "#C87533".into()),
        accent_color: "#26343A".into(),
        spawn: [0.0, 0.0],
        model: actor.model.clone().ok_or("missing vehicle model")?,
        preview: None,
        wheel_model: first.model.clone(),
        wheel_corners: Some(corners),
        wheel_model_radius: first.source_radius,
        wheel_model_width: first.source_width,
        collider_size: dimensions,
        fixtures,
        suspension_assets: None,
    };
    definition.validate()?;
    Ok(definition)
}

fn tracked_proxy(actor: &ActorSpec) -> (Vec<WheelSpec>, Vec<FixtureDefinition>) {
    let suspension = actor.suspension.as_ref().unwrap();
    let radius = (actor.tracks[0].radius * 0.72).min(0.32);
    let width = actor.tracks[0].width * 0.30;
    let mut ordered_tracks = actor.tracks.clone();
    ordered_tracks.sort_by(|a, b| a.position[0].total_cmp(&b.position[0]));
    let mut wheels = Vec::new();
    for (axle, z_factor) in [("front", -0.28), ("rear", 0.28)] {
        for track in &ordered_tracks {
            let center_y = track.position[1] - track.radius + radius;
            let mount_y = center_y + suspension.rest_length - track.initial_compression;
            wheels.push(WheelSpec {
                id: format!("{}_{}_proxy", track.id, axle),
                mount: [
                    track.position[0],
                    mount_y,
                    track.position[2] + track.length * z_factor,
                ],
                radius,
                width,
                model: PathBuf::from("models/shared/offroad_wheel.glb"),
                source_radius: 1.0,
                source_width: 1.0,
                mass: (actor.mass.unwrap() * 0.015).max(1.0),
                driven: true,
                steering: false,
                initial_omega: 0.0,
                initial_compression: track.initial_compression,
            });
        }
    }
    let fixtures = actor
        .tracks
        .iter()
        .map(|track| FixtureDefinition {
            asset: track.model.clone(),
            position: track.position,
            rotation: track.rotation,
            scale: [1.0; 3],
        })
        .collect();
    (wheels, fixtures)
}

// ---------------------------------------------------------------------------
// Deterministic terrain and per-tick systems

struct ScenarioTerrain {
    spec: TerrainSpec,
}

impl ScenarioTerrain {
    fn new(spec: &TerrainSpec) -> Self {
        Self { spec: spec.clone() }
    }

    fn height(&self, x: f32, z: f32) -> f32 {
        let spec = &self.spec;
        if spec.kind == TerrainKind::Flat {
            return 0.0;
        }
        let phase = (spec.seed % 997) as f32 * 0.37;
        let frequency = spec.frequency.max(0.001);
        let bumps = spec.amplitude
            * ((x * frequency + phase).sin() * (z * frequency * 0.83 - phase).cos()
                + 0.45 * ((x + z) * frequency * 1.7 + phase).sin());
        if spec.kind == TerrainKind::Bumps {
            return bumps;
        }
        let spacing = spec.spike_spacing.max(0.25);
        let cell_x = (x / spacing).round();
        let cell_z = (z / spacing).round();
        let dx = x - cell_x * spacing;
        let dz = z - cell_z * spacing;
        let distance = dx.hypot(dz);
        let radius = spacing * 0.42;
        let random = hash01(
            (cell_x as i32).wrapping_mul(73_856_093)
                ^ (cell_z as i32).wrapping_mul(19_349_663)
                ^ spec.seed as i32,
        );
        let spike = if distance < radius {
            spec.spike_height * (0.35 + random * 0.65) * (1.0 - distance / radius).powi(2)
        } else {
            0.0
        };
        bumps + spike
    }

    fn geometry(&self) -> (Mesh, Vec<Vec3>) {
        let resolution = self.spec.resolution as usize;
        let row_length = resolution + 1;
        let step = self.spec.size / resolution as f32;
        let half = self.spec.size * 0.5;
        let mut vertices = Vec::with_capacity(row_length * row_length);
        let mut normals = Vec::with_capacity(vertices.capacity());
        let mut colors = Vec::with_capacity(vertices.capacity());
        for row in 0..=resolution {
            let z = -half + row as f32 * step;
            for column in 0..=resolution {
                let x = -half + column as f32 * step;
                let y = self.height(x, z);
                vertices.push(Vec3::new(x, y, z));
                let epsilon = step * 0.25;
                let dx = self.height(x + epsilon, z) - self.height(x - epsilon, z);
                let dz = self.height(x, z + epsilon) - self.height(x, z - epsilon);
                let normal = Vec3::new(-dx, 2.0 * epsilon, -dz).normalize();
                normals.push([normal.x, normal.y, normal.z]);
                let shade = 0.88 + 0.12 * ((x * 0.17 + z * 0.11).sin() * 0.5 + 0.5);
                colors.push([shade, shade * 0.94, shade * 0.84, 1.0]);
            }
        }
        let mut indices = Vec::with_capacity(resolution * resolution * 2);
        for row in 0..resolution {
            for column in 0..resolution {
                let a = (row * row_length + column) as u32;
                let b = a + 1;
                let c = a + row_length as u32;
                let d = c + 1;
                indices.push([a, c, b]);
                indices.push([b, c, d]);
            }
        }
        let mut mesh = Mesh::new(
            bevy::render::render_resource::PrimitiveTopology::TriangleList,
            bevy::asset::RenderAssetUsages::MAIN_WORLD
                | bevy::asset::RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vertices.iter().map(|v| v.to_array()).collect::<Vec<_>>(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors);
        mesh.insert_indices(bevy::mesh::Indices::U32(
            indices.iter().flatten().copied().collect(),
        ));
        (mesh, vertices)
    }

    fn collider(&self, vertices: &[Vec3]) -> Collider {
        let resolution = self.spec.resolution as usize;
        let row_length = resolution + 1;
        let heights = Array2::from_fn(row_length, row_length, |row, column| {
            vertices[row * row_length + column].y
        });
        let field = HeightField::with_flags(
            heights,
            ParryVector::new(self.spec.size, 1.0, self.spec.size),
            HeightFieldFlags::FIX_INTERNAL_EDGES,
        );
        Collider::from(SharedShape::new(field))
    }
}

fn hash01(value: i32) -> f32 {
    let mut value = value as u32;
    value ^= value >> 16;
    value = value.wrapping_mul(0x7feb_352d);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846c_a68b);
    value ^= value >> 16;
    (value as f32) / u32::MAX as f32
}

fn apply_initial_state(
    mut actors: Query<
        (
            Entity,
            &mut ScenarioActor,
            &mut Vehicle,
            &Position,
            &Rotation,
            &LinearVelocity,
            &AngularVelocity,
        ),
        Without<WheelBody>,
    >,
    mut wheels: Query<
        (
            &WheelBody,
            &mut Position,
            &mut Transform,
            &mut LinearVelocity,
            &mut AngularVelocity,
        ),
        Without<Vehicle>,
    >,
) {
    for (entity, mut actor, mut vehicle, position, rotation, linear, angular) in &mut actors {
        if actor.initialized {
            continue;
        }
        for (index, (omega, compression)) in actor
            .initial_omega
            .into_iter()
            .zip(actor.initial_compression)
            .enumerate()
        {
            vehicle.wheels[index].omega = omega;
            vehicle.wheels[index].angle = 0.0;
            vehicle.wheels[index].compression = compression;
            vehicle.wheels[index].suspension_length =
                vehicle.definition.suspension_rest_length - compression;
        }
        // Independent wheel bodies do not inherit a rigid body's velocity or
        // transform automatically. Place each wheel at its requested initial
        // joint length, then initialize the complete velocity state.
        let up = rotation.0 * Vec3::Y;
        for (wheel, mut wheel_position, mut wheel_transform, mut wheel_linear, mut wheel_angular) in
            &mut wheels
        {
            if wheel.vehicle != entity {
                continue;
            }
            let compression = actor.initial_compression[wheel.index];
            if compression > 0.0 {
                wheel_position.0 += up * compression;
                wheel_transform.translation = wheel_position.0;
            }
            wheel_linear.0 = linear.0 + angular.0.cross(wheel_position.0 - position.0);
            wheel_angular.0 = angular.0;
        }
        actor.initialized = true;
    }
}

fn scenario_controls(runtime: Res<Runtime>, mut input: ResMut<GameInput>) {
    let mut selected: HashMap<String, ControlSpec> = HashMap::new();
    for control in &runtime.case.controls {
        if control.tick > runtime.tick {
            continue;
        }
        let id = control.actor.clone().unwrap_or_else(|| {
            runtime
                .case
                .actors
                .first()
                .map(|actor| actor.id.clone())
                .unwrap_or_default()
        });
        selected.insert(id, control.clone());
    }
    // The current vehicle system intentionally consumes the same GameInput as
    // free roam. Scenarios with multiple vehicles are reported as an adapter
    // limitation rather than silently giving them independent scripted forces.
    if let Some(actor) = runtime.case.actors.first()
        && let Some(control) = selected.get(&actor.id)
    {
        let (throttle, steering) = if actor.kind == ActorKind::TrackedVehicle {
            let left = control.left_throttle.unwrap_or(control.throttle);
            let right = control.right_throttle.unwrap_or(control.throttle);
            (
                (left + right) * 0.5,
                ((right - left) * 0.5).clamp(-1.0, 1.0),
            )
        } else {
            (control.throttle, control.steering)
        };
        input.set_throttle(throttle);
        input.set_steering(steering);
        input.set_brake(control.brake);
        input.set_handbrake(control.handbrake);
    }
}

fn hide_track_proxy_visuals(
    actors: Query<(Entity, &ScenarioActor)>,
    mut visuals: Query<(
        Option<&WheelSpin>,
        Option<&WheelHubVisual>,
        Option<&SuspensionLink>,
        &mut Visibility,
    )>,
) {
    let proxies = actors
        .iter()
        .filter(|(_, actor)| actor.proxy)
        .map(|(entity, _)| entity)
        .collect::<HashSet<_>>();
    if proxies.is_empty() {
        return;
    }
    for (spin, hub, link, mut visibility) in &mut visuals {
        let vehicle = spin
            .map(|value| value.vehicle)
            .or_else(|| hub.map(|value| value.vehicle))
            .or_else(|| link.map(|value| value.vehicle));
        if vehicle.is_some_and(|vehicle| proxies.contains(&vehicle)) {
            *visibility = Visibility::Hidden;
        }
    }
}

fn check_ready(
    mut runtime: ResMut<Runtime>,
    asset_server: Res<AssetServer>,
    roots: Query<(Entity, &WorldAssetRoot)>,
    children: Query<&Children>,
    meshes: Query<Entity, With<Mesh3d>>,
    collisions: Query<&VehicleCollision>,
    soft_bodies: Query<&DeformableBody>,
) {
    if runtime.ready || runtime.finished {
        return;
    }
    let mut loaded = true;
    for (entity, root) in &roots {
        match asset_server.get_load_state(root.0.id()) {
            Some(LoadState::Loaded) => {}
            Some(LoadState::Failed(error)) => {
                runtime.failed = Some(format!("scenario asset failed to load: {error}"));
                runtime.finished = true;
                return;
            }
            _ => {
                loaded = false;
                break;
            }
        }
        let has_mesh = meshes.get(entity).is_ok()
            || children
                .iter_descendants(entity)
                .any(|descendant| meshes.get(descendant).is_ok());
        if !has_mesh {
            loaded = false;
            break;
        }
    }
    if !collisions.iter().all(|collision| collision.generated > 0) {
        loaded = false;
    }
    if runtime.case.actors.iter().any(|actor| actor.soft_body)
        && soft_bodies.iter().next().is_none()
    {
        loaded = false;
    }
    if loaded {
        runtime.ready_quiet_frames += 1;
    } else {
        runtime.ready_quiet_frames = 0;
    }
    if runtime.ready_quiet_frames >= READY_QUIET_FRAMES {
        runtime.ready = true;
    }
}

fn warmup_capture(
    mut commands: Commands,
    mut runtime: ResMut<Runtime>,
    target: Res<ScreenshotTarget>,
    sender: Res<CaptureSender>,
) {
    if !runtime.screenshots {
        runtime.warmup_done = true;
        return;
    }
    if !runtime.ready || runtime.warmup_done || runtime.capture_pending {
        return;
    }
    runtime.warmup_done = true;
    runtime.capture_pending = true;
    // usize::MAX is a private warmup capture, not a report entry. It gives
    // Bevy a chance to compile the actual scene shaders before tick zero.
    runtime.active_capture = Some(usize::MAX);
    let path = runtime.output_dir.join(".warmup.png");
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let sender = sender.0.clone();
    commands
        .spawn(Screenshot(target.0.clone()))
        .observe(save_to_disk(path))
        .observe(move |_event: On<ScreenshotCaptured>| {
            let _ = sender.send(());
        });
}

fn process_captures(
    mut commands: Commands,
    mut runtime: ResMut<Runtime>,
    target: Res<ScreenshotTarget>,
    sender: Res<CaptureSender>,
    actors: Query<(Entity, &Position, &Rotation, &ScenarioActor)>,
    mut camera: Query<&mut Transform, With<ScenarioCamera>>,
) {
    if !runtime.ready || runtime.capture_pending {
        return;
    }
    let mut next = None;
    for (index, capture) in runtime.case.captures.iter().enumerate() {
        if runtime.capture_requested[index] {
            continue;
        }
        let due = if let Some(tick) = capture.tick {
            runtime.tick >= tick
        } else if let Some(delay) = capture.impact_delay_ticks {
            runtime
                .impact_tick
                .is_some_and(|impact| runtime.tick >= impact + delay)
        } else {
            false
        };
        if due {
            next = Some(index);
            break;
        }
    }
    if let Some(index) = next {
        runtime.capture_requested[index] = true;
        let capture = runtime.case.captures[index].clone();
        let current_tick = runtime.tick;
        let screenshots = runtime.screenshots;
        let actor_entities = runtime.actor_entities.clone();
        let path = runtime.captures[index].path.clone();
        runtime.captures[index].requested_tick = current_tick;
        if !screenshots {
            runtime.captures[index].status = "skipped".into();
        } else {
            let transform = capture_transform(&capture.camera, &actor_entities, &actors);
            for mut camera_transform in &mut camera {
                *camera_transform = transform;
            }
            runtime.captures[index].status = "capturing".into();
            runtime.active_capture = Some(index);
            runtime.capture_pending = true;
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let sender = sender.0.clone();
            commands
                .spawn(Screenshot(target.0.clone()))
                .observe(save_to_disk(path))
                .observe(move |_event: On<ScreenshotCaptured>| {
                    let _ = sender.send(());
                });
            return;
        }
    }
    if runtime.finished {
        for index in 0..runtime.capture_requested.len() {
            if !runtime.capture_requested[index] {
                runtime.capture_requested[index] = true;
                runtime.captures[index].status = if runtime.screenshots {
                    "not_triggered".into()
                } else {
                    "skipped".into()
                };
            }
        }
    }
}

fn capture_transform(
    camera: &CameraSpec,
    actor_entities: &HashMap<String, Entity>,
    actors: &Query<(Entity, &Position, &Rotation, &ScenarioActor)>,
) -> Transform {
    if let (Some(position), Some(target)) = (camera.position, camera.target) {
        return Transform::from_translation(Vec3::from_array(position))
            .looking_at(Vec3::from_array(target), Vec3::Y);
    }
    let Some(entity) = camera
        .follow
        .as_ref()
        .and_then(|id| actor_entities.get(id))
        .copied()
    else {
        return Transform::from_xyz(12.0, 8.0, 18.0).looking_at(Vec3::ZERO, Vec3::Y);
    };
    let Ok((_, position, rotation, _)) = actors.get(entity) else {
        return Transform::from_xyz(12.0, 8.0, 18.0).looking_at(Vec3::ZERO, Vec3::Y);
    };
    let forward = rotation.0 * Vec3::NEG_Z;
    let horizontal = Vec3::new(forward.x, 0.0, forward.z);
    let heading = if horizontal.length_squared() < 0.0001 {
        Quat::IDENTITY
    } else {
        Quat::from_rotation_y((-horizontal.x).atan2(-horizontal.z))
    } * Quat::from_rotation_y(camera.yaw_offset);
    let eye = position.0 + Vec3::Y * camera.height - heading * Vec3::NEG_Z * camera.distance;
    let target = position.0 + Vec3::Y * camera.look_height;
    Transform::from_translation(eye).looking_at(target, Vec3::Y)
}

fn observe(
    mut runtime: ResMut<Runtime>,
    collisions: Collisions,
    actors: Query<(
        Entity,
        &ScenarioActor,
        &Position,
        &Rotation,
        &LinearVelocity,
        &AngularVelocity,
    )>,
    vehicles: Query<&Vehicle>,
    wheels: Query<(Entity, &WheelBody, &Position)>,
    bodies: Query<(&DeformableBody, &DeformableVehiclePart)>,
    children: Query<&Children>,
    colliders: Query<&Collider>,
    obstacle_markers: Query<&ScenarioObstacle>,
) {
    if runtime.finished {
        return;
    }
    let tick = runtime.tick;
    let mut new_impacts = Vec::new();
    for (entity, actor, ..) in &actors {
        let mut actor_colliders = Vec::new();
        if colliders.get(entity).is_ok() {
            actor_colliders.push(entity);
        }
        actor_colliders.extend(
            children
                .iter_descendants(entity)
                .filter(|descendant| colliders.get(*descendant).is_ok()),
        );
        actor_colliders.extend(
            wheels
                .iter()
                .filter(|(_, wheel, _)| wheel.vehicle == entity)
                .map(|(_, wheel, _)| wheel.collision_entity),
        );
        for collider_entity in actor_colliders {
            for pair in collisions.collisions_with(collider_entity) {
                let other = if pair.collider1 == collider_entity {
                    pair.collider2
                } else {
                    pair.collider1
                };
                let Ok(obstacle) = obstacle_markers.get(other) else {
                    continue;
                };
                let mut speed = 0.0_f32;
                let mut point = Vec3::ZERO;
                for manifold in &pair.manifolds {
                    for contact in &manifold.points {
                        let candidate = (-contact.normal_speed).max(0.0);
                        if candidate > speed {
                            speed = candidate;
                            point = contact.point;
                        }
                    }
                }
                if speed < 2.0 {
                    continue;
                }
                let key = (entity, obstacle.id.clone());
                if runtime
                    .last_impacts
                    .get(&key)
                    .is_some_and(|last| tick - *last < 30)
                {
                    continue;
                }
                new_impacts.push(ImpactTelemetry {
                    tick,
                    actor: actor.id.clone(),
                    obstacle: obstacle.id.clone(),
                    speed,
                    point: point.to_array(),
                });
                runtime.last_impacts.insert(key, tick);
            }
        }
    }
    let tick_impacts = new_impacts.clone();
    for impact in new_impacts {
        if runtime.impact_tick.is_none() {
            runtime.impact_tick = Some(impact.tick);
        }
        runtime.impacts.push(impact);
    }

    let mut sample = TelemetrySample {
        tick,
        time_seconds: tick as f64 / FIXED_HZ,
        actors: Vec::new(),
        wheels: Vec::new(),
        impacts: tick_impacts,
    };
    let mut finite = true;
    for (entity, actor, position, rotation, linear, angular) in &actors {
        let root = Transform::from_translation(position.0).with_rotation(rotation.0);
        let inverse = root.compute_affine().inverse();
        let deformation = bodies
            .iter()
            .filter(|(_, part)| part.vehicle == entity)
            .map(|(body, _)| {
                body.world_positions
                    .iter()
                    .zip(&body.rest_positions)
                    .map(|(world, rest)| (inverse.transform_point3(*world) - *rest).length())
                    .fold(0.0_f32, f32::max)
            })
            .fold(0.0_f32, f32::max);
        let values_finite = position.0.is_finite()
            && rotation.0.is_finite()
            && linear.0.is_finite()
            && angular.0.is_finite()
            && deformation.is_finite();
        finite &= values_finite;
        sample.actors.push(ActorTelemetry {
            id: actor.id.clone(),
            kind: actor_kind_label(actor.kind).into(),
            position: position.0.to_array(),
            rotation: [rotation.0.x, rotation.0.y, rotation.0.z, rotation.0.w],
            linear_velocity: linear.0.to_array(),
            angular_velocity: angular.0.to_array(),
            up: (rotation.0 * Vec3::Y).to_array(),
            forward: (rotation.0 * Vec3::NEG_Z).to_array(),
            deformation: (deformation > 0.0).then_some(deformation),
        });
        if let Ok(vehicle) = vehicles.get(entity) {
            for (_, wheel, wheel_position) in &wheels {
                if wheel.vehicle != entity {
                    continue;
                }
                let state = vehicle.wheels[wheel.index];
                finite &= state.omega.is_finite()
                    && state.angle.is_finite()
                    && state.suspension_length.is_finite()
                    && state.compression.is_finite()
                    && state.load.is_finite()
                    && wheel_position.0.is_finite();
                let id = vehicle
                    .definition
                    .wheel_id(wheel.index)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("wheel_{}", wheel.index));
                sample.wheels.push(WheelTelemetry {
                    actor: actor.id.clone(),
                    id,
                    index: wheel.index,
                    omega: state.omega,
                    angle: state.angle,
                    suspension_length: state.suspension_length,
                    compression: state.compression,
                    load: state.load,
                    contact: state.contact,
                    position: wheel_position.0.to_array(),
                });
            }
        }
    }
    if !finite {
        runtime.failed = Some(format!("non-finite actor state at tick {tick}"));
        runtime.finished = true;
        return;
    }
    if tick.is_multiple_of(runtime.case.telemetry_every_ticks)
        || tick + 1 >= runtime.case.duration_ticks
    {
        runtime.telemetry.push(sample);
    }
    runtime.tick += 1;
    if runtime.tick >= runtime.case.duration_ticks {
        runtime.finished = true;
    }
}

fn summarize(samples: &[TelemetrySample], impacts: &[ImpactTelemetry]) -> DiagnosticSummary {
    let mut summary = DiagnosticSummary {
        samples: samples.len(),
        finite: true,
        impacts: impacts.len(),
        ..default()
    };
    let mut actor_builders = BTreeMap::new();
    for sample in samples {
        for actor in &sample.actors {
            let entry = actor_builders
                .entry(actor.id.clone())
                .or_insert_with(|| ActorDiagnosticsBuilder::new(actor.position));
            entry.update(actor);
        }
        for wheel in &sample.wheels {
            let key = format!("{}/{}", wheel.actor, wheel.id);
            let entry = summary
                .wheels
                .entry(key)
                .or_insert_with(|| WheelDiagnostics {
                    min_omega: wheel.omega,
                    max_omega: wheel.omega,
                    max_load: wheel.load,
                    contact_samples: 0,
                });
            entry.min_omega = entry.min_omega.min(wheel.omega);
            entry.max_omega = entry.max_omega.max(wheel.omega);
            entry.max_load = entry.max_load.max(wheel.load);
            entry.contact_samples += usize::from(wheel.contact);
        }
        if let Some(max) = sample
            .actors
            .iter()
            .filter_map(|actor| actor.deformation)
            .reduce(f32::max)
        {
            summary.max_deformation = summary.max_deformation.max(max);
        }
    }
    summary.actors = actor_builders
        .into_iter()
        .map(|(id, builder)| (id, builder.finish()))
        .collect();
    summary
}

struct ActorDiagnosticsBuilder {
    min_height: f32,
    max_height: f32,
    max_speed: f32,
    max_vertical_speed: f32,
    min_up_y: f32,
    max_up_y: f32,
    distance: f32,
    previous: [f32; 3],
    final_position: [f32; 3],
}

impl ActorDiagnosticsBuilder {
    fn new(position: [f32; 3]) -> Self {
        Self {
            min_height: position[1],
            max_height: position[1],
            max_speed: 0.0,
            max_vertical_speed: 0.0,
            min_up_y: 1.0,
            max_up_y: 1.0,
            distance: 0.0,
            previous: position,
            final_position: position,
        }
    }

    fn update(&mut self, actor: &ActorTelemetry) {
        let position = Vec3::from_array(actor.position);
        let previous = Vec3::from_array(self.previous);
        self.distance += position.distance(previous);
        self.previous = actor.position;
        self.final_position = actor.position;
        self.min_height = self.min_height.min(position.y);
        self.max_height = self.max_height.max(position.y);
        self.max_speed = self
            .max_speed
            .max(Vec3::from_array(actor.linear_velocity).length());
        self.max_vertical_speed = self
            .max_vertical_speed
            .max(Vec3::from_array(actor.linear_velocity).y.abs());
        let up_y = actor.up[1];
        self.min_up_y = self.min_up_y.min(up_y);
        self.max_up_y = self.max_up_y.max(up_y);
    }

    fn finish(self) -> crate::scenarios::spec::ActorDiagnostics {
        crate::scenarios::spec::ActorDiagnostics {
            min_height: self.min_height,
            max_height: self.max_height,
            max_speed: self.max_speed,
            max_vertical_speed: self.max_vertical_speed,
            min_up_y: self.min_up_y,
            max_up_y: self.max_up_y,
            distance_travelled: self.distance,
            final_position: self.final_position,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> ScenarioLibrary {
        ScenarioLibrary::load_from(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scenarios"))
            .unwrap()
    }

    #[test]
    fn vehicle_adapter_preserves_per_corner_dimensions_and_drive_flags() {
        let library = library();
        let case = library.case("top_fuel_wheelie", "top_fuel_launch").unwrap();
        let actor = &case.actors[0];
        let definition = definition_for_actor(actor).unwrap();
        let corners = definition.wheel_corners.as_ref().unwrap();
        assert_eq!(corners.len(), 4);
        assert_eq!(definition.wheel_radius(0), 0.23);
        assert_eq!(definition.wheel_radius(2), 0.48);
        assert!(!definition.wheel_driven(0));
        assert!(definition.wheel_driven(2));
        assert!(definition.wheel_steering(0));
        assert!(!definition.wheel_steering(2));
        assert_eq!(definition.wheel_spin_damping, 1.8);
    }

    #[test]
    fn tracked_actor_gets_four_hidden_proxy_wheels_and_two_visual_tracks() {
        let library = library();
        let case = library.case("tank_bumpy", "tank_spikes").unwrap();
        let actor = &case.actors[0];
        let definition = definition_for_actor(actor).unwrap();
        assert_eq!(definition.wheel_corners.as_ref().unwrap().len(), 4);
        assert_eq!(definition.fixtures.len(), 2);
        assert!(
            definition
                .wheel_corners
                .as_ref()
                .unwrap()
                .iter()
                .all(|wheel| wheel.driven == Some(true))
        );
        assert!(
            definition
                .wheel_corners
                .as_ref()
                .unwrap()
                .iter()
                .all(|wheel| wheel.steering == Some(false))
        );
    }

    #[test]
    fn spiky_terrain_is_finite_at_edges_and_flat_is_exactly_flat() {
        let spiky = ScenarioTerrain::new(&TerrainSpec {
            kind: TerrainKind::Spikes,
            size: 140.0,
            resolution: 280,
            amplitude: 0.22,
            frequency: 1.4,
            spike_height: 0.55,
            spike_spacing: 2.0,
            seed: 17,
        });
        for x in [-70.0, -35.0, 0.0, 35.0, 70.0] {
            for z in [-70.0, -35.0, 0.0, 35.0, 70.0] {
                assert!(spiky.height(x, z).is_finite(), "height at {x},{z}");
            }
        }
        let flat = ScenarioTerrain::new(&TerrainSpec {
            kind: TerrainKind::Flat,
            size: 80.0,
            resolution: 32,
            amplitude: 100.0,
            frequency: 100.0,
            spike_height: 100.0,
            spike_spacing: 2.0,
            seed: 0,
        });
        assert_eq!(flat.height(12.0, -9.0), 0.0);
    }
}
