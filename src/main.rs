mod camera;
mod content;
mod control;
mod fast_forward;
mod graphics;
mod input;
mod menu;
mod model;
mod previews;
mod screenshot;
mod softbody;
mod stress;
mod suspension;
mod terrain;
mod ui;
mod vehicle;

use std::time::Duration;

use avian3d::prelude::*;
use bevy::{
    app::ScheduleRunnerPlugin,
    camera::RenderTarget,
    gltf::{GltfPlugin, convert_coordinates::GltfConvertCoordinates},
    prelude::*,
    time::Fixed,
    window::ExitCondition,
    winit::WinitPlugin,
};

use camera::{CameraMode, spawn_camera, update_camera};
use content::{Content, ContentCatalog};
use control::{ControlSettings, apply_commands, setup_control};
use fast_forward::{FastForwardSettings, STEPS_PER_FRAME};
use graphics::{hex_color, terrain_texture};
use input::GameInput;
use menu::{FreeRoamSelection, MenuCamera, MenuRoot, MenuScreen, MenuState};
use model::{scene_handle, static_mesh_collision};
use previews::MenuPreviews;
use screenshot::{
    ScreenshotSettings, ScreenshotTarget, create_headless_target, screenshot_controls,
};
use softbody::soft_body_physics;
use stress::{StressRegistry, StressRequestQueue};
use suspension::{
    WheelBody, reset_wheel_bodies, update_suspension_motor_targets_substep,
    update_suspension_visuals,
};
use terrain::{build_terrain, height_at, terrain_collider};
use ui::{spawn_hud, update_hud};
use vehicle::{
    FIXED_HZ, Vehicle, apply_impact_requests, apply_vehicle_paint, initialize_vehicle_visuals,
    recover_vehicle, spawn_vehicle, vehicle_physics,
};

fn asset_root() -> String {
    let local = std::path::PathBuf::from("assets");
    let root = if local.is_dir() {
        local
    } else {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets")
    };
    root.canonicalize()
        .unwrap_or(root)
        .to_string_lossy()
        .into_owned()
}

#[derive(Resource)]
struct WorldActive(bool);

