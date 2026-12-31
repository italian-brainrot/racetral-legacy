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
    softbody::vehicle_query_filter,
};

pub use crate::softbody::{DeformableBody, DeformableVehiclePart, Impact};

pub const FIXED_HZ: f64 = 120.0;
const GRAVITY: f32 = 9.81;
const WHEEL_INERTIA: f32 = 3.8;
/// A ray-cast margin for triangle edges; never extra suspension travel.
const SUSPENSION_RAY_MARGIN: f32 = 0.02;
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
}

impl Vehicle {
    fn new(definition: VehicleDefinition) -> Self {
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
}

#[derive(Clone, Copy, Debug)]
struct SuspensionSample {
    length: f32,
    compression: f32,
    compression_velocity: f32,
    normal_force: f32,
}

/// Convert a ray hit into a suspension sample. A ray beyond the wheel's
/// actual reach is not a contact: the extra ray length must not turn a falling
/// chassis into a damped glider.
fn sample_suspension(
    definition: &VehicleDefinition,
    hit_distance: f32,
    mount_velocity: Vec3,
    ray_direction: Vec3,
    normal: Vec3,
) -> Option<SuspensionSample> {
    let max_length = definition.suspension_rest_length + definition.suspension_travel;
    let max_hit_distance = max_length + definition.wheel_radius;
    let ray_normal = normal.dot(ray_direction);
    if !hit_distance.is_finite()
        || hit_distance < 0.0
        || hit_distance > max_hit_distance
        || ray_normal >= -0.001
    {
        return None;
    }

    let length = (hit_distance - definition.wheel_radius).clamp(0.12, max_length);
    let compression =
        (definition.suspension_rest_length - length).clamp(0.0, definition.suspension_travel);
    // For a static surface, the intersection point moves tangent to the
    // surface. Projecting mount velocity onto the normal and ray gives the
    // rate of suspension compression, including the terrain moving beneath
    // the wheel. On a descending slope this can be extension even while the
    // chassis itself is falling; treating -mount_velocity.y as compression
    // would then apply a phantom upward damper force.
    let compression_velocity = (mount_velocity.dot(normal) / ray_normal)
        .clamp(-MAX_SUSPENSION_VELOCITY, MAX_SUSPENSION_VELOCITY);
    let normal_force =
        (definition.spring_rate * compression + definition.damper * compression_velocity).max(0.0);

    Some(SuspensionSample {
        length,
        compression,
        compression_velocity,
        normal_force,
    })
}

fn release_wheel(wheel: &mut WheelState, definition: &VehicleDefinition, dt: f32) {
    wheel.contact = false;
    wheel.load = 0.0;
    wheel.compression = 0.0;
    wheel.suspension_length = definition.suspension_rest_length + definition.suspension_travel;
    wheel.angle += wheel.omega * dt;
    wheel.omega *= (1.0 - dt * 0.35).max(0.0);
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Dirt,
    Asphalt,
    Rock,
}

#[derive(Component)]
pub struct WheelVisual {
    pub vehicle: Entity,
    pub index: usize,
    pub mount: Vec3,
    pub scale: Vec3,
}

/// Marks the root of a glTF body scene.  Only descendants of this root are
/// candidates for soft-body deformation.
#[derive(Component)]
pub(crate) struct VehicleBody;

/// Marks a separately instanced fixture scene.  Fixtures are rigid, but their
/// meshes still contribute to the vehicle's generated compound collider.
#[derive(Component)]
pub(crate) struct VehicleFixture;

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
pub(crate) struct VehiclePaint {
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
            // Preserve the authored mass, but derive inertia and center of
            // mass from the generated compound shape as colliders arrive.
            GravityScale(0.0),
            LinearDamping(0.025),
            AngularDamping(0.12),
            MaxLinearSpeed(90.0),
            MaxAngularSpeed(18.0),
            Transform::from_translation(spawn_position),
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
        paint,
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

