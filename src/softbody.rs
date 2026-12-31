//! Model-derived, chassis-attached soft bodies.
//!
//! The rigid compound collider is built from the same imported meshes by
//! `vehicle`.  Deformable parts additionally get a welded particle mesh.  Its
//! particles live in world space while their rest positions and render mapping
//! live in the chassis frame.  This makes chassis acceleration, rotation and
//! impacts produce real inertia instead of independently wobbling vertices.

use std::collections::{HashMap, HashSet};

use avian3d::prelude::*;
use bevy::{math::Affine3A, mesh::VertexAttributeValues, prelude::*, time::Fixed};

use crate::suspension::WheelBody;

/// Gravity is shared with the rigid-wheel vehicle so soft panels and the
/// chassis fall at the same rate.
pub const SOFT_BODY_GRAVITY: f32 = 9.81;
const ANCHOR_STIFFNESS: f32 = 105.0;
const ANCHOR_DAMPING: f32 = 15.0;
const EDGE_STIFFNESS: f32 = 170.0;
const EDGE_DAMPING: f32 = 9.0;
const CONSTRAINT_ITERATIONS: usize = 3;
const EDGE_CONSTRAINT_STIFFNESS: f32 = 0.32;
const ANCHOR_CONSTRAINT_STIFFNESS: f32 = 0.012;
const PARTICLE_RADIUS: f32 = 0.018;
const MAX_PARTICLE_SPEED: f32 = 45.0;
const MAX_DEFORMATION: f32 = 0.16;
const WELD_QUANTIZATION: f32 = 10_000.0;

#[derive(Clone, Copy, Debug)]
pub struct Impact {
    /// Point and direction in the vehicle root's local frame.
    pub local_point: Vec3,
    pub local_direction: Vec3,
    pub strength: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct SoftSpring {
    pub a: u32,
    pub b: u32,
    pub rest_length: f32,
}

#[derive(Component)]
pub struct DeformableVehiclePart {
    pub vehicle: Entity,
}

/// A deformable primitive owned by a standalone rigid body. The root supplies
/// the rigid transform, velocity, and collision proxy used by the same
/// mass-spring solver as vehicle panels.
#[derive(Component)]
pub struct DeformableShapePart {
    pub body: Entity,
}

#[derive(Clone, Copy, Debug)]
struct PendingForce {
    force: Vec3,
    point: Option<Vec3>,
    dt: f32,
    mass: f32,
}

/// A welded mass-spring mesh for one imported Blender mesh primitive.
///
/// `rest_positions` are in vehicle-local coordinates.  The original mesh's
/// node transform is used to build that rest shape and its inverse render map,
/// so the exact same Blender geometry drives both.  Coincident
/// glTF vertices (normals/UV seams) share a particle, preventing cracks.
#[derive(Component)]
pub struct DeformableBody {
    pub rest_positions: Vec<Vec3>,
    pub world_positions: Vec<Vec3>,
    pub world_velocities: Vec<Vec3>,
    pub springs: Vec<SoftSpring>,
    pub vertex_particles: Vec<u32>,
    pub inverse_mesh_to_vehicle: Affine3A,
    initialized: bool,
    last_root_position: Vec3,
    pending_impacts: Vec<Impact>,
    pending_forces: Vec<PendingForce>,
}

impl DeformableBody {
    pub fn new(mesh: &Mesh, mesh_to_vehicle: Affine3A) -> Option<Self> {
        if mesh_to_vehicle.matrix3.determinant().abs() < 0.000_001 {
            return None;
        }
        let Some(VertexAttributeValues::Float32x3(local_positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            return None;
        };
        if local_positions.is_empty()
            || local_positions
                .iter()
                .any(|position| !Vec3::from_array(*position).is_finite())
        {
            return None;
        }

        let inverse_mesh_to_vehicle = mesh_to_vehicle.inverse();
        let mut rest_positions = Vec::new();
        let mut vertex_particles = vec![0_u32; local_positions.len()];
        let mut welded = HashMap::<(i32, i32, i32), u32>::new();
        for (index, local_position) in local_positions.iter().enumerate() {
            let vehicle_position =
                mesh_to_vehicle.transform_point3(Vec3::from_array(*local_position));
            let key = (
                (vehicle_position.x * WELD_QUANTIZATION).round() as i32,
                (vehicle_position.y * WELD_QUANTIZATION).round() as i32,
                (vehicle_position.z * WELD_QUANTIZATION).round() as i32,
            );
            let particle = *welded.entry(key).or_insert_with(|| {
                let particle = rest_positions.len() as u32;
                rest_positions.push(vehicle_position);
                particle
            });
            vertex_particles[index] = particle;
        }

        let indices: Vec<usize> = mesh
            .indices()
            .map(|indices| indices.iter().collect())
            .unwrap_or_else(|| (0..local_positions.len()).collect());
        let mut springs = Vec::new();
        let mut spring_keys = HashSet::new();
        for triangle in indices.as_chunks::<3>().0 {
            if triangle
                .iter()
                .any(|index| *index >= vertex_particles.len())
            {
                continue;
            }
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let a = vertex_particles[triangle[a]];
                let b = vertex_particles[triangle[b]];
                add_spring(&mut springs, &mut spring_keys, &rest_positions, a, b);
            }
        }

        let count = rest_positions.len();
        Some(Self {
            rest_positions,
            world_positions: vec![Vec3::ZERO; count],
            world_velocities: vec![Vec3::ZERO; count],
            springs,
            vertex_particles,
            inverse_mesh_to_vehicle,
            initialized: false,
            last_root_position: Vec3::ZERO,
            pending_impacts: Vec::new(),
            pending_forces: Vec::new(),
        })
    }

