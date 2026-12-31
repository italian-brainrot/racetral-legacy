use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::{FileTypeExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Mutex,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

use avian3d::prelude::{AngularVelocity, LinearVelocity, Position, Rotation};
use bevy::prelude::*;

use crate::{
    camera::CameraMode,
    content::{Content, ContentCatalog},
    input::GameInput,
    menu::{self, FreeRoamSelection, MenuAction, MenuRequest, MenuState},
    previews::MenuPreviews,
    screenshot::{ScreenshotTarget, request_screenshot},
    stress::{self, StressCommand, StressObject, StressRequest, StressRequestQueue},
    suspension::WheelBody,
    terrain::height_at,
    vehicle::Vehicle,
};

#[derive(Resource, Clone, Debug, Default)]
pub struct ControlSettings {
    pub socket_path: Option<PathBuf>,
}

impl ControlSettings {
    pub fn from_args() -> Result<Self, String> {
        let mut settings = Self::default();
        let mut args = env::args().skip(1);
        while let Some(argument) = args.next() {
            match argument.as_str() {
                "--control-socket" => {
                    let path = args
                        .next()
                        .ok_or_else(|| "--control-socket requires a socket path".to_string())?;
                    settings.socket_path = Some(PathBuf::from(path));
                }
                // These options have values, but are parsed by the screenshot
                // options module. Skip them while looking for the socket flag.
                "--screenshot-path" | "--screenshot-delay" => {
                    args.next();
                }
                _ => {}
            }
        }
        Ok(settings)
    }
}

#[derive(Resource)]
pub struct ControlChannel {
    receiver: Mutex<Receiver<ControlMessage>>,
    pub socket_path: PathBuf,
}

struct ControlMessage {
    command: ControlCommand,
    response: Option<Sender<String>>,
}

#[derive(Debug)]
enum ControlCommand {
    SetKey(KeyCode, bool),
    Tap(KeyCode),
    Throttle(f32),
    Steer(f32),
    Brake(f32),
    Handbrake(bool),
    Camera(CameraCommand),
    Recover,
    Invert,
    Roll { angle: f32, height: f32 },
    Teleport { x: f32, z: f32, yaw: f32 },
    Menu(MenuRequest),
    Stress(StressCommand),
    Screenshot(PathBuf),
    Status,
    Quit,
}

#[derive(Clone, Copy, Debug)]
enum CameraCommand {
    FirstPerson,
    Chase,
    Toggle,
}

impl ControlChannel {
    pub fn bind(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create control socket directory: {error}"))?;
        }
        if path.exists() {
            let metadata = fs::symlink_metadata(path)
                .map_err(|error| format!("cannot inspect control socket path: {error}"))?;
            if !metadata.file_type().is_socket() {
                return Err(format!(
                    "refusing to replace non-socket file: {}",
                    path.display()
                ));
            }
            if UnixStream::connect(path).is_ok() {
                return Err(format!(
                    "control socket is already in use: {}",
                    path.display()
                ));
            }
            fs::remove_file(path)
                .map_err(|error| format!("cannot remove stale control socket: {error}"))?;
        }
        let listener = UnixListener::bind(path)
            .map_err(|error| format!("cannot bind control socket {}: {error}", path.display()))?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("cannot secure control socket: {error}"))?;
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => {
                        let sender = sender.clone();
                        thread::spawn(move || handle_client(stream, sender));
                    }
                    Err(error) => error!("control socket accept error: {error}"),
                }
            }
        });
        Ok(Self {
            receiver: Mutex::new(receiver),
            socket_path: path.to_path_buf(),
        })
    }
}

impl Drop for ControlChannel {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket_path);
    }
}