fn main() {
    let catalog = ContentCatalog::load().unwrap_or_else(|error| panic!("{error}"));
    let content = catalog.default_content();
    let selection = FreeRoamSelection::new(&catalog);
    let mut screenshot_settings =
        ScreenshotSettings::from_args().unwrap_or_else(|error| panic!("{error}"));
    let fast_forward = FastForwardSettings::from_args();
    if fast_forward.enabled {
        // Fast-forward is intended for automated tests. Using the schedule
        // runner without winit is what removes the real-time frame pacing.
        screenshot_settings.headless = true;
    }
    let skip_menu = screenshot_settings.skip_menu;
    let control_settings = ControlSettings::from_args().unwrap_or_else(|error| panic!("{error}"));
    let initial_camera = if screenshot_settings.start_chase {
        CameraMode::Chase
    } else {
        CameraMode::FirstPerson
    };
    let headless = screenshot_settings.headless;
    let mut window_plugin = WindowPlugin {
        primary_window: if headless {
            None
        } else {
            Some(Window {
                title: if skip_menu {
                    format!("Racetral — {}", content.map.name)
                } else {
                    "Racetral".into()
                },
                resolution: (1280, 720).into(),
                ..default()
            })
        },
        ..default()
    };
    if headless {
        // Linux/winit does not reliably support spawning an unfocused window.
        // Tests therefore use no window at all; the schedule runner and socket
        // quit command own the application lifetime instead.
        window_plugin.exit_condition = ExitCondition::DontExit;
    }
    let mut default_plugins = DefaultPlugins
        .set(AssetPlugin {
            file_path: asset_root(),
            ..default()
        })
        .set(window_plugin)
        .set(GltfPlugin {
            // Blender authors vehicles with -Y forward.  glTF's standard
            // +Z forward is rotated to Bevy's -Z forward at the scene
            // root, leaving node-local deformation spaces untouched.
            convert_coordinates: GltfConvertCoordinates {
                rotate_scene_entity: true,
                rotate_meshes: false,
            },
            ..default()
        });
    if headless {
        default_plugins = default_plugins.disable::<WinitPlugin>();
    }

    let menu_state = MenuState {
        screen: if skip_menu {
            MenuScreen::Playing
        } else {
            MenuScreen::Main
        },
        start_requested: false,
    };
    let mut app = App::new();
    app.add_plugins((default_plugins, PhysicsPlugins::default()));
    if headless {
        if fast_forward.enabled {
            // RunMode::Loop { wait: None } is the default. Do not sleep
            // between frames: each frame will run a batch of fixed ticks.
            app.add_plugins(ScheduleRunnerPlugin::default());
            info!(
                "Fast-forward mode: {} fixed steps per frame at {} Hz, without real-time sleeping",
                STEPS_PER_FRAME, FIXED_HZ
            );
        } else {
            app.add_plugins(ScheduleRunnerPlugin::run_loop(Duration::from_secs_f64(
                1.0 / 60.0,
            )));
        }
        info!("Headless mode: rendering to an off-screen image");
    }
    app.insert_resource(catalog)
        .insert_resource(content.clone())
        .insert_resource(ClearColor(hex_color(&content.map.sky_color)))
        .insert_resource(GlobalAmbientLight {
            color: hex_color(&content.map.sun_color),
            brightness: 180.0,
            ..default()
        })
        .insert_resource(initial_camera)
        .insert_resource(screenshot_settings)
        .insert_resource(ScreenshotTarget::default())
        .insert_resource(control_settings)
        .insert_resource(StressRegistry::default())
        .insert_resource(StressRequestQueue::default())
        .insert_resource(GameInput::default())
        .insert_resource(menu_state)
        .insert_resource(selection)
        .insert_resource(WorldActive(skip_menu))
        .insert_resource(Time::<Fixed>::from_hz(FIXED_HZ))
        .insert_resource(fast_forward.time_update_strategy())
        .insert_resource(SubstepCount(4))
        .add_observer(menu::handle_menu_activation)
        .add_systems(Startup, (setup, setup_control).chain())
        .add_systems(
            FixedPostUpdate,
            (
                recover_vehicle.before(PhysicsSystems::StepSimulation),
                reset_wheel_bodies
                    .after(recover_vehicle)
                    .before(vehicle_physics),
                vehicle_physics
                    .after(reset_wheel_bodies)
                    .before(PhysicsSystems::StepSimulation),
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
            wrap_vehicles.after(PhysicsSystems::Writeback),
        )
        .add_systems(FixedPostUpdate, soft_body_physics.after(wrap_vehicles))
        .add_systems(
            Update,
            (
                input::begin_frame,
                apply_commands,
                menu::update_button_style,
                start_free_roam,
                stress::apply_requests,
                initialize_vehicle_visuals,
                apply_vehicle_paint,
                update_camera,
                update_suspension_visuals,
                update_hud,
                screenshot_controls,
                exit_on_escape,
            )
                .chain(),
        )
        .run();
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    asset_server: Res<AssetServer>,
    content: Res<Content>,
    catalog: Res<ContentCatalog>,
    selection: Res<FreeRoamSelection>,
    menu: Res<MenuState>,
    screenshot_settings: Res<ScreenshotSettings>,
) {
    let render_target = if screenshot_settings.headless {
        let target = create_headless_target(&mut images);
        commands.insert_resource(ScreenshotTarget(target.clone()));
        target
    } else {
        RenderTarget::default()
    };

    let previews = if screenshot_settings.skip_menu {
        MenuPreviews::default()
    } else {
        MenuPreviews::new(&asset_server, &mut images, &catalog)
    };
    commands.insert_resource(previews.clone());

    if screenshot_settings.skip_menu {
        // Automation and debugging can bypass the menu while retaining the
        // exact same world-building path as the Start button.
        spawn_world(
            &mut commands,
            &mut meshes,
            &mut images,
            &mut materials,
            &asset_server,
            &content,
            render_target,
        );
    } else {
        menu::spawn_menu(
            &mut commands,
            render_target,
            &menu,
            &selection,
            &catalog,
            &previews,
        );
    }
}

fn start_free_roam(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    asset_server: Res<AssetServer>,
    catalog: Res<ContentCatalog>,
    selection: Res<FreeRoamSelection>,
    mut content: ResMut<Content>,
    mut menu: ResMut<MenuState>,
    mut world_active: ResMut<WorldActive>,
    mut clear_color: ResMut<ClearColor>,
    mut ambient: ResMut<GlobalAmbientLight>,
    screenshot_target: Res<ScreenshotTarget>,
) {
    if !menu.start_requested || world_active.0 {
        return;
    }
    menu.start_requested = false;
    let selected = match catalog.content(&selection.vehicle_id, &selection.track_id) {
        Ok(selected) => selected,
        Err(error) => {
            warn!("Could not start free roam: {error}");
            return;
        }
    };

    *content = selected;
    info!(
        "Starting free roam: {} on {}",
        content.vehicle.name, content.map.name
    );
    clear_color.0 = hex_color(&content.map.sky_color);
    ambient.color = hex_color(&content.map.sun_color);
    ambient.brightness = 180.0;
    menu.screen = MenuScreen::Playing;
    world_active.0 = true;

    commands.despawn_all::<With<MenuRoot>>();
    commands.despawn_all::<With<MenuCamera>>();
    spawn_world(
        &mut commands,
        &mut meshes,
        &mut images,
        &mut materials,
        &asset_server,
        &content,
        screenshot_target.0.clone(),
    );
}

fn spawn_world(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    materials: &mut Assets<StandardMaterial>,
    asset_server: &AssetServer,
    content: &Content,
    render_target: RenderTarget,
) {
    let map = &content.map;
    let geometry = build_terrain(map);
    let terrain_material = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        base_color_texture: Some(images.add(terrain_texture(&map.surface))),
        perceptual_roughness: match map.surface.texture() {
            content::TerrainTexture::Desert => 0.98,
            content::TerrainTexture::AsphaltGrid => 0.76,
        },
        ..default()
    });
    let terrain_collider = terrain_collider(&content.map, &geometry);
    let terrain_mesh = meshes.add(geometry.mesh);
    let tile_offsets = periodic_tile_offsets(map.size);

    // The car lives in the canonical [-size/2, size/2] tile. Neighbouring
    // copies provide both the ground and the visible continuation while it
    // crosses an edge, so wrapping its coordinates never exposes a cliff.
    // Handles and the collider are shared; only the entity transforms differ.
    for (tile_index, offset) in tile_offsets.iter().enumerate() {
        commands.spawn((
            RigidBody::Static,
            terrain_collider.clone(),
            Mesh3d(terrain_mesh.clone()),
            MeshMaterial3d(terrain_material.clone()),
            Transform::from_translation(Vec3::new(offset.x, 0.0, offset.y)),
            GlobalTransform::default(),
            Name::new(format!(
                "Terrain — {} — {} — tile {tile_index}",
                map.id, map.name
            )),
        ));
    }

    for (index, rock) in map.rocks.iter().enumerate() {
        let rock_x = map.wrap_x(rock.position[0]);
        let rock_z = map.wrap_z(rock.position[1]);
        let base = height_at(map, rock_x, rock_z);
        let rotation = Quat::from_euler(
            EulerRot::XYZ,
            rock.rotation[0],
            rock.rotation[1],
            rock.rotation[2],
        );
        let scene = scene_handle(asset_server, &rock.model);
        for (tile_index, offset) in tile_offsets.iter().enumerate() {
            commands.spawn((
                WorldAssetRoot(scene.clone()),
                RigidBody::Static,
                // Static props use the imported triangles, not a convex hull
                // or a hand-written primitive. Avian waits for each GLB scene
                // instance and attaches its generated colliders to mesh nodes.
                static_mesh_collision(),
                Transform::from_xyz(rock_x + offset.x, base, rock_z + offset.y)
                    .with_rotation(rotation)
                    .with_scale(Vec3::from_array(rock.scale)),
                GlobalTransform::default(),
                Visibility::Visible,
                InheritedVisibility::default(),
                Name::new(format!(
                    "Boulder {} — {} — tile {tile_index}",
                    index + 1,
                    rock.model.display()
                )),
            ));
        }
    }

    commands.spawn((
        DirectionalLight {
            illuminance: 4_200.0,
            color: hex_color(&map.sun_color),
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(35.0, 55.0, 25.0).looking_at(Vec3::ZERO, Vec3::Y),
        Name::new("Map sun"),
    ));

    let spawn_x = map.spawn[0] + content.vehicle.spawn[0];
    let spawn_z = map.spawn[1] + content.vehicle.spawn[1];
    let spawn = Vec3::new(spawn_x, height_at(map, spawn_x, spawn_z) + 1.25, spawn_z);
    spawn_vehicle(
        commands,
        asset_server,
        materials,
        content.vehicle.clone(),
        spawn,
    );
    spawn_camera(commands, content, render_target);
    spawn_hud(commands, images, content);
}