    pub(crate) fn reset(
        &mut self,
        root: &Transform,
        linear_velocity: Vec3,
        angular_velocity: Vec3,
        center_of_mass: Vec3,
    ) {
        let root_affine = root.compute_affine();
        for (index, rest_position) in self.rest_positions.iter().enumerate() {
            let world_position = root_affine.transform_point3(*rest_position);
            self.world_positions[index] = world_position;
            self.world_velocities[index] =
                linear_velocity + angular_velocity.cross(world_position - center_of_mass);
        }
        self.initialized = true;
        self.last_root_position = root.translation;
        self.pending_impacts.clear();
    }

    pub fn impact(&mut self, impact: Impact, root: &Transform) {
        if !self.initialized {
            self.pending_impacts.push(impact);
            return;
        }
        self.apply_impact(impact, root);
    }

    /// Apply an external force to the particle mesh. The force is distributed
    /// over the particles in proportion to their mass. If `point` is supplied,
    /// nearby particles receive a larger share, producing off-center
    /// deformation while the rigid body receives the corresponding Avian
    /// force and torque.
    ///
    /// Headless commands can arrive before the first soft-body initialization;
    /// in that case the request is queued until particle positions exist.
    pub fn apply_external_force(&mut self, force: Vec3, point: Option<Vec3>, dt: f32, mass: f32) {
        if !force.is_finite() || !dt.is_finite() || !mass.is_finite() || mass <= 0.0 {
            return;
        }
        if !self.initialized {
            self.pending_forces.push(PendingForce {
                force,
                point,
                dt,
                mass,
            });
            return;
        }
        self.apply_external_force_now(force, point, dt, mass);
    }

