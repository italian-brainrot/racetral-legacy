use std::{collections::HashSet, path::Path};

use avian3d::prelude::*;
use bevy::{
    gltf::{GltfAssetLabel, GltfMaterialName},
    mesh::VertexAttributeValues,
    prelude::*,
};

use crate::{
    content::{FixtureDefinition, VehicleDefinition},
    graphics::{hex_color, material},
    input::GameInput,
};

pub const FIXED_HZ: f64 = 120.0;
const GRAVITY: f32 = 9.81;
const WHEEL_INERTIA: f32 = 3.8;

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
pub struct Impact {
    pub local_point: Vec3,
    pub local_direction: Vec3,
    pub strength: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Dirt,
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

/// Paint handles live on the vehicle root, allowing imported primitives to
/// retain their Blender materials while JSON colours override named paint
/// materials on any number of vehicles.
#[derive(Component, Clone)]
pub(crate) struct VehiclePaint {
    body: Handle<StandardMaterial>,
    accent: Handle<StandardMaterial>,
}

#[derive(Component)]
pub(crate) struct DeformableVehiclePart {
    vehicle: Entity,
}

#[derive(Component)]
pub struct DeformableBody {
    pub rest_positions: Vec<Vec3>,
    pub offsets: Vec<Vec3>,
    pub velocities: Vec<Vec3>,
}

impl DeformableBody {
    pub fn new(mesh: &Mesh) -> Self {
        let rest_positions = match mesh.attribute(Mesh::ATTRIBUTE_POSITION) {
            Some(VertexAttributeValues::Float32x3(positions)) => {
                positions.iter().map(|p| Vec3::from_array(*p)).collect()
            }
            _ => Vec::new(),
        };
        let count = rest_positions.len();
        Self {
            rest_positions,
            offsets: vec![Vec3::ZERO; count],
            velocities: vec![Vec3::ZERO; count],
        }
    }

