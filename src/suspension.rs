//! Independent wheel suspension and its articulated visual assembly.
//!
//! Each driving wheel is a real dynamic body connected to the chassis by a
//! prismatic joint.  The joint permits translation only along the chassis'
//! local down axis; its motor is the spring/damper and its limits are the
//! mechanical bump/stop travel.  Tire collision and suspension motion therefore
//! stay coupled even when the chassis is sideways or upside down.
//!
//! The GLB parts are reusable, low-poly Blender assets.  Links are unit rods
//! along local X and are stretched/oriented between their actual endpoints;
//! hubs follow the wheel body while the tire mesh spins inside the hub.

use avian3d::{
    dynamics::solver::solver_body::{SolverBodies, SolverBodyIndex},
    prelude::*,
};
use bevy::prelude::*;

use crate::{
    content::{SuspensionType, VehicleDefinition},
    model::scene_handle,
    vehicle::{Vehicle, VehiclePaint, WheelState},
};

pub const DEFAULT_HUB_MODEL: &str = "models/shared/suspension/hub.glb";
pub const DEFAULT_LINK_MODEL: &str = "models/shared/suspension/link.glb";
pub const DEFAULT_COILOVER_MODEL: &str = "models/shared/suspension/coilover.glb";
pub const DEFAULT_AXLE_MODEL: &str = "models/shared/suspension/axle.glb";

/// A dynamic unsprung wheel body.  It is deliberately not a child of the
/// chassis: nested rigid bodies are not supported by Avian.  The prismatic
/// joint, rather than the ECS hierarchy, is the mechanical connection.
#[derive(Component, Clone, Copy, Debug)]
pub struct WheelBody {
    pub vehicle: Entity,
    pub index: usize,
    pub collision_entity: Entity,
}

/// Marks the prismatic joints whose motors are suspension spring/dampers.
#[derive(Component)]
pub struct SuspensionJoint;

/// The spinning tire mesh, separate from the non-spinning hub carrier.
#[derive(Component, Clone, Copy, Debug)]
pub struct WheelSpin {
    pub vehicle: Entity,
    pub index: usize,
    pub scale: Vec3,
}

/// The hub/upright/brake assembly follows steering but not wheel spin.
#[derive(Component, Clone, Copy, Debug)]
pub struct WheelHubVisual {
    pub vehicle: Entity,
    pub index: usize,
    pub scale: Vec3,
}