    fn apply_external_force_now(&mut self, force: Vec3, point: Option<Vec3>, dt: f32, mass: f32) {
        let count = self.world_positions.len();
        if count == 0 || force == Vec3::ZERO {
            return;
        }

        let weights: Vec<f32> = if let Some(point) = point {
            self.world_positions
                .iter()
                .map(|position| 1.0 / (position.distance(point) + 0.05).max(0.05))
                .collect()
        } else {
            vec![1.0; count]
        };
        let total_weight: f32 = weights.iter().sum();
        if total_weight <= 0.0 || !total_weight.is_finite() {
            return;
        }
        let particle_mass = mass / count as f32;
        for (index, weight) in weights.into_iter().enumerate() {
            let acceleration = force * (weight / total_weight) / particle_mass;
            self.world_velocities[index] += acceleration * dt;
        }
    }

    fn apply_impact(&mut self, impact: Impact, root: &Transform) {
        let root_affine = root.compute_affine();
        let impact_point = root_affine.transform_point3(impact.local_point);
        let direction = root_affine
            .transform_vector3(impact.local_direction)
            .normalize_or_zero();
        if direction == Vec3::ZERO {
            return;
        }
        for index in 0..self.rest_positions.len() {
            let distance = (self.world_positions[index] - impact_point).length();
            let falloff = (1.0 - distance / 1.45).clamp(0.0, 1.0);
            if falloff > 0.0 {
                self.world_velocities[index] += direction * impact.strength * falloff * 18.0;
            }
        }
    }