fn handle_client(stream: UnixStream, sender: Sender<ControlMessage>) {
    let mut writer = match stream.try_clone() {
        Ok(writer) => writer,
        Err(error) => {
            error!("control client clone error: {error}");
            return;
        }
    };
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        let line = match line {
            Ok(line) => line,
            Err(error) => {
                error!("control client read error: {error}");
                return;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let command = match parse_command(&line) {
            Ok(command) => command,
            Err(error) => {
                let _ = writeln!(writer, "error {error}");
                let _ = writer.flush();
                continue;
            }
        };
        let is_stress = matches!(&command, ControlCommand::Stress(_));
        let waits_for_response = is_stress || matches!(&command, ControlCommand::Status);
        let (response_sender, response_receiver) = mpsc::channel();
        let message = ControlMessage {
            command,
            response: waits_for_response.then_some(response_sender),
        };
        if sender.send(message).is_err() {
            return;
        }
        if waits_for_response {
            let response = response_receiver
                .recv_timeout(if is_stress {
                    Duration::from_secs(30)
                } else {
                    Duration::from_secs(2)
                })
                .unwrap_or_else(|_| "error command response timed out".into());
            let _ = writeln!(writer, "{response}");
            let _ = writer.flush();
        } else {
            let _ = writeln!(writer, "ok");
            let _ = writer.flush();
        }
    }
}

fn parse_command(line: &str) -> Result<ControlCommand, String> {
    if stress::is_command(line) {
        return Ok(ControlCommand::Stress(stress::parse_command(line)?));
    }
    let mut parts = line.split_whitespace();
    let command = parts.next().unwrap_or_default();
    match command {
        "throttle" => Ok(ControlCommand::Throttle(parse_unit(
            parts.next(),
            -1.0,
            1.0,
        )?)),
        "steer" => Ok(ControlCommand::Steer(parse_unit(parts.next(), -1.0, 1.0)?)),
        "brake" => Ok(ControlCommand::Brake(parse_unit(parts.next(), 0.0, 1.0)?)),
        "handbrake" => Ok(ControlCommand::Handbrake(parse_bool(parts.next())?)),
        "camera" => {
            let mode = parts.next().unwrap_or("toggle").to_ascii_lowercase();
            match mode.as_str() {
                "first" | "firstperson" | "first-person" => {
                    Ok(ControlCommand::Camera(CameraCommand::FirstPerson))
                }
                "chase" => Ok(ControlCommand::Camera(CameraCommand::Chase)),
                "toggle" => Ok(ControlCommand::Camera(CameraCommand::Toggle)),
                _ => Err("camera must be first, chase, or toggle".into()),
            }
        }
        "recover" | "flip" => Ok(ControlCommand::Recover),
        "invert" | "upside-down" => Ok(ControlCommand::Invert),
        "roll" => {
            let angle = parse_finite(parts.next(), "angle")?;
            let height = match parts.next() {
                Some(value) => parse_finite(Some(value), "height")?,
                None => 2.5,
            };
            if parts.next().is_some() || height <= 0.0 {
                return Err("roll expects an angle and optional positive height".into());
            }
            Ok(ControlCommand::Roll { angle, height })
        }
        "teleport" => {
            let x = parse_finite(parts.next(), "x")?;
            let z = parse_finite(parts.next(), "z")?;
            let yaw = match parts.next() {
                Some(value) => parse_finite(Some(value), "yaw")?,
                None => 0.0,
            };
            if parts.next().is_some() {
                return Err("teleport expects x, z, and optional yaw".into());
            }
            Ok(ControlCommand::Teleport { x, z, yaw })
        }
        "menu" => parse_menu_command(parts),
        "screenshot" => {
            let path = parts
                .next()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("screenshots/programmatic.png"));
            Ok(ControlCommand::Screenshot(path))
        }
        "status" => Ok(ControlCommand::Status),
        "quit" | "exit" => Ok(ControlCommand::Quit),
        "key" => {
            let key = parse_key(parts.next().ok_or("key requires a key name")?)?;
            match parts.next().unwrap_or("tap").to_ascii_lowercase().as_str() {
                "down" | "press" => Ok(ControlCommand::SetKey(key, true)),
                "up" | "release" => Ok(ControlCommand::SetKey(key, false)),
                "tap" => Ok(ControlCommand::Tap(key)),
                _ => Err("key action must be down, up, or tap".into()),
            }
        }
        _ => Err(format!("unknown command: {command}")),
    }
}

