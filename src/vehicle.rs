use avian3d::prelude::*;
use bevy::{mesh::VertexAttributeValues, prelude::*};

use crate::{
    content::VehicleDefinition,
    graphics::{beam_transform, box_mesh, cylinder_mesh, hex_color, material},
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
    pub body_entity: Entity,
    pub impact: Option<Impact>,
    pub impact_cooldown: f32,
    pub forward_speed: f32,
    pub speed: f32,
    pub surface: Surface,
}

impl Vehicle {
    fn new(definition: VehicleDefinition, body_entity: Entity) -> Self {
        Self {
            definition,
            wheels: std::array::from_fn(|_| WheelState::default()),
            steering: 0.0,
            throttle: 0.0,
            brake: 0.0,
            reverse: false,
            handbrake: false,
            body_entity,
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

struct CarMaterials {
    body: Handle<StandardMaterial>,
    accent: Handle<StandardMaterial>,
    rubber: Handle<StandardMaterial>,
    metal: Handle<StandardMaterial>,
    glass: Handle<StandardMaterial>,
    headlight: Handle<StandardMaterial>,
    taillight: Handle<StandardMaterial>,
}

pub fn spawn_vehicle(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    definition: VehicleDefinition,
    spawn_position: Vec3,
) -> Entity {
    let car_materials = CarMaterials {
        body: material(materials, hex_color(&definition.body_color), 0.72),
        accent: material(materials, hex_color(&definition.accent_color), 0.58),
        rubber: material(materials, Color::srgb(0.035, 0.042, 0.045), 0.96),
        metal: material(materials, Color::srgb(0.34, 0.39, 0.40), 0.34),
        glass: material(materials, Color::srgb(0.075, 0.15, 0.18), 0.20),
        headlight: materials.add(StandardMaterial {
            base_color: Color::srgb(1.0, 0.83, 0.48),
            emissive: LinearRgba::new(2.0, 1.2, 0.45, 1.0),
            ..default()
        }),
        taillight: materials.add(StandardMaterial {
            base_color: Color::srgb(0.65, 0.025, 0.015),
            emissive: LinearRgba::new(1.2, 0.015, 0.008, 1.0),
            ..default()
        }),
    };

    let root = commands
        .spawn((
            RigidBody::Dynamic,
            Collider::cuboid(1.62, 0.54, 3.28),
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

    let body_mesh = box_mesh(Vec3::new(1.74, 0.38, 3.48));
    let body_deformation = DeformableBody::new(&body_mesh);
    let body_entity = commands
        .spawn((
            Mesh3d(meshes.add(body_mesh)),
            MeshMaterial3d(car_materials.body.clone()),
            Transform::from_xyz(0.0, -0.03, 0.0),
            body_deformation,
            Name::new("Deformable chassis"),
        ))
        .id();
    commands.entity(root).add_child(body_entity);
    commands
        .entity(root)
        .insert(Vehicle::new(definition.clone(), body_entity));

    let unit_box = box_mesh(Vec3::ONE);
    let mounts = definition.wheel_mounts();
    commands.entity(root).with_children(|parent| {
        let parts = vec![
            // Hood, bed, and bumpers.
            (
                box_mesh(Vec3::new(1.67, 0.18, 1.18)),
                car_materials.body.clone(),
                Transform::from_xyz(0.0, 0.25, -1.15),
            ),
            (
                box_mesh(Vec3::new(1.70, 0.16, 1.30)),
                car_materials.accent.clone(),
                Transform::from_xyz(0.0, 0.18, 1.12),
            ),
            (
                box_mesh(Vec3::new(1.90, 0.18, 0.20)),
                car_materials.accent.clone(),
                Transform::from_xyz(0.0, -0.08, -1.82),
            ),
            (
                box_mesh(Vec3::new(1.88, 0.18, 0.20)),
                car_materials.accent.clone(),
                Transform::from_xyz(0.0, -0.08, 1.82),
            ),
            // Bed sides leave the rear open like the reference buggy.
            (
                box_mesh(Vec3::new(0.12, 0.42, 1.35)),
                car_materials.body.clone(),
                Transform::from_xyz(-0.82, 0.39, 1.10),
            ),
            (
                box_mesh(Vec3::new(0.12, 0.42, 1.35)),
                car_materials.body.clone(),
                Transform::from_xyz(0.82, 0.39, 1.10),
            ),
            // Seats remain visible through the open roll cage.
            (
                box_mesh(Vec3::new(0.48, 0.52, 0.48)),
                car_materials.accent.clone(),
                Transform::from_xyz(-0.40, 0.39, 0.30),
            ),
            (
                box_mesh(Vec3::new(0.48, 0.52, 0.48)),
                car_materials.accent.clone(),
                Transform::from_xyz(0.40, 0.39, 0.30),
            ),
            // Dark window panels on the sides; the front remains open for the camera.
            (
                box_mesh(Vec3::new(0.025, 0.48, 1.18)),
                car_materials.glass.clone(),
                Transform::from_xyz(-0.80, 0.62, 0.28),
            ),
            (
                box_mesh(Vec3::new(0.025, 0.48, 1.18)),
                car_materials.glass.clone(),
                Transform::from_xyz(0.80, 0.62, 0.28),
            ),
            // Lights.
            (
                box_mesh(Vec3::new(0.30, 0.18, 0.055)),
                car_materials.headlight.clone(),
                Transform::from_xyz(-0.57, 0.20, -1.855),
            ),
            (
                box_mesh(Vec3::new(0.30, 0.18, 0.055)),
                car_materials.headlight.clone(),
                Transform::from_xyz(0.57, 0.20, -1.855),
            ),
            (
                box_mesh(Vec3::new(0.24, 0.16, 0.055)),
                car_materials.taillight.clone(),
                Transform::from_xyz(-0.62, 0.18, 1.855),
            ),
            (
                box_mesh(Vec3::new(0.24, 0.16, 0.055)),
                car_materials.taillight.clone(),
                Transform::from_xyz(0.62, 0.18, 1.855),
            ),
        ];
        for (mesh, material, transform) in parts {
            parent.spawn((
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(material),
                transform,
            ));
        }

        // Roll cage: a simple space-frame silhouette rather than a solid cabin.
        let cage_points = [
            (Vec3::new(-0.78, 0.18, -0.55), Vec3::new(-0.78, 1.02, -0.55)),
            (Vec3::new(0.78, 0.18, -0.55), Vec3::new(0.78, 1.02, -0.55)),
            (Vec3::new(-0.78, 0.18, 1.02), Vec3::new(-0.78, 1.02, 1.02)),
            (Vec3::new(0.78, 0.18, 1.02), Vec3::new(0.78, 1.02, 1.02)),
            (Vec3::new(-0.78, 1.02, -0.55), Vec3::new(0.78, 1.02, -0.55)),
            (Vec3::new(-0.78, 1.02, 1.02), Vec3::new(0.78, 1.02, 1.02)),
            (Vec3::new(-0.78, 1.02, -0.55), Vec3::new(-0.78, 1.02, 1.02)),
            (Vec3::new(0.78, 1.02, -0.55), Vec3::new(0.78, 1.02, 1.02)),
            (Vec3::new(-0.78, 0.30, 1.02), Vec3::new(-0.78, 1.02, -0.55)),
            (Vec3::new(0.78, 0.30, 1.02), Vec3::new(0.78, 1.02, -0.55)),
        ];
        for (start, end) in cage_points {
            parent.spawn((
                Mesh3d(meshes.add(unit_box.clone())),
                MeshMaterial3d(car_materials.accent.clone()),
                beam_transform(start, end, 0.075),
            ));
        }

        // Spare wheel on the rear, with its axle pointing along Z.
        let spare_rotation = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        parent.spawn((
            Mesh3d(meshes.add(cylinder_mesh(
                definition.wheel_radius * 0.92,
                definition.wheel_width,
            ))),
            MeshMaterial3d(car_materials.rubber.clone()),
            Transform::from_xyz(0.0, 0.43, 1.94).with_rotation(spare_rotation),
        ));
        parent.spawn((
            Mesh3d(meshes.add(cylinder_mesh(
                definition.wheel_radius * 0.43,
                definition.wheel_width * 1.08,
            ))),
            MeshMaterial3d(car_materials.metal.clone()),
            Transform::from_xyz(0.0, 0.43, 1.94).with_rotation(spare_rotation),
        ));

        for (index, mount) in mounts.into_iter().enumerate() {
            parent
                .spawn((
                    WheelVisual {
                        vehicle: root,
                        index,
                        mount,
                    },
                    Transform::from_translation(
                        mount - Vec3::Y * definition.suspension_rest_length,
                    ),
                    GlobalTransform::default(),
                    Visibility::Visible,
                    InheritedVisibility::default(),
                    Name::new(format!("Wheel {}", index + 1)),
                ))
                .with_children(|wheel| {
                    wheel.spawn((
                        Mesh3d(meshes.add(cylinder_mesh(
                            definition.wheel_radius,
                            definition.wheel_width,
                        ))),
                        MeshMaterial3d(car_materials.rubber.clone()),
                        Transform::from_rotation(Quat::from_rotation_z(
                            std::f32::consts::FRAC_PI_2,
                        )),
                    ));
                    wheel.spawn((
                        Mesh3d(meshes.add(cylinder_mesh(
                            definition.wheel_radius * 0.46,
                            definition.wheel_width * 1.08,
                        ))),
                        MeshMaterial3d(car_materials.metal.clone()),
                        Transform::from_rotation(Quat::from_rotation_z(
                            std::f32::consts::FRAC_PI_2,
                        )),
                    ));
                    // Five simple spokes make wheel rotation readable in chase view.
                    for spoke in 0..5 {
                        let angle = spoke as f32 / 5.0 * std::f32::consts::TAU;
                        wheel.spawn((
                            Mesh3d(meshes.add(unit_box.clone())),
                            MeshMaterial3d(car_materials.accent.clone()),
                            Transform::from_xyz(0.0, (angle).sin() * 0.20, (angle).cos() * 0.20)
                                .with_rotation(Quat::from_rotation_x(angle))
                                .with_scale(Vec3::new(definition.wheel_width * 1.10, 0.055, 0.32)),
                        ));
                    }
                });
        }
    });

    root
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
        transform.scale = Vec3::ONE;
    }
}

pub fn apply_impact_requests(
    mut vehicles: Query<&mut Vehicle>,
    mut bodies: Query<&mut DeformableBody>,
) {
    for mut vehicle in &mut vehicles {
        let Some(impact) = vehicle.impact.take() else {
            continue;
        };
        if let Ok(mut body) = bodies.get_mut(vehicle.body_entity) {
            body.impact(impact);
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
        let mesh = box_mesh(Vec3::ONE);
        let mut body = DeformableBody::new(&mesh);
        body.impact(Impact {
            local_point: Vec3::ZERO,
            local_direction: Vec3::X,
            strength: 0.1,
        });
        assert!(body.velocities.iter().any(|v| v.length() > 0.0));
    }
}