/// Return the canonical tile and its eight immediate neighbours. The camera
/// fog is capped for small maps (see `camera::fog_range`) so this finite 3×3
/// render set remains sufficient even for the smallest valid map size.
fn periodic_tile_offsets(size: f32) -> Vec<Vec2> {
    let mut offsets = Vec::with_capacity(9);
    for x in -1..=1 {
        for z in -1..=1 {
            offsets.push(Vec2::new(x as f32 * size, z as f32 * size));
        }
    }
    offsets
}

fn wrap_vehicles(
    content: Res<Content>,
    mut vehicles: Query<
        (Entity, &mut Vehicle, &mut Position, &mut Transform),
        (With<Vehicle>, Without<WheelBody>),
    >,
    mut wheels: Query<
        (Entity, &WheelBody, &mut Position, &mut Transform),
        (With<WheelBody>, Without<Vehicle>),
    >,
) {
    for (entity, mut vehicle, mut position, mut transform) in &mut vehicles {
        let original = position.0;
        let wrapped = content.map.wrap_position(original);
        let delta = wrapped - original;
        if delta.x.abs() > 0.001 || delta.z.abs() > 0.001 {
            // The previous narrow-phase manifolds still contain world-space
            // points on the old side of the seam. Let vehicle_physics skip one
            // force pass while Avian refreshes contacts and its island state.
            vehicle.contacts_stale = true;
            position.0 = wrapped;
            transform.translation = wrapped;
            // Wheel bodies are independent rigid bodies, so apply the same
            // canonical-tile translation to keep every joint connected.
            for (_, wheel, mut wheel_position, mut wheel_transform) in &mut wheels {
                if wheel.vehicle == entity {
                    wheel_position.0 += delta;
                    wheel_transform.translation += delta;
                }
            }
        }
    }
}

