use avian3d::prelude::{Position, Rotation};
use bevy::{camera::RenderTarget, prelude::*, ui::IsDefaultUiCamera};

use crate::{content::Content, graphics::hex_color, input::GameInput, vehicle::Vehicle};

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraMode {
    #[default]
    FirstPerson,
    Chase,
}

#[derive(Component)]
pub struct CameraRig;

pub fn spawn_camera(commands: &mut Commands, content: &Content, target: RenderTarget) {
    commands.spawn((
        Camera3d::default(),
        target,
        // Image targets do not have a primary window for Bevy's default UI
        // camera lookup. This also preserves the single-camera windowed setup.
        IsDefaultUiCamera,
        CameraRig,
        DistanceFog {
            color: hex_color(&content.map.fog_color),
            falloff: FogFalloff::Linear {
                start: 42.0,
                end: 185.0,
            },
            ..default()
        },
        Transform::from_xyz(0.0, 5.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
        Name::new("Player camera"),
    ));
}

pub fn update_camera(
    keyboard: Res<GameInput>,
    mut mode: ResMut<CameraMode>,
    vehicles: Query<(&Vehicle, &Position, &Rotation)>,
    mut cameras: Query<(&CameraRig, &mut Transform)>,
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
    for (_rig, mut transform) in &mut cameras {
        match *mode {
            CameraMode::FirstPerson => {
                // Centered cockpit view inside the open cabin.  The imported
                // vehicle uses -Z forward; keep the windshield and hood ahead
                // of the camera rather than placing it over the bull bar.
                let eye = position + rotation * Vec3::new(0.0, 0.90, 0.35);
                transform.translation = eye;
                transform.rotation = rotation * Quat::from_rotation_x(-0.08);
                transform.scale = Vec3::ONE;
            }
            CameraMode::Chase => {
                // A slight rear three-quarter offset keeps the imported
                // bodywork and reusable wheels readable while driving.
                let eye = position + rotation * Vec3::new(4.0, 3.0, 7.4);
                let target = position + rotation * Vec3::new(0.0, 0.25, -1.0);
                *transform =
                    Transform::from_translation(eye).looking_at(target, rotation * Vec3::Y);
            }
        }
    }
}