/// A cylinder collider child.  Its local rotation aligns Avian's Y-axis
/// cylinder with the wheel's X axle and includes the current steering angle.
#[derive(Component, Clone, Copy, Debug)]
pub struct WheelCollisionVisual {
    pub vehicle: Entity,
    pub index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuspensionPart {
    UpperFront,
    UpperRear,
    LowerFront,
    LowerRear,
    Coilover,
    HalfShaft,
}

/// An articulated rod/coilover/half-shaft in chassis-local space.
#[derive(Component, Clone, Copy, Debug)]
pub struct SuspensionLink {
    pub vehicle: Entity,
    pub index: usize,
    pub part: SuspensionPart,
}

fn side(index: usize) -> f32 {
    if index.is_multiple_of(2) { -1.0 } else { 1.0 }
}

fn axle_direction(index: usize) -> f32 {
    if index < 2 { -1.0 } else { 1.0 }
}

/// Inboard wishbone mount.  The two z offsets make a real A-arm rather than
/// a single rod that would allow the hub to rotate around the rod.
fn inner_wishbone_mount(
    definition: &VehicleDefinition,
    index: usize,
    upper: bool,
    front: bool,
) -> Vec3 {
    let mount = definition.wheel_mounts()[index];
    let side = side(index);
    let z_offset = if front { -0.24 } else { 0.24 };
    Vec3::new(
        mount.x - side * 0.43,
        if upper { 0.22 } else { -0.04 },
        mount.z + z_offset,
    )
}

fn outer_wishbone_mount(center: Vec3, index: usize, upper: bool) -> Vec3 {
    center + Vec3::new(-side(index) * 0.10, if upper { 0.34 } else { 0.10 }, 0.0)
}

fn coilover_top(definition: &VehicleDefinition, index: usize) -> Vec3 {
    let mount = definition.wheel_mounts()[index];
    Vec3::new(
        mount.x - side(index) * 0.40,
        0.46,
        mount.z - axle_direction(index) * 0.10,
    )
}

fn coilover_bottom(center: Vec3, index: usize) -> Vec3 {
    center + Vec3::new(-side(index) * 0.08, 0.20, 0.0)
}

fn half_shaft_inner(definition: &VehicleDefinition, index: usize) -> Vec3 {
    let mount = definition.wheel_mounts()[index];
    Vec3::new(0.0, mount.y, mount.z)
}

fn half_shaft_outer(center: Vec3, index: usize) -> Vec3 {
    center + Vec3::new(-side(index) * 0.12, 0.0, 0.0)
}

fn endpoints(
    definition: &VehicleDefinition,
    index: usize,
    center: Vec3,
    part: SuspensionPart,
) -> (Vec3, Vec3) {
    match part {
        SuspensionPart::UpperFront => (
            inner_wishbone_mount(definition, index, true, true),
            outer_wishbone_mount(center, index, true),
        ),
        SuspensionPart::UpperRear => (
            inner_wishbone_mount(definition, index, true, false),
            outer_wishbone_mount(center, index, true),
        ),
        SuspensionPart::LowerFront => (
            inner_wishbone_mount(definition, index, false, true),
            outer_wishbone_mount(center, index, false),
        ),
        SuspensionPart::LowerRear => (
            inner_wishbone_mount(definition, index, false, false),
            outer_wishbone_mount(center, index, false),
        ),
        SuspensionPart::Coilover => (
            coilover_top(definition, index),
            coilover_bottom(center, index),
        ),
        SuspensionPart::HalfShaft => (
            half_shaft_inner(definition, index),
            half_shaft_outer(center, index),
        ),
    }
}

/// Transform a unit-X Blender rod between two chassis-local endpoints.
pub fn link_transform(start: Vec3, end: Vec3) -> Transform {
    let delta = end - start;
    let length = delta.length().max(0.001);
    Transform::from_translation((start + end) * 0.5)
        .with_rotation(Quat::from_rotation_arc(Vec3::X, delta / length))
        .with_scale(Vec3::new(length, 1.0, 1.0))
}

pub fn suspension_link_transform(
    definition: &VehicleDefinition,
    index: usize,
    center: Vec3,
    part: SuspensionPart,
) -> Transform {
    let (start, end) = endpoints(definition, index, center, part);
    link_transform(start, end)
}

fn parts_for_wheel(index: usize) -> &'static [SuspensionPart] {
    const PARTS: &[SuspensionPart] = &[
        SuspensionPart::UpperFront,
        SuspensionPart::UpperRear,
        SuspensionPart::LowerFront,
        SuspensionPart::LowerRear,
        SuspensionPart::Coilover,
    ];
    if index >= 2 {
        // The rear of the Dune Rattler is rear-wheel drive and uses independent
        // half-shafts, not a solid dependent axle.
        const REAR_PARTS: &[SuspensionPart] = &[
            SuspensionPart::UpperFront,
            SuspensionPart::UpperRear,
            SuspensionPart::LowerFront,
            SuspensionPart::LowerRear,
            SuspensionPart::Coilover,
            SuspensionPart::HalfShaft,
        ];
        REAR_PARTS
    } else {
        PARTS
    }
}

