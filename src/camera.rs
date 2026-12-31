use avian3d::prelude::{Position, Rotation};
use bevy::{camera::RenderTarget, prelude::*, ui::IsDefaultUiCamera};

use crate::{content::Content, graphics::hex_color, input::GameInput, vehicle::Vehicle};

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraMode {
    #[default]
    FirstPerson,
    Chase,
}

/// The chase camera has its own follow state so it can lag behind the chassis
/// without accumulating error in the physics simulation.
#[derive(Component, Default)]
pub struct CameraRig {
    chase: ChaseFollow,
}

#[derive(Clone, Debug)]
struct ChaseFollow {
    active: bool,
    position: Vec3,
    target: Vec3,
    /// Yaw only. In particular, this never contains chassis pitch or roll.
    heading: Quat,
    vehicle_position: Vec3,
}

impl Default for ChaseFollow {
    fn default() -> Self {
        Self {
            active: false,
            position: Vec3::ZERO,
            target: Vec3::ZERO,
            heading: Quat::IDENTITY,
            vehicle_position: Vec3::ZERO,
        }
    }
}

const CHASE_DISTANCE: f32 = 7.5;
const CHASE_HEIGHT: f32 = 2.8;
const CHASE_LOOK_HEIGHT: f32 = 0.8;
// A lower response for the camera position gives a visible, comfortable lag;
// the look target follows faster so the car stays framed while accelerating.
const CHASE_POSITION_RESPONSE: f32 = 4.0;
const CHASE_TARGET_RESPONSE: f32 = 12.0;
const CHASE_HEADING_RESPONSE: f32 = 5.0;
// Do not let an inverted chassis drag the chase heading through a flip. The
// last stable heading is retained until the vehicle is right side up again.
const MIN_CHASE_HEADING_UP: f32 = 0.15;
const FOG_START: f32 = 42.0;
const FOG_END: f32 = 185.0;
// Chase camera travel plus a safety margin for the cockpit offset and follow
// lag. A 3×3 tile set covers one map width beyond the canonical tile edge.
const FOG_CAMERA_MARGIN: f32 = 16.0;

/// Keep the visible range inside the 3×3 periodic render set for small maps.
/// On the supplied 320 m map this retains the original long desert view.
fn fog_range(map_size: f32) -> (f32, f32) {
    let end = FOG_END.min((map_size - FOG_CAMERA_MARGIN).max(1.0));
    let start = FOG_START.min(end * 0.5);
    (start, end)
}