fn parse_menu_command(mut parts: std::str::SplitWhitespace<'_>) -> Result<ControlCommand, String> {
    let action = parts
        .next()
        .ok_or_else(|| "menu requires an action, car ID, or track ID".to_string())?
        .to_ascii_lowercase();
    let request = match action.as_str() {
        "free-roam" | "free_roam" | "free" => MenuRequest::Action(MenuAction::FreeRoam),
        "back" | "main" => MenuRequest::Action(MenuAction::Back),
        "start" | "drive" | "go" => MenuRequest::Action(MenuAction::Start),
        "car" | "vehicle" => MenuRequest::SelectVehicle(
            parts
                .next()
                .ok_or_else(|| "menu car requires a vehicle ID".to_string())?
                .to_owned(),
        ),
        "track" | "map" => MenuRequest::SelectTrack(
            parts
                .next()
                .ok_or_else(|| "menu track requires a track ID".to_string())?
                .to_owned(),
        ),
        "prev-car" | "previous-car" | "prev-vehicle" | "previous-vehicle" => {
            MenuRequest::Action(MenuAction::PreviousVehicle)
        }
        "next-car" | "next-vehicle" => MenuRequest::Action(MenuAction::NextVehicle),
        "prev-track" | "previous-track" | "prev-map" | "previous-map" => {
            MenuRequest::Action(MenuAction::PreviousTrack)
        }
        "next-track" | "next-map" => MenuRequest::Action(MenuAction::NextTrack),
        _ => return Err(format!("unknown menu action: {action}")),
    };
    if parts.next().is_some() {
        return Err("menu command has unexpected extra arguments".into());
    }
    Ok(ControlCommand::Menu(request))
}

fn parse_finite(value: Option<&str>, name: &str) -> Result<f32, String> {
    let value = value
        .ok_or_else(|| format!("missing {name}"))?
        .parse::<f32>()
        .map_err(|_| format!("invalid {name}: expected a number"))?;
    if !value.is_finite() {
        return Err(format!("{name} must be finite"));
    }
    Ok(value)
}

fn parse_unit(value: Option<&str>, minimum: f32, maximum: f32) -> Result<f32, String> {
    let value = value
        .ok_or("missing numeric value")?
        .parse::<f32>()
        .map_err(|_| "invalid numeric value".to_string())?;
    if !value.is_finite() || value < minimum || value > maximum {
        return Err(format!("value must be between {minimum} and {maximum}"));
    }
    Ok(value)
}

fn parse_bool(value: Option<&str>) -> Result<bool, String> {
    match value.unwrap_or("1").to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Ok(true),
        "0" | "false" | "off" | "no" => Ok(false),
        _ => Err("expected 0/1, true/false, on/off, or yes/no".into()),
    }
}

fn parse_key(value: &str) -> Result<KeyCode, String> {
    match value.to_ascii_lowercase().as_str() {
        "w" | "keyw" => Ok(KeyCode::KeyW),
        "a" | "keya" => Ok(KeyCode::KeyA),
        "s" | "keys" => Ok(KeyCode::KeyS),
        "d" | "keyd" => Ok(KeyCode::KeyD),
        "c" | "keyc" => Ok(KeyCode::KeyC),
        "r" | "keyr" => Ok(KeyCode::KeyR),
        "space" | "spacebar" => Ok(KeyCode::Space),
        "f2" => Ok(KeyCode::F2),
        "f12" => Ok(KeyCode::F12),
        "escape" | "esc" => Ok(KeyCode::Escape),
        "arrowup" | "up" => Ok(KeyCode::ArrowUp),
        "arrowdown" | "down" => Ok(KeyCode::ArrowDown),
        "arrowleft" | "left" => Ok(KeyCode::ArrowLeft),
        "arrowright" | "right" => Ok(KeyCode::ArrowRight),
        _ => Err(format!("unsupported key: {value}")),
    }
}

pub fn setup_control(mut commands: Commands, settings: Res<ControlSettings>) {
    let Some(path) = settings.socket_path.clone() else {
        return;
    };
    match ControlChannel::bind(&path) {
        Ok(channel) => {
            info!("Programmatic control listening on {}", path.display());
            commands.insert_resource(channel);
        }
        Err(error) => error!("{error}"),
    }
}