    /// Copy simulated particle positions back into the imported mesh's local
    /// vertex buffer.  The entity transform is deliberately left untouched.
    pub fn write_mesh(&self, mesh: &mut Mesh, root: &Transform) {
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
        else {
            return;
        };
        let root_affine = root.compute_affine();
        let root_inverse = root_affine.inverse();
        for (index, position) in positions.iter_mut().enumerate() {
            let Some(&particle) = self.vertex_particles.get(index) else {
                continue;
            };
            let world_position = if self.initialized {
                self.world_positions[particle as usize]
            } else {
                root_affine.transform_point3(self.rest_positions[particle as usize])
            };
            let vehicle_position = root_inverse.transform_point3(world_position);
            *position = self
                .inverse_mesh_to_vehicle
                .transform_point3(vehicle_position)
                .to_array();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        dt: f32,
        root: &Transform,
        linear_velocity: Vec3,
        angular_velocity: Vec3,
        center_of_mass: Vec3,
        spatial_query: Option<&SpatialQuery>,
        filter: &SpatialQueryFilter,
        particle_shape: &Collider,
    ) {
        let root_affine = root.compute_affine();
        let root_inverse = root_affine.inverse();
        let count = self.rest_positions.len();
        let mut targets = vec![Vec3::ZERO; count];
        let mut target_velocities = vec![Vec3::ZERO; count];
        let mut accelerations = vec![Vec3::ZERO; count];

        for index in 0..count {
            let target = root_affine.transform_point3(self.rest_positions[index]);
            targets[index] = target;
            target_velocities[index] =
                linear_velocity + angular_velocity.cross(target - center_of_mass);
            let anchor_force = (target - self.world_positions[index]) * ANCHOR_STIFFNESS
                + (target_velocities[index] - self.world_velocities[index]) * ANCHOR_DAMPING;
            accelerations[index] = Vec3::NEG_Y * SOFT_BODY_GRAVITY + anchor_force;
        }

        // Structural springs resist stretching and compression.  The subsequent
        // position-based passes make the solver stable at the 120 Hz fixed step.
        for spring in &self.springs {
            let a = spring.a as usize;
            let b = spring.b as usize;
            let delta = self.world_positions[b] - self.world_positions[a];
            let distance = delta.length();
            if distance < 0.000_001 {
                continue;
            }
            let direction = delta / distance;
            let relative_speed =
                (self.world_velocities[b] - self.world_velocities[a]).dot(direction);
            let force = direction
                * (EDGE_STIFFNESS * (distance - spring.rest_length)
                    + EDGE_DAMPING * relative_speed);
            accelerations[a] += force;
            accelerations[b] -= force;
        }

        let mut next_positions = vec![Vec3::ZERO; count];
        for index in 0..count {
            let velocity = (self.world_velocities[index] + accelerations[index] * dt)
                .clamp_length_max(MAX_PARTICLE_SPEED);
            self.world_velocities[index] = velocity;
            next_positions[index] = self.world_positions[index] + velocity * dt;
        }

        for _ in 0..CONSTRAINT_ITERATIONS {
            for spring in &self.springs {
                let a = spring.a as usize;
                let b = spring.b as usize;
                let delta = next_positions[b] - next_positions[a];
                let distance = delta.length();
                if distance < 0.000_001 {
                    continue;
                }
                let correction =
                    (distance - spring.rest_length) / distance * 0.5 * EDGE_CONSTRAINT_STIFFNESS;
                next_positions[a] += delta * correction;
                next_positions[b] -= delta * correction;
            }
            // A weak attachment constraint represents the mounting points and
            // prevents the panels from slowly drifting away from the chassis.
            for index in 0..count {
                let anchor_correction =
                    (targets[index] - next_positions[index]) * ANCHOR_CONSTRAINT_STIFFNESS;
                next_positions[index] += anchor_correction;
            }
        }

        let mut contact_normals = vec![None; count];
        for index in 0..count {
            // Keep deformation bounded so the visual panel remains close to its
            // rigid collision proxy even during an extreme impact.
            let mut local_position = root_inverse.transform_point3(next_positions[index]);
            let offset = local_position - self.rest_positions[index];
            if offset.length() > MAX_DEFORMATION {
                local_position =
                    self.rest_positions[index] + offset.normalize_or_zero() * MAX_DEFORMATION;
                next_positions[index] = root_affine.transform_point3(local_position);
            }

            let start = self.world_positions[index];
            let travel = next_positions[index] - start;
            let travel_distance = travel.length();
            if travel_distance < 0.000_01 {
                continue;
            }
            let direction = Dir3::new(travel / travel_distance).unwrap_or(Dir3::NEG_Y);
            let config = ShapeCastConfig {
                max_distance: travel_distance + PARTICLE_RADIUS * 2.0,
                ..default()
            };
            if let Some(spatial_query) = spatial_query
                && let Some(hit) = spatial_query.cast_shape(
                    particle_shape,
                    start,
                    Quat::IDENTITY,
                    direction,
                    &config,
                    filter,
                )
            {
                let normal = hit.normal1.normalize_or(Vec3::Y);
                // A shape cast can report an origin contact while travelling
                // away from a surface.  Only respond to approaching contacts.
                if normal.dot(*direction) < -0.001 {
                    next_positions[index] = hit.point1 + normal * PARTICLE_RADIUS;
                    contact_normals[index] = Some(normal);
                }
            }
        }

        for index in 0..count {
            let mut velocity = (next_positions[index] - self.world_positions[index]) / dt;
            if let Some(normal) = contact_normals[index] {
                let into_surface = velocity.dot(normal);
                if into_surface < 0.0 {
                    velocity -= normal * into_surface;
                }
                velocity *= 0.985;
            }
            self.world_velocities[index] = velocity.clamp_length_max(MAX_PARTICLE_SPEED);
            self.world_positions[index] = next_positions[index];
        }
    }
}

fn add_spring(
    springs: &mut Vec<SoftSpring>,
    keys: &mut HashSet<(u32, u32)>,
    rest_positions: &[Vec3],
    a: u32,
    b: u32,
) {
    if a == b {
        return;
    }
    let (a, b) = if a < b { (a, b) } else { (b, a) };
    if !keys.insert((a, b)) {
        return;
    }
    let rest_length = (rest_positions[b as usize] - rest_positions[a as usize]).length();
    if rest_length > 0.000_001 {
        springs.push(SoftSpring { a, b, rest_length });
    }
}

/// Exclude every collider in a body's hierarchy from spatial queries. For a
/// vehicle this also includes its independent wheel bodies, whose colliders
/// are not chassis children; otherwise soft panels would collide with their
/// own tires. Standalone soft shapes use the same filter with their root.
pub fn body_query_filter(
    body: Entity,
    children: &Query<&Children>,
    colliders: &Query<(Entity, &ColliderOf)>,
    wheel_bodies: &Query<(Entity, &WheelBody)>,
) -> SpatialQueryFilter {
    let mut excluded = HashSet::from([body]);
    for descendant in children.iter_descendants(body) {
        excluded.insert(descendant);
    }
    let wheel_roots: HashSet<Entity> = wheel_bodies
        .iter()
        .filter(|(_, wheel)| wheel.vehicle == body)
        .map(|(entity, _)| entity)
        .collect();
    for (entity, collider_of) in colliders.iter() {
        if collider_of.body == body || wheel_roots.contains(&collider_of.body) {
            excluded.insert(entity);
        }
    }
    SpatialQueryFilter::from_excluded_entities(excluded)
}

/// Fixed-step soft-body integration and mesh writeback. This runs after
/// Avian's writeback so particle anchors use the latest rigid-body transform.
/// Both vehicle panels and standalone stress shapes use this solver.
pub fn soft_body_physics(
    time: Res<Time<Fixed>>,
    spatial_query: SpatialQuery,
    children: Query<&Children>,
    colliders: Query<(Entity, &ColliderOf)>,
    roots: Query<(
        &Position,
        &Rotation,
        &LinearVelocity,
        &AngularVelocity,
        &ComputedCenterOfMass,
    )>,
    mut bodies: Query<(
        &mut DeformableBody,
        &Mesh3d,
        Option<&DeformableVehiclePart>,
        Option<&DeformableShapePart>,
    )>,
    mut meshes: ResMut<Assets<Mesh>>,
    content: Res<crate::content::Content>,
    wheel_bodies: Query<(Entity, &WheelBody)>,
) {
    let dt = time.delta_secs().clamp(0.001, 0.02);
    let particle_shape = Collider::sphere(PARTICLE_RADIUS);
    let mut filters: HashMap<Entity, SpatialQueryFilter> = HashMap::new();

    for (mut body, mesh_handle, vehicle_part, shape_part) in &mut bodies {
        let target = if let Some(part) = vehicle_part {
            part.vehicle
        } else if let Some(part) = shape_part {
            part.body
        } else {
            continue;
        };
        let Ok((position, rotation, linear_velocity, angular_velocity, center_of_mass)) =
            roots.get(target)
        else {
            continue;
        };
        let root = Transform::from_translation(position.0).with_rotation(rotation.0);
        let center_of_mass = position.0 + rotation.0 * center_of_mass.0;
        if !body.initialized {
            body.reset(&root, linear_velocity.0, angular_velocity.0, center_of_mass);
        }

        // Map wrapping teleports the root. Translate particles by the same
        // delta instead of letting the anchor springs stretch across the map.
        let root_delta = position.0 - body.last_root_position;
        let wrap_distance = content.map.size * 0.25;
        if root_delta.length_squared() > wrap_distance * wrap_distance {
            for world_position in &mut body.world_positions {
                *world_position += root_delta;
            }
        }
        body.last_root_position = position.0;

        let filter = filters
            .entry(target)
            .or_insert_with(|| body_query_filter(target, &children, &colliders, &wheel_bodies))
            .clone();
        for pending in std::mem::take(&mut body.pending_forces) {
            body.apply_external_force_now(pending.force, pending.point, pending.dt, pending.mass);
        }
        for impact in std::mem::take(&mut body.pending_impacts) {
            body.apply_impact(impact, &root);
        }
        body.step(
            dt,
            &root,
            linear_velocity.0,
            angular_velocity.0,
            center_of_mass,
            Some(&spatial_query),
            &filter,
            &particle_shape,
        );
        if let Some(mut mesh) = meshes.get_mut(&mesh_handle.0) {
            body.write_mesh(&mut mesh, &root);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welded_mesh_has_shared_particles_and_springs() {
        let mesh = crate::graphics::box_mesh(Vec3::ONE);
        let body = DeformableBody::new(&mesh, Affine3A::IDENTITY).expect("box should deform");
        assert!(body.rest_positions.len() < mesh.count_vertices());
        assert!(!body.springs.is_empty());
        assert_eq!(body.vertex_particles.len(), mesh.count_vertices());
    }

    #[test]
    fn rest_particles_round_trip_to_the_imported_mesh() {
        let mut mesh = crate::graphics::box_mesh(Vec3::ONE);
        let expected = match mesh.attribute(Mesh::ATTRIBUTE_POSITION) {
            Some(VertexAttributeValues::Float32x3(positions)) => positions.clone(),
            _ => panic!("box positions missing"),
        };
        let mut body = DeformableBody::new(&mesh, Affine3A::IDENTITY).unwrap();
        let root = Transform::default();
        body.reset(&root, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
        body.write_mesh(&mut mesh, &root);
        let Some(VertexAttributeValues::Float32x3(actual)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("box positions missing after writeback");
        };
        for (actual, expected) in actual.iter().zip(expected.iter()) {
            assert!(Vec3::from_array(*actual).distance(Vec3::from_array(*expected)) < 0.0001);
        }
    }

    #[test]
    fn impact_is_applied_in_vehicle_space() {
        let mesh = crate::graphics::box_mesh(Vec3::ONE);
        let mut body = DeformableBody::new(&mesh, Affine3A::IDENTITY).unwrap();
        let root = Transform::from_xyz(4.0, 2.0, -3.0);
        body.reset(&root, Vec3::ZERO, Vec3::ZERO, root.translation);
        body.impact(
            Impact {
                local_point: Vec3::ZERO,
                local_direction: Vec3::X,
                strength: 0.1,
            },
            &root,
        );
        assert!(
            body.world_velocities
                .iter()
                .any(|velocity| velocity.x > 0.0)
        );
    }

    #[test]
    fn external_force_changes_particle_velocities_by_mass() {
        let mesh = crate::graphics::box_mesh(Vec3::ONE);
        let mut body = DeformableBody::new(&mesh, Affine3A::IDENTITY).unwrap();
        let root = Transform::default();
        body.reset(&root, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
        body.apply_external_force(Vec3::X * 10.0, None, 0.5, 4.0);
        assert!(
            body.world_velocities
                .iter()
                .all(|velocity| (velocity.x - 1.25).abs() < 0.0001)
        );
    }

    #[test]
    fn deformation_is_bounded_and_can_settle() {
        let mesh = crate::graphics::box_mesh(Vec3::ONE);
        let mut body = DeformableBody::new(&mesh, Affine3A::IDENTITY).unwrap();
        let root = Transform::default();
        body.reset(&root, Vec3::ZERO, Vec3::ZERO, root.translation);
        body.impact(
            Impact {
                local_point: Vec3::ZERO,
                local_direction: Vec3::X,
                strength: 0.1,
            },
            &root,
        );
        for _ in 0..240 {
            body.step(
                1.0 / 120.0,
                &root,
                Vec3::ZERO,
                Vec3::ZERO,
                root.translation,
                None,
                &SpatialQueryFilter::default(),
                &Collider::sphere(PARTICLE_RADIUS),
            );
        }
        assert!(
            body.world_positions
                .iter()
                .all(|position| position.is_finite())
        );
        let max_offset = body
            .world_positions
            .iter()
            .zip(&body.rest_positions)
            .map(|(position, rest)| {
                (root.compute_affine().inverse().transform_point3(*position) - *rest).length()
            })
            .fold(0.0_f32, f32::max);
        assert!(max_offset <= MAX_DEFORMATION + 0.0001);
        assert!(max_offset < 0.04, "static soft-body sag was {max_offset}");
    }
}