fn exit_on_escape(keyboard: Res<GameInput>, mut exit: MessageWriter<AppExit>) {
    if keyboard.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_moves_jointed_bodies_together_and_invalidates_contacts() {
        let catalog = ContentCatalog::load().unwrap();
        let content = catalog.content("dune_rattler", "grid_map").unwrap();
        let definition = content.vehicle.clone();
        let mut app = App::new();
        app.insert_resource(content);
        app.add_systems(Update, wrap_vehicles);

        let chassis_position = Vec3::new(161.0, 1.0, 0.0);
        let chassis = app
            .world_mut()
            .spawn((
                Vehicle::new_for_test(definition),
                Position(chassis_position),
                Transform::from_translation(chassis_position),
            ))
            .id();
        let wheel_position = chassis_position + Vec3::new(0.5, -0.6, 0.0);
        app.world_mut().spawn((
            WheelBody {
                vehicle: chassis,
                index: 0,
                collision_entity: Entity::PLACEHOLDER,
            },
            Position(wheel_position),
            Transform::from_translation(wheel_position),
        ));

        app.update();

        let expected_delta = Vec3::new(-320.0, 0.0, 0.0);
        let chassis_position = app.world().get::<Position>(chassis).unwrap().0;
        assert!(
            (chassis_position - (Vec3::new(161.0, 1.0, 0.0) + expected_delta)).length() < 0.001
        );
        let chassis_transform = app.world().get::<Transform>(chassis).unwrap();
        assert!((chassis_transform.translation - chassis_position).length() < 0.001);
        assert!(app.world().get::<Vehicle>(chassis).unwrap().contacts_stale);

        let mut wheels = app
            .world_mut()
            .query::<(&WheelBody, &Position, &Transform)>();
        let (wheel, wheel_position, wheel_transform) = wheels.single(app.world()).unwrap();
        assert_eq!(wheel.vehicle, chassis);
        let expected_wheel = Vec3::new(161.5, 0.4, 0.0) + expected_delta;
        assert!((wheel_position.0 - expected_wheel).length() < 0.001);
        assert!((wheel_transform.translation - wheel_position.0).length() < 0.001);
    }
}