fn suspension_asset_paths(definition: &VehicleDefinition) -> (String, String, String, String) {
    if let Some(assets) = &definition.suspension_assets {
        (
            assets.hub.to_string_lossy().into_owned(),
            assets.link.to_string_lossy().into_owned(),
            assets.coilover.to_string_lossy().into_owned(),
            assets
                .axle
                .as_deref()
                .unwrap_or_else(|| std::path::Path::new(DEFAULT_AXLE_MODEL))
                .to_string_lossy()
                .into_owned(),
        )
    } else {
        (
            DEFAULT_HUB_MODEL.into(),
            DEFAULT_LINK_MODEL.into(),
            DEFAULT_COILOVER_MODEL.into(),
            DEFAULT_AXLE_MODEL.into(),
        )
    }
}

/// Spawn four independent wheel bodies and their articulated Blender visuals.
/// The caller has already spawned the chassis root and its paint component.
pub fn spawn_wheel_assemblies(
    commands: &mut Commands,
    asset_server: &AssetServer,
    definition: &VehicleDefinition,
    vehicle: Entity,
    paint: VehiclePaint,
    spawn_position: Vec3,
    spawn_rotation: Quat,
) {
    match definition.suspension_type {
        SuspensionType::IndependentDoubleWishbone => {}
    }
    let rest_length = definition.suspension_rest_length;
    let minimum_length = definition.minimum_suspension_length();
    let maximum_length = definition.maximum_suspension_length();
    let (hub_path, link_path, coilover_path, axle_path) = suspension_asset_paths(definition);
    let hub_scene = scene_handle(asset_server, std::path::Path::new(&hub_path));
    let link_scene = scene_handle(asset_server, std::path::Path::new(&link_path));
    let coilover_scene = scene_handle(asset_server, std::path::Path::new(&coilover_path));
    let axle_scene = scene_handle(asset_server, std::path::Path::new(&axle_path));

    for (index, mount) in definition.wheel_mounts().into_iter().enumerate() {
        let wheel_radius = definition.wheel_radius(index);
        let wheel_width = definition.wheel_width(index);
        let wheel_mass = definition.wheel_mass(index);
        let wheel_scale = Vec3::new(
            wheel_width / definition.wheel_source_width(index),
            wheel_radius / definition.wheel_source_radius(index),
            wheel_radius / definition.wheel_source_radius(index),
        );
        let wheel_scene = scene_handle(asset_server, definition.wheel_model(index));
        let cylinder_volume = std::f32::consts::PI * wheel_radius * wheel_radius * wheel_width;
        let wheel_density = wheel_mass / cylinder_volume;
        let suspension_frequency =
            (definition.spring_rate / wheel_mass).sqrt() / std::f32::consts::TAU;
        let suspension_damping =
            definition.damper / (2.0 * (definition.spring_rate * wheel_mass).sqrt()).max(0.001);
        let center_local = mount - Vec3::Y * rest_length;
        let center_world = spawn_position + spawn_rotation * center_local;
        let wheel = commands
            .spawn((
                RigidBody::Dynamic,
                Transform::from_translation(center_world).with_rotation(spawn_rotation),
                GlobalTransform::default(),
                Visibility::Visible,
                InheritedVisibility::default(),
                LinearDamping(0.0),
                AngularDamping(0.8),
                SleepingDisabled,
                paint.clone(),
                Name::new(format!("Wheel body {}", index + 1)),
            ))
            .id();

        // Avian cylinders are Y-up.  Rotate the child collider so its axle is
        // X, matching the Blender wheel and the visual steering rotation.
        let collision = commands
            .spawn((
                Collider::cylinder(wheel_radius, wheel_width),
                ColliderDensity(wheel_density),
                Friction {
                    dynamic_coefficient: 0.0,
                    static_coefficient: 0.0,
                    combine_rule: CoefficientCombine::Min,
                },
                Transform::from_rotation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)),
                GlobalTransform::default(),
                WheelCollisionVisual { vehicle, index },
                Name::new(format!("Wheel {} tire collider", index + 1)),
            ))
            .id();
        commands.entity(wheel).add_child(collision);
        commands.entity(wheel).insert(WheelBody {
            vehicle,
            index,
            collision_entity: collision,
        });

        // The prismatic frames start coincident at the chassis mount. The
        // wheel-side anchor is above the tire by the rest length, so the
        // spring acts at the mount rather than at the wheel center. Translation
        // is measured from rest: -travel is bump, +travel is droop.
        let joint = PrismaticJoint::new(vehicle, wheel)
            .with_local_anchor1(mount)
            .with_local_anchor2(Vec3::Y * rest_length)
            .with_local_basis1(Quat::IDENTITY)
            .with_local_basis2(Quat::IDENTITY)
            .with_slider_axis(Vec3::NEG_Y)
            .with_limits(minimum_length - rest_length, maximum_length - rest_length)
            .with_motor(
                LinearMotor::new(MotorModel::SpringDamper {
                    frequency: suspension_frequency,
                    damping_ratio: suspension_damping,
                })
                .with_target_position(0.0)
                .with_max_force(50_000.0),
            );
        commands.spawn((
            joint,
            JointCollisionDisabled,
            SuspensionJoint,
            Name::new(format!("Independent suspension joint {}", index + 1)),
        ));

        let spin = commands
            .spawn((
                WorldAssetRoot(wheel_scene.clone()),
                WheelSpin {
                    vehicle,
                    index,
                    scale: wheel_scale,
                },
                Transform::from_scale(wheel_scale),
                GlobalTransform::default(),
                Name::new(format!("Wheel {} tire mesh", index + 1)),
            ))
            .id();
        commands.entity(wheel).add_child(spin);

        let hub = commands
            .spawn((
                WorldAssetRoot(hub_scene.clone()),
                WheelHubVisual {
                    vehicle,
                    index,
                    scale: wheel_scale,
                },
                Transform::from_scale(wheel_scale),
                GlobalTransform::default(),
                Name::new(format!("Wheel {} hub and upright", index + 1)),
            ))
            .id();
        commands.entity(wheel).add_child(hub);

        for &part in parts_for_wheel(index) {
            let scene = match part {
                SuspensionPart::Coilover => coilover_scene.clone(),
                SuspensionPart::HalfShaft => axle_scene.clone(),
                _ => link_scene.clone(),
            };
            let link = commands
                .spawn((
                    WorldAssetRoot(scene),
                    SuspensionLink {
                        vehicle,
                        index,
                        part,
                    },
                    suspension_link_transform(definition, index, center_local, part),
                    GlobalTransform::default(),
                    Visibility::Visible,
                    InheritedVisibility::default(),
                    Name::new(format!("Wheel {} {:?} link", index + 1, part)),
                ))
                .id();
            commands.entity(vehicle).add_child(link);
        }
    }
}

