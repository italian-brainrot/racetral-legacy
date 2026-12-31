use std::{collections::HashMap, path::Path};

use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

use crate::{
    content::{ContentCatalog, MapDefinition, TerrainTexture, VehicleDefinition},
    graphics::hex_color,
    terrain::{height_at, normal_at},
};

/// Menu thumbnails are built once, when the menu is initialized. In
/// particular, changing a selection must not regenerate every map image or
/// reload every vehicle image while the player is browsing the catalog.
#[derive(Resource, Clone, Default)]
pub struct MenuPreviews {
    vehicles: HashMap<String, Handle<Image>>,
    maps: HashMap<String, Handle<Image>>,
}

impl MenuPreviews {
    pub fn new(
        asset_server: &AssetServer,
        images: &mut Assets<Image>,
        catalog: &ContentCatalog,
    ) -> Self {
        let vehicles = catalog
            .vehicles
            .iter()
            .map(|vehicle| {
                let handle = vehicle
                    .preview
                    .as_ref()
                    .map(|path| load_image(asset_server, path))
                    .unwrap_or_else(|| images.add(vehicle_preview_texture(vehicle)));
                (vehicle.id.clone(), handle)
            })
            .collect();
        let maps = catalog
            .maps
            .iter()
            .map(|map| {
                let handle = map
                    .preview
                    .as_ref()
                    .map(|path| load_image(asset_server, path))
                    .unwrap_or_else(|| images.add(map_preview_texture(map, 256)));
                (map.id.clone(), handle)
            })
            .collect();
        Self { vehicles, maps }
    }

    pub fn vehicle(&self, id: &str) -> Option<Handle<Image>> {
        self.vehicles.get(id).cloned()
    }

    pub fn map(&self, id: &str) -> Option<Handle<Image>> {
        self.maps.get(id).cloned()
    }
}

fn load_image(asset_server: &AssetServer, path: &Path) -> Handle<Image> {
    asset_server.load(path.to_string_lossy().replace('\\', "/"))
}

fn image_from_pixels(size: usize, data: Vec<u8>) -> Image {
    image_from_dimensions(size, size, data)
}