pub fn spawn_camera(commands: &mut Commands, content: &Content, target: RenderTarget) {
    let (fog_start, fog_end) = fog_range(content.map.size);
    commands.spawn((
        Camera3d::default(),
        target,
        // Image targets do not have a primary window for Bevy's default UI
        // camera lookup. This also preserves the single-camera windowed setup.
        IsDefaultUiCamera,
        CameraRig::default(),
        DistanceFog {
            color: hex_color(&content.map.fog_color),
            falloff: FogFalloff::Linear {
                start: fog_start,
                end: fog_end,
            },
            ..default()
        },
        Transform::from_xyz(0.0, 5.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
        Name::new("Player camera"),
    ));
}

fn smoothing_factor(response: f32, dt: f32) -> f32 {
    // Exponential damping is independent of the render frame rate. Unlike a
    // fixed per-frame lerp, it feels the same at 30, 60, or 120 FPS.
    1.0 - (-response * dt.max(0.0)).exp()
}

fn damp(current: Vec3, target: Vec3, response: f32, dt: f32) -> Vec3 {
    current.lerp(target, smoothing_factor(response, dt))
}

fn yaw_from_rotation(rotation: Quat, fallback: Quat) -> Quat {
    let forward = rotation * Vec3::NEG_Z;
    let horizontal = Vec3::new(forward.x, 0.0, forward.z);
    if horizontal.length_squared() < 0.0001 {
        // A vertically pitched vehicle has no meaningful horizontal heading.
        fallback
    } else {
        Quat::from_rotation_y((-horizontal.x).atan2(-horizontal.z))
    }
}

fn chase_eye(position: Vec3, heading: Quat) -> Vec3 {
    // The vehicle forward axis is -Z. Projecting the heading onto the world
    // XZ plane keeps the camera behind the car without copying its pitch/roll.
    position + Vec3::Y * CHASE_HEIGHT - heading * Vec3::NEG_Z * CHASE_DISTANCE
}

fn wrapped_delta(delta: Vec3, map_size: f32) -> Vec3 {
    if !map_size.is_finite() || map_size <= 0.0 {
        return delta;
    }
    let half = map_size * 0.5;
    Vec3::new(
        (delta.x + half).rem_euclid(map_size) - half,
        delta.y,
        (delta.z + half).rem_euclid(map_size) - half,
    )
}

impl ChaseFollow {
    fn reset(&mut self, position: Vec3, rotation: Quat) {
        self.heading = yaw_from_rotation(rotation, Quat::IDENTITY);
        self.position = chase_eye(position, self.heading);
        self.target = position + Vec3::Y * CHASE_LOOK_HEIGHT;
        self.vehicle_position = position;
        self.active = true;
    }

    fn update(&mut self, position: Vec3, rotation: Quat, dt: f32, map_size: Option<f32>) {
        if !self.active {
            self.reset(position, rotation);
            return;
        }

        // A wrapped vehicle jumps by a map width in one physics tick. Move
        // the follow state by the same jump, then damp only the small local
        // motion; otherwise the camera would streak across the entire map.
        let frame_delta = position - self.vehicle_position;
        if let Some(map_size) = map_size {
            let correction = frame_delta - wrapped_delta(frame_delta, map_size);
            self.position += correction;
            self.target += correction;
        }
        self.vehicle_position = position;

        let up = rotation * Vec3::Y;
        let desired_heading = if up.y > MIN_CHASE_HEADING_UP {
            yaw_from_rotation(rotation, self.heading)
        } else {
            self.heading
        };
        self.heading = self
            .heading
            .slerp(
                desired_heading,
                smoothing_factor(CHASE_HEADING_RESPONSE, dt),
            )
            .normalize();

        let desired_eye = chase_eye(position, self.heading);
        self.position = damp(self.position, desired_eye, CHASE_POSITION_RESPONSE, dt);
        let desired_target = position + Vec3::Y * CHASE_LOOK_HEIGHT;
        self.target = damp(self.target, desired_target, CHASE_TARGET_RESPONSE, dt);
    }
}

fn chase_transform(follow: &ChaseFollow) -> Transform {
    Transform::from_translation(follow.position).looking_at(follow.target, Vec3::Y)
}

pub fn update_camera(
    keyboard: Res<GameInput>,
    time: Res<Time>,
    content: Res<Content>,
    mut mode: ResMut<CameraMode>,
    vehicles: Query<(&Vehicle, &Position, &Rotation)>,
    mut cameras: Query<(&mut CameraRig, &mut Transform)>,
) {
    if keyboard.just_pressed(KeyCode::KeyC) {
        *mode = match *mode {
            CameraMode::FirstPerson => CameraMode::Chase,
            CameraMode::Chase => CameraMode::FirstPerson,
        };
    }
    let Ok((_vehicle, position, rotation)) = vehicles.single() else {
        return;
    };
    let position = position.0;
    let rotation = rotation.0;
    for (mut rig, mut transform) in &mut cameras {
        match *mode {
            CameraMode::FirstPerson => {
                rig.chase.active = false;
                // Centered cockpit view inside the open cabin.  The imported
                // vehicle uses -Z forward; keep the windshield and hood ahead
                // of the camera rather than placing it over the bull bar.
                let eye = position + rotation * Vec3::new(0.0, 0.90, 0.35);
                transform.translation = eye;
                transform.rotation = rotation * Quat::from_rotation_x(-0.08);
                transform.scale = Vec3::ONE;
            }
            CameraMode::Chase => {
                rig.chase.update(
                    position,
                    rotation,
                    time.delta_secs(),
                    Some(content.map.size),
                );
                *transform = chase_transform(&rig.chase);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_upright(transform: &Transform) {
        let right = transform.rotation * Vec3::X;
        let up = transform.rotation * Vec3::Y;
        assert!(
            right.y.abs() < 0.0001,
            "camera right axis must be horizontal"
        );
        assert!(up.y > 0.0, "camera must not turn upside down");
    }

    #[test]
    fn chase_camera_is_centered_behind_the_car() {
        let car = Vec3::new(2.0, 1.0, 3.0);
        let mut follow = ChaseFollow::default();
        follow.reset(car, Quat::IDENTITY);
        let transform = chase_transform(&follow);

        assert!((follow.position.x - car.x).abs() < 0.0001);
        assert!(follow.position.z > car.z);
        assert_upright(&transform);
    }

    #[test]
    fn chase_camera_does_not_roll_with_the_chassis() {
        let car = Vec3::new(2.0, 1.0, 3.0);
        let yaw = Quat::from_rotation_y(0.7);
        let mut follow = ChaseFollow::default();
        follow.reset(car, yaw);
        let baseline = chase_transform(&follow);

        for angle in [0.8, std::f32::consts::FRAC_PI_2, std::f32::consts::PI] {
            let rolled = yaw * Quat::from_rotation_z(angle);
            follow.update(car, rolled, 1.0 / 60.0, None);
            let transform = chase_transform(&follow);
            assert_upright(&transform);
            assert!(transform.rotation.dot(baseline.rotation).abs() > 0.9999);
        }
    }

    #[test]
    fn chase_position_is_soft_and_settles() {
        let mut follow = ChaseFollow::default();
        follow.reset(Vec3::ZERO, Quat::IDENTITY);
        let initial = follow.position;
        let moved_car = Vec3::new(10.0, 0.0, 0.0);
        let desired_eye = chase_eye(moved_car, Quat::IDENTITY);

        follow.update(moved_car, Quat::IDENTITY, 1.0 / 60.0, None);
        let after_one_frame = follow.position;
        assert!(after_one_frame.x > initial.x);
        assert!(after_one_frame.x < desired_eye.x);
        assert!(after_one_frame.distance(desired_eye) > 1.0);

        for _ in 0..300 {
            follow.update(moved_car, Quat::IDENTITY, 1.0 / 60.0, None);
        }
        assert!(follow.position.distance(desired_eye) < 0.05);
    }

    #[test]
    fn chase_camera_wraps_with_the_car() {
        let mut follow = ChaseFollow::default();
        follow.reset(Vec3::new(49.0, 0.0, 0.0), Quat::IDENTITY);

        follow.update(
            Vec3::new(-49.0, 0.0, 0.0),
            Quat::IDENTITY,
            1.0 / 60.0,
            Some(100.0),
        );

        let car = Vec3::new(-49.0, 0.0, 0.0);
        assert!((follow.position.x - car.x).abs() < 5.0);
        assert!((follow.target.x - car.x).abs() < 5.0);
        assert!(follow.position.x < -40.0);
        assert!(follow.target.x < -40.0);
    }

    #[test]
    fn fog_range_preserves_the_supplied_map_and_covers_small_maps() {
        assert_eq!(fog_range(320.0), (42.0, 185.0));
        for size in [32.0, 64.0, 100.0, 320.0] {
            let (start, end) = fog_range(size);
            assert!(start < end);
            // Even with the camera margin outside the canonical tile, the
            // fully fogged range ends before the outer 3×3 tile boundary.
            assert!(size * 0.5 + FOG_CAMERA_MARGIN + end <= size * 1.5 + 0.001);
        }
    }

    #[test]
    fn chase_damping_is_frame_rate_independent() {
        let car = Vec3::new(4.0, 2.0, -3.0);
        let mut at_60_hz = ChaseFollow::default();
        let mut at_30_hz = ChaseFollow::default();
        at_60_hz.reset(Vec3::ZERO, Quat::IDENTITY);
        at_30_hz.reset(Vec3::ZERO, Quat::IDENTITY);

        for _ in 0..60 {
            at_60_hz.update(car, Quat::IDENTITY, 1.0 / 60.0, None);
        }
        for _ in 0..30 {
            at_30_hz.update(car, Quat::IDENTITY, 1.0 / 30.0, None);
        }

        assert!(at_60_hz.position.distance(at_30_hz.position) < 0.0001);
        assert!(at_60_hz.target.distance(at_30_hz.target) < 0.0001);
    }
}