pub fn apply_commands(
    mut commands: Commands,
    channel: Option<Res<ControlChannel>>,
    mut stress_requests: ResMut<StressRequestQueue>,
    mut input: ResMut<GameInput>,
    mut camera: ResMut<CameraMode>,
    content: Res<Content>,
    catalog: Res<ContentCatalog>,
    mut menu: ResMut<MenuState>,
    mut selection: ResMut<FreeRoamSelection>,
    previews: Res<MenuPreviews>,
    screenshot_target: Res<ScreenshotTarget>,
    mut vehicles: Query<
        (
            Entity,
            &mut Vehicle,
            &mut Position,
            &mut Rotation,
            &mut LinearVelocity,
            &mut AngularVelocity,
            &mut Transform,
            Option<&StressObject>,
        ),
        (With<Vehicle>, Without<WheelBody>),
    >,
    wheels: Query<(&WheelBody, &Position, &Rotation), (With<WheelBody>, Without<Vehicle>)>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(channel) = channel else {
        return;
    };
    let messages = {
        let receiver = channel.receiver.lock().unwrap();
        let mut messages = Vec::new();
        while let Ok(message) = receiver.try_recv() {
            messages.push(message);
        }
        messages
    };
    for message in messages {
        let ControlMessage { command, response } = message;
        match command {
            ControlCommand::SetKey(key, pressed) => input.set_programmatic(key, pressed),
            ControlCommand::Tap(key) => input.tap_programmatic(key),
            ControlCommand::Throttle(value) => input.set_throttle(value),
            ControlCommand::Steer(value) => input.set_steering(value),
            ControlCommand::Brake(value) => input.set_brake(value),
            ControlCommand::Handbrake(value) => input.set_handbrake(value),
            ControlCommand::Camera(command) => {
                *camera = match command {
                    CameraCommand::FirstPerson => CameraMode::FirstPerson,
                    CameraCommand::Chase => CameraMode::Chase,
                    CameraCommand::Toggle => match *camera {
                        CameraMode::FirstPerson => CameraMode::Chase,
                        CameraMode::Chase => CameraMode::FirstPerson,
                    },
                };
            }
            ControlCommand::Recover => input.tap_programmatic(KeyCode::KeyR),
            ControlCommand::Invert => {
                // Direct physics-state control for headless collision tests and
                // for checking the recovery flow without window key events.
                for (
                    _,
                    mut vehicle,
                    mut position,
                    mut rotation,
                    mut linear,
                    mut angular,
                    mut transform,
                    ..,
                ) in &mut vehicles
                {
                    vehicle.impact = None;
                    vehicle.wheel_reset_pending = true;
                    rotation.0 *= Quat::from_rotation_x(std::f32::consts::PI);
                    position.0.y += 1.0;
                    transform.translation = position.0;
                    transform.rotation = rotation.0;
                    linear.0 = Vec3::ZERO;
                    angular.0 = Vec3::ZERO;
                }
            }
            ControlCommand::Roll { angle, height } => {
                // Place the chassis at a repeatable roll angle for suspension
                // and sideways-impact regression tests.
                for (
                    _,
                    mut vehicle,
                    mut position,
                    mut rotation,
                    mut linear,
                    mut angular,
                    mut transform,
                    ..,
                ) in &mut vehicles
                {
                    vehicle.impact = None;
                    vehicle.wheel_reset_pending = true;
                    vehicle.forward_speed = 0.0;
                    vehicle.speed = 0.0;
                    position.0.y = height_at(&content.map, position.0.x, position.0.z) + height;
                    rotation.0 = Quat::from_rotation_z(angle);
                    transform.translation = position.0;
                    transform.rotation = rotation.0;
                    linear.0 = Vec3::ZERO;
                    angular.0 = Vec3::ZERO;
                }
            }
            ControlCommand::Teleport { x, z, yaw } => {
                // Place the car on the analytic terrain for repeatable
                // headless collision and screenshot tests.
                let y = height_at(&content.map, x, z) + 1.25;
                for (
                    _,
                    mut vehicle,
                    mut position,
                    mut rotation,
                    mut linear,
                    mut angular,
                    mut transform,
                    ..,
                ) in &mut vehicles
                {
                    vehicle.impact = None;
                    vehicle.wheel_reset_pending = true;
                    vehicle.forward_speed = 0.0;
                    vehicle.speed = 0.0;
                    position.0 = Vec3::new(x, y, z);
                    rotation.0 = Quat::from_rotation_y(yaw);
                    transform.translation = position.0;
                    transform.rotation = rotation.0;
                    linear.0 = Vec3::ZERO;
                    angular.0 = Vec3::ZERO;
                }
            }
            ControlCommand::Stress(request) => {
                stress_requests.push(StressRequest {
                    command: request,
                    response,
                });
            }
            ControlCommand::Menu(request) => {
                menu::apply_menu_request(
                    request,
                    &mut commands,
                    &mut menu,
                    &mut selection,
                    &catalog,
                    &previews,
                );
            }
            ControlCommand::Screenshot(path) => {
                request_screenshot(&mut commands, path, &screenshot_target);
            }
            ControlCommand::Status => {
                if let Some(response) = response {
                    let mut player = vehicles.iter_mut().find(|item| item.7.is_none());
                    if player.is_none() {
                        player = vehicles.iter_mut().next();
                    }
                    let status = if let Some((entity, vehicle, position, rotation, ..)) = player {
                        let lengths = vehicle
                            .wheels
                            .iter()
                            .map(|wheel| {
                                format!(
                                    "{:.3}{}/L{:.0}/W{:.1}",
                                    wheel.suspension_length,
                                    if wheel.contact { "C" } else { "-" },
                                    wheel.load,
                                    wheel.omega
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(",");
                        let wheel_positions = wheels
                            .iter()
                            .filter(|(wheel, _, _)| wheel.vehicle == entity)
                            .map(|(wheel, position, rotation)| {
                                format!(
                                    "{}:{:.2},{:.2},{:.2}/q{:.2},{:.2},{:.2},{:.2}",
                                    wheel.index,
                                    position.0.x,
                                    position.0.y,
                                    position.0.z,
                                    rotation.0.x,
                                    rotation.0.y,
                                    rotation.0.z,
                                    rotation.0.w
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(",");
                        format!(
                            "ok speed={:.2} x={:.2} y={:.2} z={:.2} gear={} screen={} vehicle={} track={} susp={} wheel_pos={} root_q={:.2},{:.2},{:.2},{:.2}",
                            vehicle.speed,
                            position.0.x,
                            position.0.y,
                            position.0.z,
                            if vehicle.reverse { "R" } else { "D" },
                            menu.screen.as_str(),
                            selection.vehicle_id,
                            selection.track_id,
                            lengths,
                            wheel_positions,
                            rotation.0.x,
                            rotation.0.y,
                            rotation.0.z,
                            rotation.0.w
                        )
                    } else {
                        format!(
                            "ok screen={} vehicle={} track={}",
                            menu.screen.as_str(),
                            selection.vehicle_id,
                            selection.track_id
                        )
                    };
                    let _ = response.send(status);
                }
            }
            ControlCommand::Quit => {
                exit.write(AppExit::Success);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_programmatic_commands() {
        assert!(matches!(
            parse_command("throttle 0.75"),
            Ok(ControlCommand::Throttle(0.75))
        ));
        assert!(matches!(
            parse_command("camera chase"),
            Ok(ControlCommand::Camera(CameraCommand::Chase))
        ));
        assert!(parse_command("steer 4").is_err());
        assert!(parse_key("w").is_ok());
        assert!(matches!(
            parse_command("invert"),
            Ok(ControlCommand::Invert)
        ));
        assert!(matches!(
            parse_command("roll 1.4 3.0"),
            Ok(ControlCommand::Roll { angle, height })
                if (angle - 1.4).abs() < 0.0001 && (height - 3.0).abs() < 0.0001
        ));
        assert!(parse_command("roll nope").is_err());
        assert!(matches!(
            parse_command("teleport -24 -10 0.5"),
            Ok(ControlCommand::Teleport { x, z, yaw })
                if (x + 24.0).abs() < 0.001 && (z + 10.0).abs() < 0.001 && (yaw - 0.5).abs() < 0.001
        ));
        assert!(parse_command("teleport 0 nope").is_err());
        assert!(matches!(
            parse_command("menu free-roam"),
            Ok(ControlCommand::Menu(MenuRequest::Action(
                MenuAction::FreeRoam
            )))
        ));
        assert!(matches!(
            parse_command("menu car dune_rattler"),
            Ok(ControlCommand::Menu(MenuRequest::SelectVehicle(id))) if id == "dune_rattler"
        ));
        assert!(matches!(
            parse_command("menu track red_dunes"),
            Ok(ControlCommand::Menu(MenuRequest::SelectTrack(id))) if id == "red_dunes"
        ));
        assert!(parse_command("menu car").is_err());
        assert!(parse_command("menu start now").is_err());
        assert!(matches!(
            parse_command("spawn cuboid 0 5 0 1 1 1 dynamic"),
            Ok(ControlCommand::Stress(StressCommand::Spawn(_)))
        ));
        assert!(matches!(
            parse_command("force box 10 0 0"),
            Ok(ControlCommand::Stress(StressCommand::Force(_)))
        ));
    }
}