/// Return the motor target that makes Avian's linear-only prismatic velocity
/// error equal to the error at the two mechanical anchors.
///
/// Avian 0.8 computes the prismatic motor velocity from the two centers of
/// mass. At an off-center mount, the anchor velocity also contains
/// `angular_velocity × radius`. Setting the target to the negative of that
/// angular contribution makes the engine's velocity error the desired negative
/// anchor-relative velocity without replacing its implicit spring/damper solve.
fn suspension_motor_target(
    rotation1: Quat,
    angular1: Vec3,
    com1: Vec3,
    anchor1: Vec3,
    rotation2: Quat,
    angular2: Vec3,
    com2: Vec3,
    anchor2: Vec3,
    basis1: Quat,
    slider_axis: Vec3,
) -> f32 {
    let axis = rotation1 * basis1 * slider_axis;
    let radius1 = rotation1 * (anchor1 - com1);
    let radius2 = rotation2 * (anchor2 - com2);
    let angular_relative_velocity = (angular2.cross(radius2) - angular1.cross(radius1)).dot(axis);
    -angular_relative_velocity
}

/// Update the suspension motor compensation inside each solver substep. Avian
/// keeps the authoritative velocities and rotation deltas in `SolverBodies`
/// during the substep loop, so reading those values makes the compensation
/// exact throughout the step instead of freezing it at the start of the fixed
/// tick.
pub fn update_suspension_motor_targets_substep(
    mut joints: Query<(&mut PrismaticJoint, &SuspensionJoint)>,
    bodies: Query<
        (&Rotation, &ComputedCenterOfMass, &SolverBodyIndex),
        Or<(With<Vehicle>, With<WheelBody>)>,
    >,
    solver_bodies: Res<SolverBodies>,
) {
    for (mut joint, _) in &mut joints {
        let (Ok((rotation1, com1, index1)), Ok((rotation2, com2, index2))) =
            (bodies.get(joint.body1), bodies.get(joint.body2))
        else {
            continue;
        };
        let (Some(body1), Some(body2)) = (solver_bodies.get(*index1), solver_bodies.get(*index2))
        else {
            continue;
        };
        let (Some(anchor1), Some(anchor2), Some(basis1)) = (
            joint.local_anchor1(),
            joint.local_anchor2(),
            joint.local_basis1(),
        ) else {
            continue;
        };
        joint.motor.target_velocity = suspension_motor_target(
            body1.delta_rotation * rotation1.0,
            body1.angular_velocity,
            com1.0,
            anchor1,
            body2.delta_rotation * rotation2.0,
            body2.angular_velocity,
            com2.0,
            anchor2,
            basis1,
            joint.slider_axis,
        );
    }
}

