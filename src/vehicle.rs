use std::collections::HashSet;

use avian3d::prelude::*;
use bevy::{
    camera::visibility::NoFrustumCulling,
    gltf::{GltfExtras, GltfMaterialName, GltfMeshExtras},
    math::Affine3A,
    prelude::*,
    time::Fixed,
};

use crate::{
    content::{Content, FixtureDefinition, SurfaceType, VehicleDefinition},
    graphics::{hex_color, material},
    input::GameInput,
    model::scene_handle,
    suspension::{WheelBody, spawn_wheel_assemblies},
};

pub use crate::softbody::{DeformableBody, DeformableVehiclePart, Impact};

pub const FIXED_HZ: f64 = 120.0;
const GRAVITY: f32 = 9.81;
const WHEEL_INERTIA: f32 = 3.8;
const MAX_TIRE_LOAD: f32 = 120_000.0;
const MAX_SUSPENSION_VELOCITY: f32 = 40.0;

#[derive(Component)]
pub struct Vehicle {
    pub definition: VehicleDefinition,
    pub wheels: [WheelState; 4],
    pub steering: f32,
    pub throttle: f32,
    pub brake: f32,
    pub reverse: bool,
    pub handbrake: bool,
    pub impact: Option<Impact>,
    pub impact_cooldown: f32,
    pub forward_speed: f32,
    pub speed: f32,
    pub surface: Surface,
    /// Set by teleport/inversion/recovery so the unparented wheel bodies are
    /// transformed together with the chassis before the next physics step.
    pub(crate) wheel_reset_pending: bool,
    /// Contact manifolds are stored in world space. A wrap or wheel reset moves
    /// the bodies without moving the previous step's manifolds, so tire forces
    /// must wait for one narrow-phase refresh instead of using stale points.
    /// Internal contact invalidation flag, public only so the game binary can
    /// use the shared wrapping system after the library extraction.
    pub contacts_stale: bool,
}

