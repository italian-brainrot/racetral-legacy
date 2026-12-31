use std::{env, fs, path::PathBuf};

use bevy::{
    asset::RenderAssetUsages,
    camera::RenderTarget,
    prelude::*,
    render::{
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
};

use crate::input::GameInput;

/// The render target used by both the camera and screenshot requests.
///
/// Windowed mode uses the primary window. Headless mode replaces this with an
/// off-screen image during startup, so no OS window is needed for either path.
#[derive(Resource, Clone, Debug, Default)]
pub struct ScreenshotTarget(pub RenderTarget);

/// Create the off-screen target used by `--headless`.
pub fn create_headless_target(images: &mut Assets<Image>) -> RenderTarget {
    let mut image = Image::new_target_texture(1280, 720, TextureFormat::Rgba8UnormSrgb, None);
    image.asset_usage = RenderAssetUsages::RENDER_WORLD;
    let handle = images.add(image);
    RenderTarget::Image(handle.into())
}

/// Screenshot capture is performed by Bevy's render-world GPU readback. It does
/// not use xdotool, ffmpeg, or any window-manager capture API, and it does not
/// require keyboard focus when requested through the command line.
#[derive(Resource, Debug)]
pub struct ScreenshotSettings {
    pub headless: bool,
    /// Start directly in free roam with the first catalog entries. This is
    /// useful for existing gameplay automation; normal launches show the menu.
    pub skip_menu: bool,
    pub output_dir: PathBuf,
    pub auto_output: Option<PathBuf>,
    pub auto_capture: bool,
    pub exit_after_capture: bool,
    pub start_chase: bool,
    pub auto_delay_frames: u32,
    pub auto_requested: bool,
    pub frames: u32,
    pub counter: u32,
}

impl Default for ScreenshotSettings {
    fn default() -> Self {
        Self {
            headless: false,
            skip_menu: false,
            output_dir: PathBuf::from("screenshots"),
            auto_output: None,
            auto_capture: false,
            exit_after_capture: false,
            start_chase: false,
            auto_delay_frames: 120,
            auto_requested: false,
            frames: 0,
            counter: 0,
        }
    }
}

impl ScreenshotSettings {
    pub fn from_args() -> Result<Self, String> {
        let mut settings = Self::default();
        let mut args = env::args().skip(1);
        while let Some(argument) = args.next() {
            match argument.as_str() {
                "--headless" => settings.headless = true,
                "--skip-menu" | "--free-roam" => settings.skip_menu = true,
                // Parsed by `fast_forward::FastForwardSettings`.
                "--fast-forward" => {}
                "--screenshot" => {
                    settings.auto_capture = true;
                    settings.exit_after_capture = true;
                }
                "--chase" => settings.start_chase = true,
                "--screenshot-delay" => {
                    let frames = args
                        .next()
                        .ok_or_else(|| "--screenshot-delay requires a frame count".to_string())?
                        .parse::<u32>()
                        .map_err(|_| {
                            "--screenshot-delay must be a non-negative integer".to_string()
                        })?;
                    settings.auto_delay_frames = frames;
                }
                "--control-socket" => {
                    args.next()
                        .ok_or_else(|| "--control-socket requires a socket path".to_string())?;
                }
                "--screenshot-path" => {
                    let path = args
                        .next()
                        .ok_or_else(|| "--screenshot-path requires a PNG path".to_string())?;
                    settings.auto_output = Some(PathBuf::from(path));
                    settings.auto_capture = true;
                    settings.exit_after_capture = true;
                }
                _ => return Err(format!("unknown argument: {argument}")),
            }
        }
        Ok(settings)
    }
}

pub fn screenshot_controls(
    mut commands: Commands,
    keyboard: Res<GameInput>,
    mut settings: ResMut<ScreenshotSettings>,
    target: Res<ScreenshotTarget>,
) {
    settings.frames = settings.frames.saturating_add(1);
    let manual = keyboard.just_pressed(KeyCode::F2) || keyboard.just_pressed(KeyCode::F12);
    // Give shaders, content, and the first physics steps a chance to settle.
    // This is frame-based so it also works when the window is unfocused.
    let automatic = settings.auto_capture
        && !settings.auto_requested
        && settings.frames >= settings.auto_delay_frames;
    if !manual && !automatic {
        return;
    }

    let path = if automatic {
        settings.auto_requested = true;
        settings
            .auto_output
            .clone()
            .unwrap_or_else(|| settings.output_dir.join("racetral-auto.png"))
    } else {
        settings.counter += 1;
        settings
            .output_dir
            .join(format!("racetral-{:04}.png", settings.counter))
    };
    spawn_capture(&mut commands, path, automatic, target.0.clone());
}

/// Request a capture through the render world. This is also used by the local
/// programmatic control channel, so it never depends on window focus.
pub fn request_screenshot(commands: &mut Commands, path: PathBuf, target: &ScreenshotTarget) {
    spawn_capture(commands, path, false, target.0.clone());
}

fn spawn_capture(commands: &mut Commands, path: PathBuf, automatic: bool, target: RenderTarget) {
    if let Some(parent) = path.parent()
        && let Err(error) = fs::create_dir_all(parent)
    {
        error!(
            "Could not create screenshot directory {}: {error}",
            parent.display()
        );
        return;
    }
    info!("Capturing screenshot to {}", path.display());
    let mut capture = commands.spawn(Screenshot(target));
    capture.observe(save_to_disk(path));
    if automatic {
        capture.observe(exit_after_auto_capture);
    }
}

fn exit_after_auto_capture(
    _event: On<ScreenshotCaptured>,
    settings: Res<ScreenshotSettings>,
    mut exit: MessageWriter<AppExit>,
) {
    if settings.exit_after_capture {
        exit.write(AppExit::Success);
    }
}
