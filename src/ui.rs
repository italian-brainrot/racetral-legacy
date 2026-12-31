use avian3d::prelude::Position;
use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    text::FontSize,
};

use crate::{
    content::{Content, MapDefinition, TerrainTexture},
    terrain::height_at,
    vehicle::Vehicle,
};

#[derive(Component, Clone, Copy)]
pub enum HudTextKind {
    Speed,
    Gear,
    Surface,
}

#[derive(Component)]
pub struct MinimapMarker;

pub fn spawn_hud(commands: &mut Commands, images: &mut Assets<Image>, content: &Content) {
    let ink = Color::srgb(0.96, 0.91, 0.79);
    let muted = Color::srgb(0.78, 0.76, 0.67);
    let panel = Color::srgba(0.055, 0.065, 0.065, 0.76);
    let accent = Color::srgb(1.0, 0.73, 0.25);

    commands
        .spawn((Node {
            position_type: PositionType::Absolute,
            left: px(26.0),
            top: px(22.0),
            width: px(420.0),
            flex_direction: FlexDirection::Column,
            row_gap: px(2.0),
            ..default()
        },))
        .with_children(|parent| {
            parent.spawn(text("RACETRAL", 25.0, ink));
            parent.spawn(text(
                &format!(
                    "{}  /  {}",
                    content.vehicle.name.to_uppercase(),
                    content.map.name.to_uppercase()
                ),
                12.0,
                muted,
            ));
        });

    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: px(28.0),
                bottom: px(28.0),
                width: px(178.0),
                height: px(126.0),
                padding: UiRect::all(px(14.0)),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart,
                row_gap: px(1.0),
                border_radius: BorderRadius::all(px(8.0)),
                ..default()
            },
            BackgroundColor(panel),
        ))
        .with_children(|parent| {
            parent.spawn((
                text("0", 52.0, ink),
                HudTextKind::Speed,
                Node {
                    width: px(150.0),
                    ..default()
                },
            ));
            parent.spawn((
                text("km/h", 13.0, muted),
                Node {
                    margin: UiRect::top(px(-4.0)),
                    ..default()
                },
            ));
            parent.spawn((
                text(
                    &format!("N  /  {}", content.map.surface.kind.label()),
                    13.0,
                    accent,
                ),
                HudTextKind::Gear,
            ));
        });

    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(26.0),
                bottom: px(26.0),
                width: px(174.0),
                height: px(174.0),
                padding: UiRect::all(px(7.0)),
                border_radius: BorderRadius::all(px(7.0)),
                ..default()
            },
            BackgroundColor(panel),
        ))
        .with_children(|parent| {
            parent
                .spawn((
                    ImageNode::new(images.add(minimap_texture(&content.map))),
                    Node {
                        width: px(160.0),
                        height: px(160.0),
                        border_radius: BorderRadius::all(px(3.0)),
                        ..default()
                    },
                ))
                .with_children(|map| {
                    map.spawn((
                        text("◆", 17.0, accent),
                        MinimapMarker,
                        Node {
                            position_type: PositionType::Absolute,
                            left: px(75.0),
                            top: px(75.0),
                            ..default()
                        },
                    ));
                });
            parent.spawn((
                text(
                    &format!("SURFACE: {}", content.map.surface.kind.label()),
                    10.0,
                    muted,
                ),
                HudTextKind::Surface,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(12.0),
                    bottom: px(10.0),
                    ..default()
                },
            ));
        });

    commands.spawn((
        text(
            "W/S THROTTLE   A/D STEER   SPACE HANDBRAKE   C CAMERA   R FLIP",
            11.0,
            muted,
        ),
        Node {
            position_type: PositionType::Absolute,
            bottom: px(18.0),
            left: px(220.0),
            right: px(220.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
    ));
}

fn text(value: &str, size: f32, color: Color) -> (Text, TextFont, TextColor, TextShadow) {
    (
        Text::new(value),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
        TextShadow::default(),
    )
}

pub fn update_hud(
    content: Res<Content>,
    vehicles: Query<(&Vehicle, &Position)>,
    mut texts: Query<(&mut Text, &HudTextKind)>,
    mut markers: Query<&mut Node, With<MinimapMarker>>,
) {
    let Ok((vehicle, position)) = vehicles.single() else {
        return;
    };
    for (mut text, kind) in &mut texts {
        text.0 = match *kind {
            HudTextKind::Speed => format!("{:.0}", vehicle.speed * 3.6),
            HudTextKind::Gear => {
                let gear = if vehicle.reverse && vehicle.throttle > 0.0 {
                    "R"
                } else if vehicle.speed < 0.5 && vehicle.throttle == 0.0 {
                    "N"
                } else {
                    "D"
                };
                let surface = match vehicle.surface {
                    crate::vehicle::Surface::Dirt => "DIRT",
                    crate::vehicle::Surface::Asphalt => "ASPHALT",
                    crate::vehicle::Surface::Rock => "ROCK",
                };
                format!("{gear}  /  {surface}")
            }
            HudTextKind::Surface => match vehicle.surface {
                crate::vehicle::Surface::Dirt => "SURFACE: DIRT".into(),
                crate::vehicle::Surface::Asphalt => "SURFACE: ASPHALT".into(),
                crate::vehicle::Surface::Rock => "SURFACE: ROCK".into(),
            },
        };
    }
    for mut node in &mut markers {
        let x = (content.map.wrap_x(position.0.x) / content.map.size + 0.5).clamp(0.0, 1.0);
        let z = (content.map.wrap_z(position.0.z) / content.map.size + 0.5).clamp(0.0, 1.0);
        node.left = Val::Percent(x * 100.0 - 3.0);
        node.top = Val::Percent(z * 100.0 - 3.0);
    }
}

fn minimap_texture(map: &MapDefinition) -> Image {
    const SIZE: usize = 160;
    let asphalt = map.surface.texture() == TerrainTexture::AsphaltGrid;
    let mut data = vec![0_u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let world_x = (x as f32 + 0.5) / SIZE as f32 * map.size - map.size * 0.5;
            let world_z = (y as f32 + 0.5) / SIZE as f32 * map.size - map.size * 0.5;
            let height = height_at(map, world_x, world_z);
            let shade = (0.80 + height * 0.025).clamp(0.60, 1.05);
            let grid_line = asphalt && (x % 20 == 0 || y % 20 == 0);
            let (red, green, blue) = if grid_line {
                (174.0, 180.0, 181.0)
            } else if asphalt {
                (105.0 * shade, 111.0 * shade, 115.0 * shade)
            } else {
                (181.0 * shade, 111.0 * shade, 67.0 * shade)
            };
            let offset = (y * SIZE + x) * 4;
            data[offset] = red.clamp(0.0, 255.0) as u8;
            data[offset + 1] = green.clamp(0.0, 255.0) as u8;
            data[offset + 2] = blue.clamp(0.0, 255.0) as u8;
            data[offset + 3] = 255;
        }
    }
    for rock in &map.rocks {
        let px = ((rock.position[0] / map.size + 0.5) * SIZE as f32) as usize;
        let py = ((rock.position[1] / map.size + 0.5) * SIZE as f32) as usize;
        for dy in -2..=2 {
            for dx in -2..=2 {
                if dx * dx + dy * dy > 5 {
                    continue;
                }
                let x = px as i32 + dx;
                let y = py as i32 + dy;
                if x >= 0 && y >= 0 && x < SIZE as i32 && y < SIZE as i32 {
                    let offset = (y as usize * SIZE + x as usize) * 4;
                    data[offset] = 70;
                    data[offset + 1] = 60;
                    data[offset + 2] = 50;
                }
            }
        }
    }
    Image::new(
        Extent3d {
            width: SIZE as u32,
            height: SIZE as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimap_has_pixels() {
        let content = crate::content::ContentCatalog::load()
            .unwrap()
            .default_content();
        let image = minimap_texture(&content.map);
        assert!(image.data.is_some());
    }
}