/// Read the actual joint-driven wheel transforms into the render/state model.
/// No visual-only suspension length is integrated here: the rigid-body joint
/// is the source of truth, which prevents the old airborne/contact snap.
pub fn update_suspension_visuals(
    vehicles: Query<(&Vehicle, &Position, &Rotation)>,
    wheels: Query<(&WheelBody, &Position)>,
    mut visual_transforms: ParamSet<(
        Query<(&WheelSpin, &mut Transform)>,
        Query<(&WheelHubVisual, &mut Transform)>,
        Query<(&WheelCollisionVisual, &mut Transform)>,
        Query<(&SuspensionLink, &mut Transform)>,
    )>,
) {
    for (spin, mut transform) in &mut visual_transforms.p0() {
        let Ok((vehicle, ..)) = vehicles.get(spin.vehicle) else {
            continue;
        };
        let state = vehicle.wheels[spin.index];
        transform.rotation =
            Quat::from_rotation_y(state.steer) * Quat::from_rotation_x(-state.angle);
        transform.scale = spin.scale;
    }
    for (hub, mut transform) in &mut visual_transforms.p1() {
        let Ok((vehicle, ..)) = vehicles.get(hub.vehicle) else {
            continue;
        };
        transform.rotation = Quat::from_rotation_y(vehicle.wheels[hub.index].steer);
        transform.scale = hub.scale;
    }
    for (collision, mut transform) in &mut visual_transforms.p2() {
        let Ok((vehicle, ..)) = vehicles.get(collision.vehicle) else {
            continue;
        };
        transform.rotation = Quat::from_rotation_y(vehicle.wheels[collision.index].steer)
            * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        transform.scale = Vec3::ONE;
    }
    for (link, mut transform) in &mut visual_transforms.p3() {
        let Ok((vehicle, root_position, root_rotation)) = vehicles.get(link.vehicle) else {
            continue;
        };
        let wheel_position = wheels
            .iter()
            .find(|(wheel, _)| wheel.vehicle == link.vehicle && wheel.index == link.index)
            .map(|(_, position)| position.0)
            .unwrap_or_else(|| {
                root_position.0
                    + root_rotation.0
                        * vehicle
                            .definition
                            .wheel_center(link.index, vehicle.definition.suspension_rest_length)
            });
        let center_local = root_rotation
            .0
            .inverse()
            .mul_vec3(wheel_position - root_position.0);
        *transform =
            suspension_link_transform(&vehicle.definition, link.index, center_local, link.part);
    }
}