    let wheel_scale = Vec3::new(
        definition.wheel_width / definition.wheel_model_width,
        definition.wheel_radius / definition.wheel_model_radius,
        definition.wheel_radius / definition.wheel_model_radius,
    );
    let mounts = definition.wheel_mounts();
    let wheel_scene = scene_handle(asset_server, &definition.wheel_model);
    commands.entity(root).with_children(|parent| {
        for (index, mount) in mounts.into_iter().enumerate() {
            parent
                .spawn((
                    WheelVisual {
                        vehicle: root,
                        index,
                        mount,
                        scale: wheel_scale,
                    },
                    Transform::from_translation(
                        mount - Vec3::Y * definition.suspension_rest_length,
                    )
                    .with_scale(wheel_scale),
                    GlobalTransform::default(),
                    Visibility::Visible,
                    InheritedVisibility::default(),
                    Name::new(format!("Wheel {}", index + 1)),
                ))
                .with_children(|wheel| {
                    wheel.spawn((
                        WorldAssetRoot(wheel_scene.clone()),
                        Name::new("Shared off-road wheel"),
                    ));
                });
        }
    });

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

/// Apply driver input and the complete suspension/tire force model once per
/// fixed physics tick. Avian remains responsible for integration and contacts.
pub fn vehicle_physics(
    mut vehicles: Query<(Entity, Forces, &mut Vehicle)>,
    spatial_query: SpatialQuery,
    children: Query<&Children>,
    colliders: Query<(Entity, &ColliderOf)>,
    keyboard: Res<GameInput>,
    time: Res<Time<Fixed>>,
    content: Res<Content>,
) {
    let dt = time.delta_secs().clamp(0.001, 0.05);
    let throttle_axis = keyboard.throttle_axis();
    let steer_axis = keyboard.steering_axis();
    let brake_axis = keyboard.brake_axis();
    let forward_key = throttle_axis > 0.0;
    let back_key = throttle_axis < 0.0;
    let handbrake = keyboard.handbrake_active();

    for (entity, mut forces, mut vehicle) in &mut vehicles {
        let definition = vehicle.definition.clone();
        let tire_friction = effective_tire_friction(&definition, &content.map);
        let position = forces.position();
        let rotation = forces.rotation();
        let linear_velocity = forces.linear_velocity();
        let up = rotation * Vec3::Y;
        let down = -up;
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
        let steer_direction = steer_axis;
        let speed_steering =
            definition.steering_angle * (1.0 - 0.48 * (forward_speed.abs() / 38.0).clamp(0.0, 1.0));
        let target_steering = steer_direction * speed_steering;
        vehicle.steering += (target_steering - vehicle.steering) * (dt * 8.0).min(1.0);

        forces.apply_linear_acceleration(Vec3::NEG_Y * GRAVITY);
        // Quadratic air drag limits high-speed running without sacrificing
        // low-speed acceleration or directly setting the chassis velocity.
        if definition.aerodynamic_drag > 0.0 {
            forces.apply_force(aerodynamic_drag_force(
                linear_velocity,
                definition.aerodynamic_drag,
            ));
        }
        let filter = vehicle_query_filter(entity, &children, &colliders);
        let mut strongest_impact = 0.0_f32;
        let mut strongest_impact_point = position;
        let mut wheels = std::mem::take(&mut vehicle.wheels);

        for (index, mount_local) in definition.wheel_mounts().into_iter().enumerate() {
            let mount = position + rotation * mount_local;
            let direction = down.normalize_or(Vec3::NEG_Y);
            let ray_direction = Dir3::new(direction).unwrap_or(Dir3::NEG_Y);
            let max_distance = definition.suspension_rest_length
                + definition.suspension_travel
                + definition.wheel_radius
                + SUSPENSION_RAY_MARGIN;
            let hit = spatial_query.cast_ray(mount, ray_direction, max_distance, false, &filter);
            let wheel = &mut wheels[index];
            wheel.steer = if index < 2 { vehicle.steering } else { 0.0 };

            let Some(hit) = hit else {
                release_wheel(wheel, &definition, dt);
                continue;
            };
            let normal = hit.normal.normalize_or(Vec3::Y);
            if normal.dot(up) < 0.15 {
                release_wheel(wheel, &definition, dt);
                continue;
            }
            if normal.dot(up) < 0.72 {
                vehicle.surface = Surface::Rock;
            }

            let mount_velocity = forces.velocity_at_point(mount);
            let Some(sample) =
                sample_suspension(&definition, hit.distance, mount_velocity, direction, normal)
            else {
                release_wheel(wheel, &definition, dt);
                continue;
            };
            let contact_point = mount + direction * hit.distance;
            let suspension_length = sample.length;
            let compression = sample.compression;
            let compression_velocity = sample.compression_velocity;
            let normal_force = sample.normal_force;
            wheel.contact = true;
            wheel.suspension_length = suspension_length;
            wheel.compression = compression;
            wheel.load = normal_force;
            if normal_force > 0.0 {
                forces.apply_force_at_point(up * normal_force, mount);
            }

            let (wheel_forward, wheel_right) = tire_basis(rotation, wheel.steer, normal);
            let contact_velocity = forces.velocity_at_point(contact_point);
            let wheel_forward_speed = contact_velocity.dot(wheel_forward);
            let lateral_speed = contact_velocity.dot(wheel_right);
            let rolling_speed = wheel.omega * definition.wheel_radius;
            let slip_ratio = (rolling_speed - wheel_forward_speed)
                / (2.0 + wheel_forward_speed.abs() * 0.12).max(2.0);
            let mut longitudinal =
                (slip_ratio * 10.0).clamp(-1.0, 1.0) * tire_friction * normal_force;
            let lateral_grip = if handbrake && index >= 2 { 0.32 } else { 1.0 };
            let mut lateral = (-lateral_speed / (2.0 + wheel_forward_speed.abs() * 0.10))
                .clamp(-1.0, 1.0)
                * 7.0
                * tire_friction
                * normal_force
                * lateral_grip;
            // Friction circle: combining full longitudinal and lateral slip
            // cannot exceed the tire's available grip.
            let max_grip = tire_friction * normal_force;
            let combined = (longitudinal * longitudinal + lateral * lateral).sqrt();
            if combined > max_grip && combined > 0.001 {
                let scale = max_grip / combined;
                longitudinal *= scale;
                lateral *= scale;
            }
            let tire_force = wheel_forward * longitudinal + wheel_right * lateral;
            if normal_force > 0.0 {
                forces.apply_force_at_point(tire_force, contact_point);
                // Rolling resistance is a force proportional to tire load,
                // not a power-like term proportional to vehicle speed. Keeping
                // it load-based lets the engine, rather than an ever-growing
                // resistance force, determine the car's high-speed limit.
                forces.apply_force_at_point(
                    rolling_resistance_force(
                        wheel_forward,
                        wheel_forward_speed,
                        normal_force,
                        definition.rolling_resistance,
                    ),
                    contact_point,
                );
            }

            let driven = index >= 2;
            let torque_direction = if vehicle.reverse { -1.0 } else { 1.0 };
            let torque_curve = 1.0 - 0.42 * (rolling_speed.abs() / 48.0).clamp(0.0, 1.0);
            let drive_torque = if driven && vehicle.throttle > 0.0 {
                definition.engine_torque * vehicle.throttle * torque_curve * torque_direction
            } else {
                0.0
            };
            let brake_torque =
                vehicle.brake * 1250.0 + if handbrake && driven { 1900.0 } else { 0.0 };
            let mut omega = wheel.omega
                + (drive_torque - longitudinal * definition.wheel_radius) * dt / WHEEL_INERTIA;
            if brake_torque > 0.0 {
                let brake_delta = brake_torque * dt / WHEEL_INERTIA;
                if omega.abs() <= brake_delta {
                    omega = 0.0;
                } else {
                    omega -= omega.signum() * brake_delta;
                }
            } else if vehicle.throttle == 0.0 {
                omega *= (1.0 - dt * 1.8).max(0.0);
            }
            wheel.omega = omega.clamp(-150.0, 150.0);
            wheel.angle += wheel.omega * dt;

            let impact_speed = compression_velocity.max(-linear_velocity.y);
            if impact_speed > strongest_impact {
                strongest_impact = impact_speed;
                strongest_impact_point = contact_point;
            }
        }

        vehicle.wheels = wheels;
        if strongest_impact > 5.0 && vehicle.impact_cooldown <= 0.0 {
            let local_point = rotation.inverse() * (strongest_impact_point - position);
            let local_direction = rotation.inverse() * (-linear_velocity.normalize_or(Vec3::Y));
            vehicle.impact = Some(Impact {
                local_point,
                local_direction,
                strength: ((strongest_impact - 4.0) * 0.018).clamp(0.015, 0.16),
            });
            vehicle.impact_cooldown = 0.22;
        }
    }
}

fn effective_tire_friction(
    definition: &VehicleDefinition,
    map: &crate::content::MapDefinition,
) -> f32 {
    definition.tire_friction * map.surface.grip_multiplier
}

pub fn update_wheel_visuals(
    vehicles: Query<&Vehicle>,
    mut wheels: Query<(&WheelVisual, &mut Transform)>,
) {
    for (wheel_visual, mut transform) in &mut wheels {
        let Ok(vehicle) = vehicles.get(wheel_visual.vehicle) else {
            continue;
        };
        let state = vehicle.wheels[wheel_visual.index];
        transform.translation =
            wheel_visual.mount - Vec3::Y * state.suspension_length.clamp(0.12, 2.0);
        transform.rotation =
            Quat::from_rotation_y(state.steer) * Quat::from_rotation_x(-state.angle);
        transform.scale = wheel_visual.scale;
    }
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

    fn grounded_sample(
        definition: &VehicleDefinition,
        hit_distance: f32,
        mount_velocity: Vec3,
        normal: Vec3,
    ) -> SuspensionSample {
        sample_suspension(
            definition,
            hit_distance,
            mount_velocity,
            Vec3::NEG_Y,
            normal,
        )
        .expect("test ray should be within wheel reach")
    }

    #[test]
    fn suspension_rejects_ground_beyond_wheel_reach() {
        let definition = vehicle_definition();
        let beyond_reach = definition.suspension_rest_length
            + definition.suspension_travel
            + definition.wheel_radius
            + 0.01;
        assert!(
            sample_suspension(
                &definition,
                beyond_reach,
                Vec3::NEG_Y * 5.0,
                Vec3::NEG_Y,
                Vec3::Y,
            )
            .is_none()
        );
    }

    #[test]
    fn suspension_extension_does_not_create_upward_damper_force() {
        let definition = vehicle_definition();
        let fully_extended_hit = definition.suspension_rest_length
            + definition.suspension_travel
            + definition.wheel_radius;
        let sample = grounded_sample(&definition, fully_extended_hit, Vec3::Y * 2.0, Vec3::Y);
        assert!(sample.compression_velocity < 0.0);
        assert_eq!(sample.normal_force, 0.0);
    }

    #[test]
    fn landing_on_flat_ground_uses_compression_for_damping() {
        let definition = vehicle_definition();
        let compressed_hit = definition.wheel_radius + definition.suspension_rest_length - 0.10;
        let sample = grounded_sample(&definition, compressed_hit, Vec3::NEG_Y * 5.0, Vec3::Y);
        assert!(sample.compression_velocity > 0.0);
        assert!(sample.normal_force > definition.spring_rate * 0.10);
    }

    #[test]
    fn descending_terrain_can_extend_a_falling_suspension() {
        let definition = vehicle_definition();
        let fully_extended_hit = definition.suspension_rest_length
            + definition.suspension_travel
            + definition.wheel_radius;
        // Height increases with +Z, so driving towards -Z is downhill.
        let normal = Vec3::new(0.0, 1.0, -0.2).normalize();
        let sample = grounded_sample(
            &definition,
            fully_extended_hit,
            Vec3::new(0.0, -1.0, -10.0),
            normal,
        );
        assert!(sample.compression_velocity < 0.0);
        assert_eq!(sample.normal_force, 0.0);
    }

    #[test]
    fn ascending_terrain_compresses_a_falling_suspension() {
        let definition = vehicle_definition();
        let fully_extended_hit = definition.suspension_rest_length
            + definition.suspension_travel
            + definition.wheel_radius;
        // Height decreases with +Z, so driving towards -Z is uphill.
        let normal = Vec3::new(0.0, 1.0, 0.2).normalize();
        let sample = grounded_sample(
            &definition,
            fully_extended_hit,
            Vec3::new(0.0, -1.0, -10.0),
            normal,
        );
        assert!(sample.compression_velocity > 0.0);
        assert!(sample.normal_force > 0.0);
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