fn image_from_dimensions(width: usize, height: usize, data: Vec<u8>) -> Image {
    Image::new(
        Extent3d {
            width: width as u32,
            height: height as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

fn color_bytes(color: Color) -> [u8; 4] {
    let color = color.to_srgba();
    [
        (color.red * 255.0).round().clamp(0.0, 255.0) as u8,
        (color.green * 255.0).round().clamp(0.0, 255.0) as u8,
        (color.blue * 255.0).round().clamp(0.0, 255.0) as u8,
        (color.alpha * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

fn scale_channel(channel: u8, factor: f32) -> u8 {
    (channel as f32 * factor).round().clamp(0.0, 255.0) as u8
}

fn shade(color: [u8; 4], factor: f32) -> [u8; 4] {
    [
        scale_channel(color[0], factor),
        scale_channel(color[1], factor),
        scale_channel(color[2], factor),
        color[3],
    ]
}

fn mix(a: [u8; 4], b: [u8; 4], amount: f32) -> [u8; 4] {
    let amount = amount.clamp(0.0, 1.0);
    [
        (a[0] as f32 * (1.0 - amount) + b[0] as f32 * amount).round() as u8,
        (a[1] as f32 * (1.0 - amount) + b[1] as f32 * amount).round() as u8,
        (a[2] as f32 * (1.0 - amount) + b[2] as f32 * amount).round() as u8,
        255,
    ]
}

fn set_pixel(data: &mut [u8], size: usize, x: i32, y: i32, color: [u8; 4]) {
    if x < 0 || y < 0 || x >= size as i32 || y >= size as i32 {
        return;
    }
    let offset = (y as usize * size + x as usize) * 4;
    data[offset..offset + 4].copy_from_slice(&color);
}

fn fill_rect(
    data: &mut [u8],
    size: usize,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    color: [u8; 4],
) {
    for py in y..y + height {
        for px in x..x + width {
            set_pixel(data, size, px, py, color);
        }
    }
}

fn fill_circle(
    data: &mut [u8],
    size: usize,
    center_x: i32,
    center_y: i32,
    radius: i32,
    color: [u8; 4],
) {
    let radius_squared = radius * radius;
    for y in center_y - radius..=center_y + radius {
        for x in center_x - radius..=center_x + radius {
            let dx = x - center_x;
            let dy = y - center_y;
            if dx * dx + dy * dy <= radius_squared {
                set_pixel(data, size, x, y, color);
            }
        }
    }
}

/// A small, dependency-free fallback for mods that have not supplied a
/// thumbnail yet. The base vehicle uses the Blender render in
/// `assets/previews/vehicles/`; this keeps older JSON mods usable rather than
/// leaving a blank card when no custom preview was supplied.
fn vehicle_preview_texture(vehicle: &VehicleDefinition) -> Image {
    const SIZE: usize = 320;
    let mut data = vec![0_u8; SIZE * SIZE * 4];
    let body = color_bytes(hex_color(&vehicle.body_color));
    let accent = color_bytes(hex_color(&vehicle.accent_color));
    let dark = [20, 26, 28, 255];
    let glass = [42, 60, 68, 255];

    for y in 0..SIZE {
        let row = shade([30, 39, 42, 255], 0.72 + y as f32 / SIZE as f32 * 0.38);
        for x in 0..SIZE {
            set_pixel(&mut data, SIZE, x as i32, y as i32, row);
        }
    }
    fill_rect(&mut data, SIZE, 0, 220, SIZE as i32, 100, [40, 46, 45, 255]);
    fill_circle(&mut data, SIZE, 82, 205, 38, dark);
    fill_circle(&mut data, SIZE, 238, 205, 38, dark);
    fill_circle(&mut data, SIZE, 82, 205, 19, accent);
    fill_circle(&mut data, SIZE, 238, 205, 19, accent);
    fill_circle(&mut data, SIZE, 82, 205, 7, [150, 158, 154, 255]);
    fill_circle(&mut data, SIZE, 238, 205, 7, [150, 158, 154, 255]);
    fill_rect(&mut data, SIZE, 38, 153, 244, 52, body);
    fill_rect(&mut data, SIZE, 55, 122, 108, 36, body);
    fill_rect(&mut data, SIZE, 151, 94, 91, 76, body);
    fill_rect(&mut data, SIZE, 163, 108, 67, 39, glass);
    fill_rect(&mut data, SIZE, 48, 177, 224, 11, accent);
    fill_rect(&mut data, SIZE, 42, 202, 236, 10, dark);
    fill_rect(&mut data, SIZE, 60, 137, 18, 10, [239, 211, 143, 255]);
    fill_rect(&mut data, SIZE, 250, 163, 18, 12, [190, 60, 40, 255]);

    // Crop the square drawing to a wide card without distorting the fallback
    // vehicle or requiring an image library at runtime.
    const CROP_TOP: usize = 60;
    const CROP_HEIGHT: usize = 200;
    let mut cropped = vec![0_u8; SIZE * CROP_HEIGHT * 4];
    for y in 0..CROP_HEIGHT {
        let source = (y + CROP_TOP) * SIZE * 4;
        let target = y * SIZE * 4;
        cropped[target..target + SIZE * 4].copy_from_slice(&data[source..source + SIZE * 4]);
    }
    image_from_dimensions(SIZE, CROP_HEIGHT, cropped)
}

/// Render a top-down shaded relief of the actual periodic terrain. This is
/// deliberately derived from `height_at`, so a mod only needs to add its map
/// JSON; no second terrain description can drift out of sync with gameplay.
pub fn map_preview_texture(map: &MapDefinition, size: usize) -> Image {
    let size = size.max(32);
    let mut data = vec![0_u8; size * size * 4];
    let asphalt = map.surface.texture() == TerrainTexture::AsphaltGrid;
    let sand = if asphalt {
        [96, 103, 108, 255]
    } else {
        mix(
            color_bytes(hex_color(&map.fog_color)),
            [170, 105, 65, 255],
            0.22,
        )
    };
    let sky = color_bytes(hex_color(&map.sky_color));
    let light = Vec3::new(-0.45, 0.82, -0.35).normalize();
    let height_range = (map.terrain.dune_height + map.terrain.roughness).max(0.1);

    for y in 0..size {
        let world_z = (y as f32 + 0.5) / size as f32 * map.size - map.size * 0.5;
        for x in 0..size {
            let world_x = (x as f32 + 0.5) / size as f32 * map.size - map.size * 0.5;
            if asphalt {
                // A thumbnail cannot show 64 physical grid cells clearly at
                // 256 px, so use a readable schematic overlay with the same
                // asphalt palette as the in-world material.
                let grid_step = (size / 8).max(1);
                let grid_line = x % grid_step == 0 || y % grid_step == 0;
                let color = if grid_line {
                    [174, 180, 181, 255]
                } else {
                    shade(sand, 0.90 + ((x * 17 + y * 31) % 11) as f32 / 55.0)
                };
                set_pixel(&mut data, size, x as i32, y as i32, color);
                continue;
            }
            let height = height_at(map, world_x, world_z);
            let normal = normal_at(map, world_x, world_z);
            let diffuse = normal.dot(light).clamp(0.0, 1.0);
            let elevation =
                ((height - map.terrain.base_height) / height_range * 0.5 + 0.5).clamp(0.0, 1.0);
            let contour = ((height * 1.7).fract() - 0.5).abs();
            let contour_shade = if contour < 0.035 { 0.78 } else { 1.0 };
            let brightness = (0.25 + diffuse * 0.75 + elevation * 0.15) * contour_shade;
            let mut color = shade(sand, brightness);
            color = mix(color, sky, (1.0 - elevation) * 0.035);
            // A faint survey grid makes the preview read as a map rather than
            // just another terrain screenshot.
            if x % (size / 8) == 0 || y % (size / 8) == 0 {
                color = shade(color, 0.96);
            }
            set_pixel(&mut data, size, x as i32, y as i32, color);
        }
    }

    // Mark ramps in their authored positions and rotations.
    for ramp in &map.ramps {
        let (sin, cos) = ramp.rotation.sin_cos();
        let center_x = ((ramp.position[0] / map.size + 0.5) * size as f32) as i32;
        let center_y = ((ramp.position[1] / map.size + 0.5) * size as f32) as i32;
        let extent = ((ramp.size[0].max(ramp.size[1]) * 0.75 / map.size * size as f32).ceil()
            as i32)
            .clamp(2, size as i32);
        for y in center_y - extent..=center_y + extent {
            for x in center_x - extent..=center_x + extent {
                if x < 0 || y < 0 || x >= size as i32 || y >= size as i32 {
                    continue;
                }
                let world_x = (x as f32 + 0.5) / size as f32 * map.size - map.size * 0.5;
                let world_z = (y as f32 + 0.5) / size as f32 * map.size - map.size * 0.5;
                let dx = world_x - ramp.position[0];
                let dz = world_z - ramp.position[1];
                let local_x = dx * cos - dz * sin;
                let local_z = dx * sin + dz * cos;
                if local_x.abs() <= ramp.size[0] * 0.5 && local_z.abs() <= ramp.size[1] * 0.5 {
                    let offset = (y as usize * size + x as usize) * 4;
                    let old = [data[offset], data[offset + 1], data[offset + 2], 255];
                    set_pixel(&mut data, size, x, y, mix(old, [239, 190, 105, 255], 0.58));
                }
            }
        }
    }

    for rock in &map.rocks {
        let center_x = ((rock.position[0] / map.size + 0.5) * size as f32) as i32;
        let center_y = ((rock.position[1] / map.size + 0.5) * size as f32) as i32;
        let radius = (2.0 + rock.scale[0].max(rock.scale[2]) * 1.5) as i32;
        let radius = radius.clamp(2, (size / 10) as i32);
        fill_circle(
            &mut data,
            size,
            center_x,
            center_y,
            radius,
            [60, 51, 43, 255],
        );
        fill_circle(
            &mut data,
            size,
            center_x - 1,
            center_y - 1,
            (radius - 1).max(1),
            [126, 105, 79, 255],
        );
    }

    let spawn_x = ((map.spawn[0] / map.size + 0.5) * size as f32) as i32;
    let spawn_y = ((map.spawn[1] / map.size + 0.5) * size as f32) as i32;
    let marker = color_bytes(hex_color("#ffd27a"));
    fill_rect(&mut data, size, spawn_x - 1, spawn_y - 6, 3, 13, marker);
    fill_rect(&mut data, size, spawn_x - 6, spawn_y - 1, 13, 3, marker);

    image_from_pixels(size, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_previews_have_pixels() {
        let catalog = ContentCatalog::load().unwrap();
        let vehicle = &catalog.vehicles[0];
        let map = &catalog.maps[0];
        let vehicle_image = vehicle_preview_texture(vehicle);
        let map_image = map_preview_texture(map, 64);
        assert_eq!(vehicle_image.texture_descriptor.size.width, 320);
        assert_eq!(vehicle_image.texture_descriptor.size.height, 200);
        assert_eq!(map_image.texture_descriptor.size.width, 64);
        assert!(
            vehicle_image
                .data
                .as_ref()
                .is_some_and(|data| data.len() > 1000)
        );
        assert!(
            map_image
                .data
                .as_ref()
                .is_some_and(|data| data.len() > 1000)
        );
    }
}