impl Vehicle {
    pub fn new(definition: VehicleDefinition) -> Self {
        let wheels = std::array::from_fn(|_| WheelState {
            suspension_length: definition.suspension_rest_length,
            ..default()
        });
        Self {
            definition,
            wheels,
            steering: 0.0,
            throttle: 0.0,
            brake: 0.0,
            reverse: false,
            handbrake: false,
            impact: None,
            impact_cooldown: 0.0,
            forward_speed: 0.0,
            speed: 0.0,
            surface: Surface::Dirt,
            wheel_reset_pending: false,
            contacts_stale: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WheelState {
    /// Rolling angular speed. Positive values roll towards local -Z.
    pub omega: f32,
    /// Accumulated rotation for the visual wheel.
    pub angle: f32,
    pub suspension_length: f32,
    pub compression: f32,
    pub contact: bool,
    pub load: f32,
    pub steer: f32,
    /// Relative extension velocity along the chassis suspension axis.
    pub suspension_velocity: f32,
    /// Most recent rigid-body contact frame, in world space.
    pub contact_point: Vec3,
    pub contact_normal: Vec3,
    pub contact_normal_speed: f32,
}

/// A contact frame read from Avian's previous rigid-body step.  Keeping the
/// contact point and normal with the wheel state lets the tire model use the
/// real cylinder/terrain manifold instead of assuming a chassis-down ray hit.
#[derive(Clone, Copy, Debug)]
struct WheelContact {
    point: Vec3,
    normal: Vec3,
    load: f32,
    normal_speed: f32,
}

/// Build an orthonormal tire basis in the contact plane. Using the chassis
/// forward vector directly would give tire forces a vertical component when
/// the chassis and terrain have different pitches.
fn tire_basis(rotation: Quat, steer: f32, normal: Vec3) -> (Vec3, Vec3) {
    let raw_forward = rotation * (Quat::from_rotation_y(steer) * Vec3::NEG_Z).normalize();
    let forward = (raw_forward - normal * raw_forward.dot(normal)).normalize_or(raw_forward);
    let right = forward.cross(normal).normalize_or(Vec3::X);
    (forward, right)
}

/// Load-based rolling resistance opposes the wheel's rolling direction. The
/// sign follows the contact velocity so reverse does not get forward resistance.
fn rolling_resistance_force(
    wheel_forward: Vec3,
    wheel_forward_speed: f32,
    normal_force: f32,
    coefficient: f32,
) -> Vec3 {
    let direction = if wheel_forward_speed.abs() > 0.001 {
        wheel_forward_speed.signum()
    } else {
        0.0
    };
    -wheel_forward * direction * normal_force * coefficient
}

/// Quadratic air drag, with the coefficient expressed in kg/m.
fn aerodynamic_drag_force(velocity: Vec3, coefficient: f32) -> Vec3 {
    let speed = velocity.length();
    if speed > 0.001 {
        -velocity * speed * coefficient
    } else {
        Vec3::ZERO
    }
}

#[derive(Clone, Copy, Debug)]
struct TireSlipForces {
    longitudinal: f32,
    lateral: f32,
}

/// Evaluate the tire forces at a candidate wheel speed. Keeping this in one
/// function is important: the implicit spin solve and the force applied to the
/// chassis must use exactly the same friction-circle state.
fn tire_slip_forces(
    omega: f32,
    wheel_forward_speed: f32,
    lateral_speed: f32,
    wheel_radius: f32,
    tire_friction: f32,
    tire_load: f32,
    lateral_grip: f32,
) -> TireSlipForces {
    let rolling_speed = omega * wheel_radius;
    let slip_ratio =
        (rolling_speed - wheel_forward_speed) / (2.0 + wheel_forward_speed.abs() * 0.12).max(2.0);
    let mut longitudinal = (slip_ratio * 10.0).clamp(-1.0, 1.0) * tire_friction * tire_load;
    let mut lateral = (-lateral_speed / (2.0 + wheel_forward_speed.abs() * 0.10)).clamp(-1.0, 1.0)
        * 7.0
        * tire_friction
        * tire_load
        * lateral_grip;
    let max_grip = tire_friction * tire_load;
    let combined = (longitudinal * longitudinal + lateral * lateral).sqrt();
    if combined > max_grip && combined > 0.001 {
        let scale = max_grip / combined;
        longitudinal *= scale;
        lateral *= scale;
    }
    TireSlipForces {
        longitudinal,
        lateral,
    }
}

/// Integrate wheel spin implicitly over one fixed tick.
///
/// The longitudinal slip force is a stiff, monotonic function of wheel speed.
/// Explicit Euler makes the update alternate and grow at normal tire loads:
/// its discrete feedback factor can be much larger than one in magnitude.
/// Solve `omega_new = omega + (drive - F_long(omega_new) * radius) * dt / I`
/// instead. The friction circle keeps F_long bounded, so the drive torque and
/// that bound provide a bracket for a bisection solve. This is both stable at
/// high load and independent of an arbitrary wheel-inertia or slip-gain tweak.
fn integrate_wheel_spin(
    omega: f32,
    wheel_forward_speed: f32,
    lateral_speed: f32,
    wheel_radius: f32,
    tire_friction: f32,
    tire_load: f32,
    lateral_grip: f32,
    drive_torque: f32,
    dt: f32,
) -> f32 {
    let max_grip = (tire_friction * tire_load).max(0.0);
    let dt_over_inertia = dt / WHEEL_INERTIA;
    let mut lower = omega + (drive_torque - max_grip * wheel_radius) * dt_over_inertia;
    let mut upper = omega + (drive_torque + max_grip * wheel_radius) * dt_over_inertia;
    let residual = |candidate: f32| {
        let forces = tire_slip_forces(
            candidate,
            wheel_forward_speed,
            lateral_speed,
            wheel_radius,
            tire_friction,
            tire_load,
            lateral_grip,
        );
        candidate - omega - (drive_torque - forces.longitudinal * wheel_radius) * dt_over_inertia
    };

    // The residual is monotonic because longitudinal force increases with
    // wheel speed, including after friction-circle scaling. The bounds above
    // bracket the root even when the tire is fully saturated.
    for _ in 0..28 {
        let midpoint = (lower + upper) * 0.5;
        if residual(midpoint) > 0.0 {
            upper = midpoint;
        } else {
            lower = midpoint;
        }
    }
    (lower + upper) * 0.5
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Dirt,
    Asphalt,
    Rock,
}

/// Marks the root of a glTF body scene.  Only descendants of this root are
/// candidates for soft-body deformation.
#[derive(Component)]
pub struct VehicleBody;

/// Marks a separately instanced fixture scene.  Fixtures are rigid, but their
/// meshes still contribute to the vehicle's generated compound collider.
#[derive(Component)]
pub struct VehicleFixture;

/// The JSON box is only a loading fallback.  It is removed as soon as the
/// first model-derived collider is available.
#[derive(Component)]
struct FallbackCollider;

#[derive(Component, Default)]
pub struct VehicleCollision {
    pub generated: usize,
}

/// Paint handles live on the vehicle root, allowing imported primitives to
/// retain their Blender materials while JSON colours override named paint
/// materials on any number of vehicles.
#[derive(Component, Clone)]
pub struct VehiclePaint {
    body: Handle<StandardMaterial>,
    accent: Handle<StandardMaterial>,
}

fn fixture_transform(fixture: &FixtureDefinition) -> Transform {
    Transform::from_translation(Vec3::from_array(fixture.position))
        .with_rotation(Quat::from_euler(
            EulerRot::XYZ,
            fixture.rotation[0],
            fixture.rotation[1],
            fixture.rotation[2],
        ))
        .with_scale(Vec3::from_array(fixture.scale))
}

pub fn spawn_vehicle(
    commands: &mut Commands,
    asset_server: &AssetServer,
    materials: &mut Assets<StandardMaterial>,
    definition: VehicleDefinition,
    spawn_position: Vec3,
) -> Entity {
    spawn_vehicle_with_rotation(
        commands,
        asset_server,
        materials,
        definition,
        spawn_position,
        Quat::IDENTITY,
    )
}

/// Spawn a vehicle with an explicit chassis yaw/rotation. Wheel bodies and
/// their joint frames use the same initial rotation as the chassis.
pub fn spawn_vehicle_with_rotation(
    commands: &mut Commands,
    asset_server: &AssetServer,
    materials: &mut Assets<StandardMaterial>,
    definition: VehicleDefinition,
    spawn_position: Vec3,
    spawn_rotation: Quat,
) -> Entity {
    let paint = VehiclePaint {
        body: material(materials, hex_color(&definition.body_color), 0.66),
        accent: material(materials, hex_color(&definition.accent_color), 0.58),
    };
    let collider = definition.collider_size;
    let root = commands
        .spawn((
            RigidBody::Dynamic,
            // This box keeps the car supported while its asynchronous glTF
            // scenes load.  Model colliders replace it during initialization.
            Collider::cuboid(collider[0], collider[1], collider[2]),
            Mass(definition.mass),
            // Keep joint reference frames stable while asynchronous model
            // colliders arrive. Inertia still comes from the generated compound;
            // only the center-of-mass reference is fixed at the authored origin.
            CenterOfMass::ZERO,
            NoAutoCenterOfMass,
            GravityScale(0.0),
            LinearDamping(0.025),
            AngularDamping(0.12),
            MaxLinearSpeed(90.0),
            MaxAngularSpeed(18.0),
            Transform::from_translation(spawn_position).with_rotation(spawn_rotation),
            GlobalTransform::default(),
            Visibility::Visible,
            InheritedVisibility::default(),
            Name::new(format!(
                "{} — {} — {}",
                definition.id, definition.name, definition.description
            )),
        ))
        .id();
    commands.entity(root).insert((
        paint.clone(),
        FallbackCollider,
        VehicleCollision::default(),
        NoAutoMass,
    ));

    let body_entity = commands
        .spawn((
            WorldAssetRoot(scene_handle(asset_server, &definition.model)),
            VehicleBody,
            Transform::default(),
            GlobalTransform::default(),
            Name::new("Blender vehicle body"),
        ))
        .id();
    commands.entity(root).add_child(body_entity);
    commands
        .entity(root)
        .insert(Vehicle::new(definition.clone()));

    // Fixtures are separate scene instances.  They follow the chassis but are
    // intentionally not included in its soft-body mesh set.
    for (index, fixture) in definition.fixtures.iter().enumerate() {
        let fixture_entity = commands
            .spawn((
                WorldAssetRoot(scene_handle(asset_server, &fixture.asset)),
                VehicleFixture,
                fixture_transform(fixture),
                GlobalTransform::default(),
                Name::new(format!("Shared fixture {}", index + 1)),
            ))
            .id();
        commands.entity(root).add_child(fixture_entity);
    }

    spawn_wheel_assemblies(
        commands,
        asset_server,
        &definition,
        root,
        paint,
        spawn_position,
        spawn_rotation,
    );

    root
}

fn ancestor_in_set(entity: Entity, ancestors: &Query<&ChildOf>, set: &HashSet<Entity>) -> bool {
    let mut current = entity;
    let mut visited = HashSet::new();
    while visited.insert(current) {
        if set.contains(&current) {
            return true;
        }
        let Ok(child_of) = ancestors.get(current) else {
            return false;
        };
        current = child_of.0;
    }
    false
}

fn ancestor_vehicle(
    entity: Entity,
    ancestors: &Query<&ChildOf>,
    vehicles: &Query<Entity, With<Vehicle>>,
) -> Option<Entity> {
    let mut current = entity;
    let mut visited = HashSet::new();
    while visited.insert(current) {
        if vehicles.get(current).is_ok() {
            return Some(current);
        }
        current = ancestors.get(current).ok()?.0;
    }
    None
}

#[derive(Clone, Copy)]
struct PartFlags {
    collision: bool,
    soft_body: bool,
}

/// Build a solid collider from the actual imported vertices.  Convex hulls are
/// preferred for dynamic bodies; planar decals/panels fall back to their exact
/// triangle mesh instead of disappearing from collision.
fn collider_from_mesh(mesh: &Mesh) -> Option<Collider> {
    let Some(bevy::mesh::VertexAttributeValues::Float32x3(positions)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        return None;
    };
    if positions
        .iter()
        .any(|position| !Vec3::from_array(*position).is_finite())
    {
        return None;
    }
    let points: Vec<Vec3> = positions
        .iter()
        .map(|position| Vec3::from_array(*position))
        .collect();
    if points.len() < 3 {
        return None;
    }
    if points.len() >= 4
        && let Some(collider) = Collider::convex_hull(&points)
    {
        return Some(collider);
    }

    let indices: Vec<usize> = mesh
        .indices()
        .map(|indices| indices.iter().collect())
        .unwrap_or_else(|| (0..positions.len()).collect());
    let triangles: Vec<[u32; 3]> = indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|triangle| [triangle[0] as u32, triangle[1] as u32, triangle[2] as u32])
        .filter(|triangle| {
            triangle
                .iter()
                .all(|index| (*index as usize) < positions.len())
        })
        .collect();
    (!triangles.is_empty()).then(|| Collider::trimesh(points, triangles))
}

/// Compute a mesh-to-vehicle transform by walking local node transforms.  This
/// does not depend on transform propagation having run for a newly spawned
/// asynchronous glTF scene yet.
fn relative_transform(
    entity: Entity,
    root: Entity,
    ancestors: &Query<&ChildOf>,
    transforms: &Query<&Transform>,
) -> Option<Affine3A> {
    let mut relative = Affine3A::IDENTITY;
    let mut current = entity;
    let mut visited = HashSet::new();
    while current != root && visited.insert(current) {
        relative = transforms.get(current).ok()?.compute_affine() * relative;
        current = ancestors.get(current).ok()?.0;
    }
    (current == root).then_some(relative)
}

fn metadata_flag(value: &str, name: &str) -> Option<bool> {
    let value: serde_json::Value = serde_json::from_str(value).ok()?;
    value
        .get(name)
        .or_else(|| value.get(format!("racetral_{name}").as_str()))
        .and_then(serde_json::Value::as_bool)
}

/// Read the Blender/glTF physics contract.  The closest explicit value wins;
/// missing values default to solid body parts and rigid fixtures.  New mods can
/// therefore opt individual objects out without changing Rust code.
fn part_flags(
    entity: Entity,
    default_soft_body: bool,
    ancestors: &Query<&ChildOf>,
    extras: &Query<&GltfExtras>,
    mesh_extras: &Query<&GltfMeshExtras>,
) -> PartFlags {
    let mut collision = None;
    let mut soft_body = None;
    let mut current = entity;
    let mut visited = HashSet::new();
    while visited.insert(current) {
        if collision.is_none()
            && let Ok(value) = extras.get(current)
        {
            collision = metadata_flag(&value.value, "collision");
        }
        if soft_body.is_none()
            && let Ok(value) = extras.get(current)
        {
            soft_body = metadata_flag(&value.value, "soft_body");
        }
        if collision.is_none()
            && let Ok(value) = mesh_extras.get(current)
        {
            collision = metadata_flag(&value.value, "collision");
        }
        if soft_body.is_none()
            && let Ok(value) = mesh_extras.get(current)
        {
            soft_body = metadata_flag(&value.value, "soft_body");
        }
        let Ok(child_of) = ancestors.get(current) else {
            break;
        };
        current = child_of.0;
    }
    PartFlags {
        collision: collision.unwrap_or(true),
        soft_body: soft_body.unwrap_or(default_soft_body),
    }
}

/// glTF scenes arrive asynchronously.  Solid body/fixture primitives receive
/// model-derived colliders, while deformable body primitives receive a cloned
/// mesh and a welded soft body.  Other cars can share the original GLB safely.
pub fn initialize_vehicle_visuals(
    mut commands: Commands,
    body_roots: Query<Entity, With<VehicleBody>>,
    fixture_roots: Query<Entity, With<VehicleFixture>>,
    vehicles: Query<Entity, With<Vehicle>>,
    ancestors: Query<&ChildOf>,
    transforms: Query<&Transform>,
    extras: Query<&GltfExtras>,
    mesh_extras: Query<&GltfMeshExtras>,
    mut collision_roots: Query<&mut VehicleCollision>,
    mut mesh_entities: Query<(
        Entity,
        &mut Mesh3d,
        &Transform,
        Option<&Collider>,
        Option<&DeformableBody>,
    )>,
    mut mesh_assets: ResMut<Assets<Mesh>>,
) {
    let body_roots: HashSet<Entity> = body_roots.iter().collect();
    let fixture_roots: HashSet<Entity> = fixture_roots.iter().collect();
    if body_roots.is_empty() && fixture_roots.is_empty() {
        return;
    }

    let mut colliders_initialized = 0;
    let mut soft_bodies_initialized = 0;
    for (entity, mut mesh_handle, _transform, existing_collider, existing_body) in
        &mut mesh_entities
    {
        let is_body = ancestor_in_set(entity, &ancestors, &body_roots);
        let is_fixture = ancestor_in_set(entity, &ancestors, &fixture_roots);
        if !is_body && !is_fixture {
            continue;
        }
        let Some(vehicle) = ancestor_vehicle(entity, &ancestors, &vehicles) else {
            continue;
        };
        let flags = part_flags(entity, is_body, &ancestors, &extras, &mesh_extras);
        let needs_collision = flags.collision && existing_collider.is_none();
        let needs_soft_body = is_body && flags.soft_body && existing_body.is_none();
        if !needs_collision && !needs_soft_body {
            continue;
        }
        let Some(mesh) = mesh_assets.get(&mesh_handle.0).cloned() else {
            continue;
        };

        if needs_collision && let Some(collider) = collider_from_mesh(&mesh) {
            commands.entity(entity).insert(collider);
            colliders_initialized += 1;
            if let Ok(mut collision) = collision_roots.get_mut(vehicle) {
                collision.generated += 1;
                if collision.generated == 1 {
                    commands.entity(vehicle).remove::<Collider>();
                    commands.entity(vehicle).remove::<FallbackCollider>();
                }
            }
        }

        if needs_soft_body
            && let Some(relative) = relative_transform(entity, vehicle, &ancestors, &transforms)
            && let Some(deformation) = DeformableBody::new(&mesh, relative)
        {
            mesh_handle.0 = mesh_assets.add(mesh);
            commands.entity(entity).insert((
                deformation,
                DeformableVehiclePart { vehicle },
                // Vertex deformation does not automatically refresh glTF AABBs.
                NoFrustumCulling,
            ));
            soft_bodies_initialized += 1;
        }
    }
    if colliders_initialized > 0 || soft_bodies_initialized > 0 {
        debug!(
            "Initialized {colliders_initialized} model colliders and {soft_bodies_initialized} soft bodies"
        );
    }
}

fn ancestor_paint(
    entity: Entity,
    ancestors: &Query<&ChildOf>,
    paints: &Query<&VehiclePaint>,
) -> Option<VehiclePaint> {
    let mut current = entity;
    let mut visited = HashSet::new();
    while visited.insert(current) {
        if let Ok(paint) = paints.get(current) {
            return Some(paint.clone());
        }
        current = ancestors.get(current).ok()?.0;
    }
    None
}

/// Blender material names are a small, stable paint contract.  Other imported
/// materials (rubber, glass, lamps, decals) remain exactly as authored.
pub fn apply_vehicle_paint(
    paints: Query<&VehiclePaint>,
    ancestors: Query<&ChildOf>,
    mut meshes: Query<(
        &GltfMaterialName,
        &ChildOf,
        &mut MeshMaterial3d<StandardMaterial>,
    )>,
) {
    for (name, child_of, mut mesh_material) in &mut meshes {
        let Some(paint) = ancestor_paint(child_of.0, &ancestors, &paints) else {
            continue;
        };
        let replacement = match name.0.as_str() {
            "Paint_Body" => Some(paint.body.clone()),
            "Paint_Accent" => Some(paint.accent.clone()),
            _ => None,
        };
        if let Some(replacement) = replacement
            && mesh_material.0 != replacement
        {
            mesh_material.0 = replacement;
        }
    }
}

const DRIVING_CONTACT_ALIGNMENT: f32 = 0.35;

fn is_driving_contact(normal: Vec3, chassis_up: Vec3) -> bool {
    normal.dot(chassis_up) > DRIVING_CONTACT_ALIGNMENT
}

fn suspension_normal_load(
    definition: &VehicleDefinition,
    compression: f32,
    extension_velocity: f32,
) -> f32 {
    (definition.spring_rate * compression - definition.damper * extension_velocity).max(0.0)
}

fn suspension_length_along_axis(
    definition: &VehicleDefinition,
    index: usize,
    root_position: Vec3,
    root_rotation: Quat,
    wheel_position: Vec3,
) -> f32 {
    let mount = root_position + root_rotation * definition.wheel_mounts()[index];
    let down = -(root_rotation * Vec3::Y);
    (wheel_position - mount).dot(down)
}

/// Read the strongest real contact for one tire. Avian's manifold normal points
/// from collider 1 to collider 2; flip it when the tire is collider 1 so it
/// always points from the ground toward the tire. The center check also makes
/// this robust to collider ordering changes in the broad phase.
fn read_wheel_contact(
    collisions: &Collisions,
    wheel_collider: Entity,
    wheel_entity: Entity,
    chassis: Entity,
    vehicle: Entity,
    wheel_center: Vec3,
    dt: f32,
    wheel_markers: &Query<&WheelBody>,
) -> Option<WheelContact> {
    let mut best: Option<(f32, WheelContact)> = None;
    let mut total_impulse = 0.0;
    for pair in collisions.collisions_with(wheel_collider) {
        // A wheel must not generate tire forces from its own chassis or from
        // another part of the same wheel assembly.
        if pair.body1 == Some(chassis) || pair.body2 == Some(chassis) {
            continue;
        }
        let other_body = if pair.body1 == Some(wheel_entity) {
            pair.body2
        } else {
            pair.body1
        };
        if other_body.is_some_and(|body| {
            wheel_markers
                .get(body)
                .is_ok_and(|wheel| wheel.vehicle == vehicle)
        }) {
            continue;
        }
        total_impulse += pair.total_normal_impulse_magnitude();
        for manifold in &pair.manifolds {
            for point in &manifold.points {
                let mut normal = manifold.normal;
                if pair.collider1 == wheel_collider {
                    normal = -normal;
                }
                let toward_center = wheel_center - point.point;
                if normal.dot(toward_center) < 0.0 {
                    normal = -normal;
                }
                let normal = normal.normalize_or(Vec3::Y);
                let score = point.normal_impulse.max(0.0) + point.penetration.max(0.0) * 100.0;
                if best.is_some_and(|(best_score, _)| score <= best_score) {
                    continue;
                }
                best = Some((
                    score,
                    WheelContact {
                        point: point.point,
                        normal,
                        load: 0.0,
                        normal_speed: point.normal_speed,
                    },
                ));
            }
        }
    }
    let (_, mut contact) = best?;
    contact.load = (total_impulse / dt.max(0.0001)).clamp(0.0, MAX_TIRE_LOAD);
    Some(contact)
}

/// Apply driver input to the chassis and the complete tire model to the four
/// independent wheel bodies once per fixed physics tick. Avian integrates the
/// chassis, wheel bodies, contacts, and prismatic suspension joints.
pub fn vehicle_physics(
    mut vehicles: Query<(Entity, Forces, &mut Vehicle), (With<Vehicle>, Without<WheelBody>)>,
    mut wheel_bodies: Query<(Entity, Forces, &WheelBody), (With<WheelBody>, Without<Vehicle>)>,
    keyboard: Res<GameInput>,
    time: Res<Time<Fixed>>,
    content: Res<Content>,
    collisions: Collisions,
    wheel_markers: Query<&WheelBody>,
) {
    let dt = time.delta_secs().clamp(0.001, 0.05);
    let throttle_axis = keyboard.throttle_axis();
    let steer_axis = keyboard.steering_axis();
    let brake_axis = keyboard.brake_axis();
    let forward_key = throttle_axis > 0.0;
    let back_key = throttle_axis < 0.0;
    let handbrake = keyboard.handbrake_active();

    // Chassis input and non-contact forces are prepared before touching any
    // wheel body. The two Queries are disjoint by marker filters. Remember
    // vehicles whose previous contact manifolds were invalidated by wrapping.
    let mut stale_contact_vehicles = HashSet::new();
    for (entity, mut forces, mut vehicle) in &mut vehicles {
        if vehicle.contacts_stale {
            stale_contact_vehicles.insert(entity);
        }
        let definition = vehicle.definition.clone();
        let linear_velocity = forces.linear_velocity();
        let rotation = forces.rotation();
        let forward = rotation * Vec3::NEG_Z;
        let forward_speed = linear_velocity.dot(forward);
        vehicle.forward_speed = forward_speed;
        vehicle.speed = linear_velocity.length();
        vehicle.surface = match content.map.surface.kind {
            SurfaceType::Dirt => Surface::Dirt,
            SurfaceType::Asphalt => Surface::Asphalt,
        };
        vehicle.handbrake = handbrake;
        vehicle.impact_cooldown = (vehicle.impact_cooldown - dt).max(0.0);

        // S brakes while moving forwards, then becomes reverse throttle at rest.
        vehicle.reverse = back_key && forward_speed <= 1.0;
        vehicle.throttle = if forward_key {
            throttle_axis
        } else if back_key && vehicle.reverse {
            -throttle_axis
        } else {
            0.0
        };
        vehicle.brake = if brake_axis > 0.0 {
            brake_axis
        } else if back_key && !vehicle.reverse {
            -throttle_axis
        } else if forward_key && forward_speed < -1.0 {
            throttle_axis
        } else {
            0.0
        };
        let speed_steering =
            definition.steering_angle * (1.0 - 0.48 * (forward_speed.abs() / 38.0).clamp(0.0, 1.0));
        let target_steering = steer_axis * speed_steering;
        vehicle.steering += (target_steering - vehicle.steering) * (dt * 8.0).min(1.0);

        forces.apply_linear_acceleration(Vec3::NEG_Y * GRAVITY);
        if definition.aerodynamic_drag > 0.0 {
            forces.apply_force(aerodynamic_drag_force(
                linear_velocity,
                definition.aerodynamic_drag,
            ));
        }
    }

    for (wheel_entity, wheel_forces, wheel_body) in &mut wheel_bodies {
        let Ok((chassis_entity, mut chassis_forces, mut vehicle)) =
            vehicles.get_mut(wheel_body.vehicle)
        else {
            continue;
        };
        let definition = vehicle.definition.clone();
        let index = wheel_body.index;
        let wheel_radius = definition.wheel_radius(index);
        let root_position = chassis_forces.position();
        let root_rotation = chassis_forces.rotation();
        let root_up = root_rotation * Vec3::Y;
        let down = -root_up;
        let mount = root_position + root_rotation * definition.wheel_mounts()[index];
        let wheel_position = wheel_forces.position();
        let length = suspension_length_along_axis(
            &definition,
            index,
            root_position,
            root_rotation,
            wheel_position,
        );
        let mount_velocity = chassis_forces.velocity_at_point(mount);
        // Measure suspension motion at the wheel-side joint anchor, not at the
        // tire center. The prismatic motor uses those same anchor velocities.
        let wheel_anchor =
            wheel_position + wheel_forces.rotation() * Vec3::Y * definition.suspension_rest_length;
        let suspension_velocity =
            (wheel_forces.velocity_at_point(wheel_anchor) - mount_velocity).dot(down);
        let mut state = vehicle.wheels[index];
        state.steer = if definition.wheel_steering(index) {
            vehicle.steering
        } else {
            0.0
        };
        state.suspension_length = if length.is_finite() {
            length
        } else {
            definition.suspension_rest_length
        };
        state.suspension_velocity = if suspension_velocity.is_finite() {
            suspension_velocity.clamp(-MAX_SUSPENSION_VELOCITY, MAX_SUSPENSION_VELOCITY)
        } else {
            0.0
        };
        state.compression = (definition.suspension_rest_length - state.suspension_length)
            .clamp(0.0, definition.suspension_travel);
        state.contact = false;
        state.contact_point = wheel_position;
        state.contact_normal = root_up;
        state.contact_normal_speed = 0.0;

        let contact = if stale_contact_vehicles.contains(&wheel_body.vehicle) {
            // `Collisions` still contains the previous narrow-phase result.
            // Its points are on the old side of the periodic seam and must not
            // be used as force application points after the bodies are moved.
            None
        } else {
            read_wheel_contact(
                &collisions,
                wheel_body.collision_entity,
                wheel_entity,
                chassis_entity,
                wheel_body.vehicle,
                wheel_position,
                dt,
                &wheel_markers,
            )
        };
        let tire_friction = effective_tire_friction(&definition, &content.map);
        let mut omega = state.omega;

        if let Some(contact) = contact {
            state.contact = true;
            let spring_load =
                suspension_normal_load(&definition, state.compression, state.suspension_velocity);
            // Contact impulses include joint and substep noise. For a normal
            // suspension contact, the spring/damper load is the stable tire
            // load; sideways impacts still use the measured contact impulse.
            let target_load = if is_driving_contact(contact.normal, root_up) {
                spring_load.max(contact.load * 0.10)
            } else {
                contact.load
            }
            .min(MAX_TIRE_LOAD);
            let load_blend = (dt * 12.0).min(1.0);
            state.load += (target_load - state.load) * load_blend;
            let tire_load = if is_driving_contact(contact.normal, root_up) {
                state.load
            } else {
                // A sidewall impact is a rigid tire/chassis collision, not a
                // driven rolling contact. Do not inject engine or lateral slip
                // force while the wheel is nearly perpendicular to the ground.
                0.0
            };
            state.contact_point = contact.point;
            state.contact_normal = contact.normal;
            state.contact_normal_speed = contact.normal_speed;
            if contact.normal.dot(root_up) < 0.72 {
                vehicle.surface = Surface::Rock;
            }

            let (wheel_forward, wheel_right) =
                tire_basis(root_rotation, state.steer, contact.normal);
            // The prismatic joint constrains the wheel carrier's orientation.
            // Use the sprung-mass mount as the tire-force point and evaluate
            // slip at that same point. Applying a second torque at the ground
            // contact would fight the joint and inject energy into pitch/yaw;
            // the contact-patch torque is already represented by wheel spin.
            let contact_velocity = mount_velocity;
            let wheel_forward_speed = contact_velocity.dot(wheel_forward);
            let lateral_speed = contact_velocity.dot(wheel_right);
            let rolling_speed = omega * wheel_radius;
            let lateral_grip = if handbrake && definition.wheel_driven(index) {
                0.32
            } else {
                1.0
            };
            let driven = definition.wheel_driven(index);
            let torque_direction = if vehicle.reverse { -1.0 } else { 1.0 };
            let torque_curve = 1.0 - 0.42 * (rolling_speed.abs() / 48.0).clamp(0.0, 1.0);
            let drive_torque = if driven && vehicle.throttle > 0.0 {
                definition.engine_torque * vehicle.throttle * torque_curve * torque_direction
            } else {
                0.0
            };
            let brake_torque =
                vehicle.brake * 1250.0 + if handbrake && driven { 1900.0 } else { 0.0 };

            omega = integrate_wheel_spin(
                omega,
                wheel_forward_speed,
                lateral_speed,
                wheel_radius,
                tire_friction,
                tire_load,
                lateral_grip,
                drive_torque,
                dt,
            );
            if brake_torque > 0.0 {
                let brake_delta = brake_torque * dt / WHEEL_INERTIA;
                if omega.abs() <= brake_delta {
                    omega = 0.0;
                } else {
                    omega -= omega.signum() * brake_delta;
                }
            } else if vehicle.throttle == 0.0 {
                omega *= (1.0 - dt * definition.wheel_spin_damping).max(0.0);
            }
            omega = omega.clamp(-150.0, 150.0);

            // Use the solved speed for this tick's force as well. Applying the
            // old slip force while integrating a new speed would reintroduce a
            // one-tick feedback delay into the suspension.
            let slip_forces = tire_slip_forces(
                omega,
                wheel_forward_speed,
                lateral_speed,
                wheel_radius,
                tire_friction,
                tire_load,
                lateral_grip,
            );
            let tire_force =
                wheel_forward * slip_forces.longitudinal + wheel_right * slip_forces.lateral;
            if tire_load > 0.0 {
                // Keep the force and slip velocity in one consistent frame.
                chassis_forces.apply_force_at_point(tire_force, mount);
                chassis_forces.apply_force_at_point(
                    rolling_resistance_force(
                        wheel_forward,
                        wheel_forward_speed,
                        tire_load,
                        definition.rolling_resistance,
                    ),
                    mount,
                );
            }

            // Contact normal speed is negative while approaching. Unlike the
            // old vertical-only test, this also detects sideways tire impacts.
            let impact_speed = (-contact.normal_speed).max(0.0);
            if impact_speed > 5.0 && vehicle.impact_cooldown <= 0.0 {
                let local_point = root_rotation.inverse() * (contact.point - root_position);
                let local_direction = root_rotation.inverse() * (-contact.normal);
                vehicle.impact = Some(Impact {
                    local_point,
                    local_direction,
                    strength: ((impact_speed - 4.0) * 0.018).clamp(0.015, 0.16),
                });
                vehicle.impact_cooldown = 0.22;
            }
        } else {
            state.load = 0.0;
            if vehicle.throttle == 0.0 {
                omega *= (1.0 - dt * definition.wheel_spin_damping).max(0.0);
            }
        }

        state.omega = omega.clamp(-150.0, 150.0);
        state.angle += state.omega * dt;
        vehicle.wheels[index] = state;
    }

    // The following physics step refreshes contacts with the wrapped bodies.
    // Clear the flag only after every wheel has had a chance to skip the old
    // manifolds; clearing it per wheel would make later wheels unsafe.
    for (_, _, mut vehicle) in &mut vehicles {
        vehicle.contacts_stale = false;
    }
}

fn effective_tire_friction(
    definition: &VehicleDefinition,
    map: &crate::content::MapDefinition,
) -> f32 {
    definition.tire_friction * map.surface.grip_multiplier
}

pub fn apply_impact_requests(
    mut vehicles: Query<(Entity, &mut Vehicle, &Position, &Rotation)>,
    mut bodies: Query<(&mut DeformableBody, &DeformableVehiclePart)>,
) {
    let mut requests = Vec::new();
    for (entity, mut vehicle, position, rotation) in &mut vehicles {
        if let Some(impact) = vehicle.impact.take() {
            let root = Transform::from_translation(position.0).with_rotation(rotation.0);
            requests.push((entity, impact, root));
        }
    }

    for (vehicle, impact, root) in requests {
        for (mut body, part) in &mut bodies {
            if part.vehicle == vehicle {
                body.impact(impact, &root);
            }
        }
    }
}

pub fn recover_vehicle(
    mut keyboard: ResMut<GameInput>,
    mut query: Query<
        (
            Entity,
            &mut Vehicle,
            &mut Position,
            &mut Rotation,
            &mut LinearVelocity,
            &mut AngularVelocity,
        ),
        With<Vehicle>,
    >,
    mut bodies: Query<(&mut DeformableBody, &DeformableVehiclePart)>,
) {
    if !keyboard.consume_just_pressed(KeyCode::KeyR) {
        return;
    }
    for (entity, mut vehicle, mut position, mut rotation, mut linear, mut angular) in &mut query {
        // Use the current horizontal heading, with no roll or pitch.
        let heading = rotation.0 * Vec3::NEG_Z;
        rotation.0 = Quat::from_rotation_y((-heading.x).atan2(-heading.z));
        linear.0 = Vec3::ZERO;
        angular.0 = Vec3::ZERO;
        position.0.y += 0.65;
        vehicle.impact = None;
        vehicle.wheel_reset_pending = true;
        let root = Transform::from_translation(position.0).with_rotation(rotation.0);
        for (mut body, part) in &mut bodies {
            if part.vehicle == entity {
                body.reset(&root, Vec3::ZERO, Vec3::ZERO, position.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vehicle_definition() -> VehicleDefinition {
        crate::content::ContentCatalog::load_from(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/content"),
        )
        .expect("base vehicle content should load")
        .default_content()
        .vehicle
    }

    #[test]
    fn suspension_limits_match_the_prismatic_joint_travel() {
        let definition = vehicle_definition();
        assert!(
            (definition.minimum_suspension_length()
                - (definition.suspension_rest_length - definition.suspension_travel))
                .abs()
                < 0.0001
        );
        assert!(
            (definition.maximum_suspension_length()
                - (definition.suspension_rest_length + definition.suspension_travel))
                .abs()
                < 0.0001
        );
        assert!(definition.minimum_suspension_length() > 0.0);
    }

    #[test]
    fn suspension_length_is_measured_on_a_sideways_chassis_axis() {
        let definition = vehicle_definition();
        let rotation = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let root = Vec3::new(2.0, 3.0, -4.0);
        let mount = definition.wheel_mounts()[0];
        let center = root + rotation * (mount - Vec3::Y * 0.61);
        let measured = suspension_length_along_axis(&definition, 0, root, rotation, center);
        assert!((measured - 0.61).abs() < 0.0001);
    }

    #[test]
    fn sidewall_contacts_are_not_driven_rolling_contacts() {
        assert!(is_driving_contact(Vec3::Y, Vec3::Y));
        assert!(!is_driving_contact(Vec3::X, Vec3::Y));
        assert!(!is_driving_contact(Vec3::NEG_Y, Vec3::Y));
    }

    #[test]
    fn suspension_normal_load_uses_compression_and_damping() {
        let definition = vehicle_definition();
        let loaded = suspension_normal_load(&definition, 0.10, 0.0);
        assert!((loaded - definition.spring_rate * 0.10).abs() < 0.001);
        assert!(suspension_normal_load(&definition, 0.10, -1.0) > loaded);
        assert_eq!(suspension_normal_load(&definition, 0.0, 2.0), 0.0);
    }

    #[test]
    fn tire_basis_is_tangent_to_the_contact_surface() {
        let normal = Vec3::new(0.2, 0.9, 0.3).normalize();
        let (forward, right) = tire_basis(Quat::from_rotation_x(0.35), 0.2, normal);
        assert!(forward.dot(normal).abs() < 0.0001);
        assert!(right.dot(normal).abs() < 0.0001);
        assert!(forward.dot(right).abs() < 0.0001);
        assert!((forward.length() - 1.0).abs() < 0.0001);
        assert!((right.length() - 1.0).abs() < 0.0001);
    }

    #[test]
    fn implicit_wheel_spin_satisfies_the_implicit_equation() {
        let dt = 1.0 / FIXED_HZ as f32;
        for (omega, forward_speed, drive) in [
            (30.0, 10.0, 0.0),
            (-30.0, -10.0, -1200.0),
            (80.0, 35.0, 1200.0),
        ] {
            let next = integrate_wheel_spin(
                omega,
                forward_speed,
                0.0,
                0.43,
                1.728,
                5_000.0,
                1.0,
                drive,
                dt,
            );
            assert!(next.is_finite());
            let forces = tire_slip_forces(next, forward_speed, 0.0, 0.43, 1.728, 5_000.0, 1.0);
            let residual = next - omega - (drive - forces.longitudinal * 0.43) * dt / WHEEL_INERTIA;
            assert!(residual.abs() < 0.001, "residual was {residual}");
            assert!(forces.longitudinal.abs() <= 1.728 * 5_000.0 + 0.001);
        }
    }

    #[test]
    fn implicit_wheel_spin_does_not_grow_without_drive() {
        let dt = 1.0 / FIXED_HZ as f32;
        let mut omega = 30.0;
        for _ in 0..240 {
            omega = integrate_wheel_spin(omega, 10.0, 0.0, 0.43, 1.728, 5_000.0, 1.0, 0.0, dt);
            assert!(omega.is_finite());
            assert!(omega.abs() <= 30.0 + 0.001);
        }
        assert!((omega * 0.43 - 10.0).abs() < 0.1);
    }

    #[test]
    fn rolling_resistance_opposes_both_directions_without_speed_growth() {
        let forward = Vec3::NEG_Z;
        for speed in [10.0, 40.0, -10.0] {
            let velocity = forward * speed;
            let force = rolling_resistance_force(forward, speed, 1_000.0, 0.012);
            assert!(force.dot(velocity) < 0.0);
            assert!((force.length() - 12.0).abs() < 0.0001);
        }
        assert_eq!(
            rolling_resistance_force(forward, 0.0, 1_000.0, 0.012),
            Vec3::ZERO
        );
    }

    #[test]
    fn aerodynamic_drag_is_opposing_and_quadratic() {
        let velocity = Vec3::new(3.0, 4.0, 0.0);
        let force = aerodynamic_drag_force(velocity, 2.0);
        assert!(force.dot(velocity) < 0.0);
        assert!((force.length() - 50.0).abs() < 0.0001);
        let doubled = aerodynamic_drag_force(velocity * 2.0, 2.0);
        assert!((doubled.length() - 200.0).abs() < 0.0001);
        assert_eq!(aerodynamic_drag_force(Vec3::ZERO, 2.0), Vec3::ZERO);
    }

    #[test]
    fn model_colliders_include_planar_meshes() {
        let box_mesh = crate::graphics::box_mesh(Vec3::new(1.4, 0.08, 1.27));
        assert!(collider_from_mesh(&box_mesh).is_some());
        let planar = Plane3d::default().mesh().size(1.0, 1.0).build();
        assert!(collider_from_mesh(&planar).is_some());
    }

    #[test]
    fn blender_physics_extras_are_decoded() {
        assert_eq!(
            metadata_flag(r#"{"racetral_collision":false}"#, "collision"),
            Some(false)
        );
        assert_eq!(
            metadata_flag(r#"{"soft_body":true}"#, "soft_body"),
            Some(true)
        );
        assert_eq!(
            metadata_flag(r#"{"asset_type":"fixture"}"#, "collision"),
            None
        );
    }

    #[test]
    fn asphalt_map_increases_tire_grip_without_changing_the_vehicle() {
        let catalog = crate::content::ContentCatalog::load().unwrap();
        let definition = catalog.vehicle("dune_rattler").unwrap();
        let dirt = catalog.map("red_dunes").unwrap();
        let asphalt = catalog.map("grid_map").unwrap();
        assert_eq!(
            effective_tire_friction(definition, dirt),
            definition.tire_friction
        );
        assert!(
            effective_tire_friction(definition, asphalt)
                > effective_tire_friction(definition, dirt)
        );
    }

    #[test]
    fn model_mesh_builder_creates_a_particle_mesh() {
        let mesh = crate::graphics::box_mesh(Vec3::ONE);
        let body = DeformableBody::new(&mesh, Affine3A::IDENTITY)
            .expect("box should have a soft-body representation");
        assert!(!body.rest_positions.is_empty());
        assert!(!body.springs.is_empty());
    }
}