/// Put all four wheel bodies back on their rest mounts after a teleport,
/// inversion, or recovery.  Local joint frames remain valid because both
/// bodies are transformed together.
pub fn reset_wheel_bodies(
    mut vehicles: Query<
        (
            Entity,
            &mut Vehicle,
            &Position,
            &Rotation,
            &LinearVelocity,
            &AngularVelocity,
        ),
        (With<Vehicle>, Without<WheelBody>),
    >,
    mut wheels: Query<
        (
            &WheelBody,
            &mut Position,
            &mut Rotation,
            &mut LinearVelocity,
            &mut AngularVelocity,
            &mut Transform,
        ),
        (With<WheelBody>, Without<Vehicle>),
    >,
) {
    for (entity, mut vehicle, root_position, root_rotation, root_linear, root_angular) in
        &mut vehicles
    {
        if !vehicle.wheel_reset_pending {
            continue;
        }
        // Teleports and recovery move the chassis and all wheel bodies between
        // physics steps. Previous contact manifolds are in the old world space,
        // so the next tire-force pass must wait for a fresh narrow phase.
        vehicle.contacts_stale = true;
        for (wheel, mut position, mut rotation, mut linear, mut angular, mut transform) in
            &mut wheels
        {
            if wheel.vehicle != entity {
                continue;
            }
            let center = root_position.0
                + root_rotation.0
                    * vehicle
                        .definition
                        .wheel_center(wheel.index, vehicle.definition.suspension_rest_length);
            position.0 = center;
            transform.translation = center;
            rotation.0 = root_rotation.0;
            transform.rotation = root_rotation.0;
            linear.0 = root_linear.0 + root_angular.0.cross(center - root_position.0);
            angular.0 = root_angular.0;
            vehicle.wheels[wheel.index] = WheelState {
                suspension_length: vehicle.definition.suspension_rest_length,
                ..default()
            };
        }
        vehicle.wheel_reset_pending = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prismatic_motor_target_includes_anchor_rotation() {
        let target = suspension_motor_target(
            Quat::IDENTITY,
            Vec3::X * 2.0,
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, -1.0),
            Quat::IDENTITY,
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::Y,
            Quat::IDENTITY,
            Vec3::NEG_Y,
        );
        assert!((target + 2.0).abs() < 0.0001);

        // Avian sees a linear relative velocity of 3. The true anchor-relative
        // velocity is 5, so the compensated engine error must be -5.
        let linear_relative_velocity = 3.0;
        let angular_relative_velocity = 2.0;
        let engine_error = target - linear_relative_velocity;
        assert!(
            (engine_error + linear_relative_velocity + angular_relative_velocity).abs() < 0.0001
        );
    }

    #[test]
    fn link_transform_connects_both_endpoints() {
        let start = Vec3::new(-1.0, 0.2, 0.0);
        let end = Vec3::new(1.0, 0.8, 0.4);
        let transform = link_transform(start, end);
        let affine = transform.compute_affine();
        assert!(affine.transform_point3(Vec3::NEG_X * 0.5).distance(start) < 0.0001);
        assert!(affine.transform_point3(Vec3::X * 0.5).distance(end) < 0.0001);
    }

    #[test]
    fn prismatic_anchor_frames_coincide_at_rest() {
        let catalog = crate::content::ContentCatalog::load().unwrap();
        let definition = catalog.vehicle("dune_rattler").unwrap();
        let mount = definition.wheel_mounts()[0];
        let center = definition.wheel_center(0, definition.suspension_rest_length);
        let wheel_anchor = center + Vec3::Y * definition.suspension_rest_length;
        assert!(mount.distance(wheel_anchor) < 0.0001);
    }

    #[test]
    fn wishbone_has_two_distinct_inner_mounts() {
        let catalog = crate::content::ContentCatalog::load().unwrap();
        let definition = catalog.vehicle("dune_rattler").unwrap();
        let a = inner_wishbone_mount(definition, 0, false, true);
        let b = inner_wishbone_mount(definition, 0, false, false);
        assert!(a.distance(b) > 0.4);
    }
}