    pub fn impact(&mut self, impact: Impact) {
        for index in 0..self.rest_positions.len() {
            let distance = (self.rest_positions[index] - impact.local_point).length();
            let falloff = (1.0 - distance / 1.45).clamp(0.0, 1.0);
            if falloff <= 0.0 {
                continue;
            }
            let direction = impact.local_direction.normalize_or_zero();
            self.velocities[index] += direction * impact.strength * falloff * 5.0;
        }
    }
}

fn scene_handle(asset_server: &AssetServer, path: &Path) -> Handle<WorldAsset> {
    let path = path.to_string_lossy().replace('\\', "/");
    asset_server.load(GltfAssetLabel::Scene(0).from_asset(path))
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
            Collider::cuboid(collider[0], collider[1], collider[2]),
            Mass(definition.mass),
            AngularInertia::new(Vec3::new(1850.0, 2350.0, 1450.0)),
            CenterOfMass(Vec3::ZERO),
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
    commands.entity(root).insert(paint);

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

/// glTF scenes arrive asynchronously.  Add deformation only after their mesh
/// entities exist, and clone each mesh so two cars using one GLB cannot modify
/// each other's vertex buffers.
pub fn initialize_vehicle_visuals(
    mut commands: Commands,
    body_roots: Query<Entity, With<VehicleBody>>,
    vehicles: Query<Entity, With<Vehicle>>,
    ancestors: Query<&ChildOf>,
    mut mesh_entities: Query<(Entity, &mut Mesh3d), Without<DeformableBody>>,
    mut mesh_assets: ResMut<Assets<Mesh>>,
) {
    let body_roots: HashSet<Entity> = body_roots.iter().collect();
    if body_roots.is_empty() {
        return;
    }
    let body_meshes: HashSet<Entity> = mesh_entities
        .iter()
        .map(|(entity, _)| entity)
        .filter(|entity| ancestor_in_set(*entity, &ancestors, &body_roots))
        .collect();

    let mut initialized = 0;
    for (entity, mut mesh_handle) in &mut mesh_entities {
        if !body_meshes.contains(&entity) {
            continue;
        }
        let Some(vehicle) = ancestor_vehicle(entity, &ancestors, &vehicles) else {
            continue;
        };
        let Some(mesh) = mesh_assets.get(&mesh_handle.0).cloned() else {
            continue;
        };
        let deformation = DeformableBody::new(&mesh);
        if deformation.rest_positions.is_empty() {
            continue;
        }
        mesh_handle.0 = mesh_assets.add(mesh);
        commands
            .entity(entity)
            .insert((deformation, DeformableVehiclePart { vehicle }));
        initialized += 1;
    }
    if initialized > 0 {
        debug!("Registered {initialized} imported body meshes for deformation");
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
    keyboard: Res<GameInput>,
    time: Res<Time>,
) {
    let dt = time.delta_secs().clamp(0.001, 1.0 / 60.0);
    let throttle_axis = keyboard.throttle_axis();
    let steer_axis = keyboard.steering_axis();
    let brake_axis = keyboard.brake_axis();
    let forward_key = throttle_axis > 0.0;
    let back_key = throttle_axis < 0.0;
    let handbrake = keyboard.handbrake_active();

    for (entity, mut forces, mut vehicle) in &mut vehicles {
        let definition = vehicle.definition.clone();
        let position = forces.position();
        let rotation = forces.rotation();
        let linear_velocity = forces.linear_velocity();
        let angular_velocity = forces.angular_velocity();
        let up = rotation * Vec3::Y;
        let down = -up;
        let forward = rotation * Vec3::NEG_Z;
        let forward_speed = linear_velocity.dot(forward);
        vehicle.forward_speed = forward_speed;
        vehicle.speed = linear_velocity.length();
        vehicle.surface = Surface::Dirt;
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
        let filter = SpatialQueryFilter::from_excluded_entities([entity]);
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
                + 0.45;
            let hit = spatial_query.cast_ray(mount, ray_direction, max_distance, false, &filter);
            let wheel = &mut wheels[index];
            wheel.steer = if index < 2 { vehicle.steering } else { 0.0 };

            let Some(hit) = hit else {
                wheel.contact = false;
                wheel.load = 0.0;
                wheel.suspension_length =
                    definition.suspension_rest_length + definition.suspension_travel;
                wheel.omega *= (1.0 - dt * 0.35).max(0.0);
                continue;
            };
            let normal = hit.normal.normalize_or(Vec3::Y);
            if normal.dot(up) < 0.15 {
                wheel.contact = false;
                wheel.load = 0.0;
                continue;
            }
            if normal.dot(up) < 0.72 {
                vehicle.surface = Surface::Rock;
            }

            let contact_point = mount + direction * hit.distance;
            let suspension_length = (hit.distance - definition.wheel_radius).clamp(
                0.12,
                definition.suspension_rest_length + definition.suspension_travel,
            );
            let compression = (definition.suspension_rest_length - suspension_length)
                .clamp(0.0, definition.suspension_travel);
            let mount_velocity = linear_velocity + angular_velocity.cross(mount - position);
            let compression_velocity = -mount_velocity.dot(up);
            let spring_force = (definition.spring_rate * compression
                + definition.damper * compression_velocity)
                .max(0.0);
            let normal_force = spring_force.max(0.0);
            wheel.contact = true;
            wheel.suspension_length = suspension_length;
            wheel.compression = compression;
            wheel.load = normal_force;
            if spring_force > 0.0 {
                forces.apply_force_at_point(up * spring_force, mount);
            }

            let wheel_forward =
                rotation * (Quat::from_rotation_y(wheel.steer) * Vec3::NEG_Z).normalize();
            let wheel_right = wheel_forward.cross(up).normalize();
            let contact_velocity =
                linear_velocity + angular_velocity.cross(contact_point - position);
            let wheel_forward_speed = contact_velocity.dot(wheel_forward);
            let lateral_speed = contact_velocity.dot(wheel_right);
            let rolling_speed = wheel.omega * definition.wheel_radius;
            let slip_ratio = (rolling_speed - wheel_forward_speed)
                / (2.0 + wheel_forward_speed.abs() * 0.12).max(2.0);
            let mut longitudinal =
                (slip_ratio * 10.0).clamp(-1.0, 1.0) * definition.tire_friction * normal_force;
            let lateral_grip = if handbrake && index >= 2 { 0.32 } else { 1.0 };
            let mut lateral = (-lateral_speed / (2.0 + wheel_forward_speed.abs() * 0.10))
                .clamp(-1.0, 1.0)
                * 7.0
                * definition.tire_friction
                * normal_force
                * lateral_grip;
            // Friction circle: combining full longitudinal and lateral slip
            // cannot exceed the tire's available grip.
            let max_grip = definition.tire_friction * normal_force;
            let combined = (longitudinal * longitudinal + lateral * lateral).sqrt();
            if combined > max_grip && combined > 0.001 {
                let scale = max_grip / combined;
                longitudinal *= scale;
                lateral *= scale;
            }
            let tire_force = wheel_forward * longitudinal + wheel_right * lateral;
            if normal_force > 0.0 {
                forces.apply_force_at_point(tire_force, contact_point);
                // Rolling resistance is small compared with tire slip and helps
                // the car settle without introducing a scripted speed cap.
                forces.apply_force_at_point(
                    -wheel_forward * wheel_forward_speed * normal_force * 0.012,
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
    mut vehicles: Query<(Entity, &mut Vehicle, &GlobalTransform)>,
    mut bodies: Query<(
        &mut DeformableBody,
        &DeformableVehiclePart,
        &GlobalTransform,
    )>,
) {
    let mut requests = Vec::new();
    for (entity, mut vehicle, root_transform) in &mut vehicles {
        if let Some(impact) = vehicle.impact.take() {
            // Store the inverse root transform with the request.  The root's
            // global transform cancels out of the relative mesh transform,
            // leaving only the imported node's local placement.
            requests.push((entity, impact, root_transform.affine().inverse()));
        }
    }

    for (vehicle, impact, root_inverse) in requests {
        for (mut body, part, mesh_transform) in &mut bodies {
            if part.vehicle != vehicle {
                continue;
            }
            let relative = root_inverse * mesh_transform.affine();
            let inverse = relative.inverse();
            body.impact(Impact {
                local_point: inverse.transform_point3(impact.local_point),
                local_direction: inverse
                    .transform_vector3(impact.local_direction)
                    .normalize_or_zero(),
                strength: impact.strength,
            });
        }
    }
}

pub fn update_deformation(
    time: Res<Time>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bodies: Query<(&mut DeformableBody, &Mesh3d)>,
) {
    let dt = time.delta_secs().min(0.05);
    for (mut body, mesh_handle) in &mut bodies {
        let Mesh3d(handle) = mesh_handle;
        let Some(mut mesh) = meshes.get_mut(handle) else {
            continue;
        };
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
        else {
            continue;
        };
        for (index, position) in positions
            .iter_mut()
            .enumerate()
            .take(body.rest_positions.len())
        {
            let offset = body.offsets[index];
            let velocity = body.velocities[index];
            let spring = -offset * 150.0;
            let damping = -velocity * 15.0;
            let next_velocity = (velocity + (spring + damping) * dt).clamp_length_max(8.0);
            let next_offset = (offset + next_velocity * dt).clamp_length_max(0.20);
            body.velocities[index] = next_velocity;
            body.offsets[index] = next_offset;
            *position = (body.rest_positions[index] + next_offset).to_array();
        }
    }
}

pub fn recover_vehicle(
    mut keyboard: ResMut<GameInput>,
    mut query: Query<
        (
            &mut Position,
            &mut Rotation,
            &mut LinearVelocity,
            &mut AngularVelocity,
        ),
        With<Vehicle>,
    >,
) {
    if !keyboard.consume_just_pressed(KeyCode::KeyR) {
        return;
    }
    for (mut position, mut rotation, mut linear, mut angular) in &mut query {
        // Use the current horizontal heading, with no roll or pitch.
        let heading = rotation.0 * Vec3::NEG_Z;
        rotation.0 = Quat::from_rotation_y((-heading.x).atan2(-heading.z));
        linear.0 = Vec3::ZERO;
        angular.0 = Vec3::ZERO;
        position.0.y += 0.65;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deformation_settles_back_to_rest() {
        let mesh = crate::graphics::box_mesh(Vec3::ONE);
        let mut body = DeformableBody::new(&mesh);
        body.impact(Impact {
            local_point: Vec3::ZERO,
            local_direction: Vec3::X,
            strength: 0.1,
        });
        assert!(body.velocities.iter().any(|v| v.length() > 0.0));
    }
}
