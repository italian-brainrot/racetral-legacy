use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

use crate::content::{SurfaceDefinition, TerrainTexture};

/// Select the procedural material preset authored by a map's surface block.
pub fn terrain_texture(surface: &SurfaceDefinition) -> Image {
    match surface.texture() {
        TerrainTexture::Desert => desert_texture(),
        TerrainTexture::AsphaltGrid => asphalt_grid_texture(),
    }
}

pub fn hex_color(hex: &str) -> Color {
    Srgba::hex(hex.trim_start_matches('#'))
        .map(Into::into)
        .unwrap_or_else(|_| Color::srgb(1.0, 0.0, 1.0))
}

pub fn material(
    materials: &mut Assets<StandardMaterial>,
    color: Color,
    roughness: f32,
) -> Handle<StandardMaterial> {
    materials.add(StandardMaterial {
        base_color: color,
        perceptual_roughness: roughness,
        ..default()
    })
}

#[cfg(test)]
pub fn box_mesh(size: Vec3) -> Mesh {
    Cuboid::new(size.x, size.y, size.z).into()
}

/// Tileable procedural dry earth. The Voronoi-ish cell edges read as cracks at
/// driving speed, while the value noise prevents a flat plastic appearance.
pub fn desert_texture() -> Image {
    const SIZE: usize = 256;
    const CELLS: usize = 12;
    let mut data = vec![0_u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let u = x as f32 / SIZE as f32;
            let v = y as f32 / SIZE as f32;
            let noise = value_noise(u, v, 8) * 0.55
                + value_noise(u, v, 24) * 0.30
                + value_noise(u, v, 64) * 0.15;
            let crack = crack_distance(u, v, CELLS);
            let crack_darkening = (1.0 - (crack / 0.030).clamp(0.0, 1.0)) * 0.22;
            let grain = (hash01((x as u32) * 7919 + (y as u32) * 104729) - 0.5) * 0.10;
            let shade = (0.88 + noise * 0.20 + grain - crack_darkening).clamp(0.45, 1.12);
            let offset = (y * SIZE + x) * 4;
            data[offset] = (205.0 * shade).clamp(0.0, 255.0) as u8;
            data[offset + 1] = (137.0 * shade).clamp(0.0, 255.0) as u8;
            data[offset + 2] = (86.0 * shade).clamp(0.0, 255.0) as u8;
            data[offset + 3] = 255;
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: SIZE as u32,
            height: SIZE as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        anisotropy_clamp: 8,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

/// A seamless, tileable asphalt square with a light grid line on each tile
/// boundary. The line is split across the texture edge, so repeating it does
/// not produce a double-width seam. Fine value noise keeps the asphalt from
/// looking like a flat untextured plane.
pub fn asphalt_grid_texture() -> Image {
    const SIZE: usize = 256;
    let mut data = vec![0_u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let u = x as f32 / SIZE as f32;
            let v = y as f32 / SIZE as f32;
            let noise = value_noise(u, v, 16) * 0.50
                + value_noise(u, v, 48) * 0.32
                + value_noise(u, v, 128) * 0.18;
            let grain = (hash01((x as u32) * 7919 + (y as u32) * 104729) - 0.5) * 0.08;
            let asphalt_shade = (0.80 + noise * 0.28 + grain).clamp(0.55, 1.15);
            let mut rgb = [
                72.0 * asphalt_shade,
                77.0 * asphalt_shade,
                81.0 * asphalt_shade,
            ];

            // Distance to the nearest wrapped tile edge. Both sides of an
            // edge are shaded, making one continuous line when repeated.
            let edge_x = (x as f32 + 0.5).min(SIZE as f32 - x as f32 - 0.5);
            let edge_y = (y as f32 + 0.5).min(SIZE as f32 - y as f32 - 0.5);
            let line_distance = edge_x.min(edge_y);
            let line_strength = (1.0 - line_distance / 2.5).clamp(0.0, 1.0) * 0.88;
            if line_strength > 0.0 {
                let line = [184.0, 188.0, 187.0];
                for channel in 0..3 {
                    rgb[channel] =
                        rgb[channel] * (1.0 - line_strength) + line[channel] * line_strength;
                }
            }

            let offset = (y * SIZE + x) * 4;
            data[offset] = rgb[0].round().clamp(0.0, 255.0) as u8;
            data[offset + 1] = rgb[1].round().clamp(0.0, 255.0) as u8;
            data[offset + 2] = rgb[2].round().clamp(0.0, 255.0) as u8;
            data[offset + 3] = 255;
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: SIZE as u32,
            height: SIZE as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        anisotropy_clamp: 8,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

fn hash01(value: u32) -> f32 {
    let mut x = value.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    x ^= x >> 16;
    x = x.wrapping_mul(2_246_822_519);
    x ^= x >> 13;
    (x as f32 / u32::MAX as f32).clamp(0.0, 1.0)
}

fn value_noise(u: f32, v: f32, period: usize) -> f32 {
    let x = u * period as f32;
    let y = v * period as f32;
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let tx = smooth_fraction(x - x.floor());
    let ty = smooth_fraction(y - y.floor());
    let sample = |ix: i32, iy: i32| {
        let wx = ix.rem_euclid(period as i32) as u32;
        let wy = iy.rem_euclid(period as i32) as u32;
        hash01(wx.wrapping_mul(73_856_093) ^ wy.wrapping_mul(19_349_663))
    };
    let a = sample(x0, y0);
    let b = sample(x0 + 1, y0);
    let c = sample(x0, y0 + 1);
    let d = sample(x0 + 1, y0 + 1);
    let top = a + (b - a) * tx;
    let bottom = c + (d - c) * tx;
    top + (bottom - top) * ty
}

fn smooth_fraction(value: f32) -> f32 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn crack_distance(u: f32, v: f32, cells: usize) -> f32 {
    let x = u * cells as f32;
    let y = v * cells as f32;
    let cell_x = x.floor() as i32;
    let cell_y = y.floor() as i32;
    let mut nearest = f32::MAX;
    let mut second = f32::MAX;
    for oy in -1..=1 {
        for ox in -1..=1 {
            let cx = cell_x + ox;
            let cy = cell_y + oy;
            let wx = cx.rem_euclid(cells as i32) as u32;
            let wy = cy.rem_euclid(cells as i32) as u32;
            let px = cx as f32 + 0.15 + hash01(wx * 31 + wy * 17) * 0.70;
            let py = cy as f32 + 0.15 + hash01(wx * 47 + wy * 13 + 99) * 0.70;
            let distance = (x - px).hypot(y - py);
            if distance < nearest {
                second = nearest;
                nearest = distance;
            } else if distance < second {
                second = distance;
            }
        }
    }
    (second - nearest) * 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_is_not_empty() {
        let image = desert_texture();
        assert_eq!(image.texture_descriptor.size.width, 256);
        assert!(image.data.as_ref().is_some_and(|data| data.len() > 1000));
    }

    #[test]
    fn asphalt_grid_has_dark_pavement_and_light_lines() {
        let image = asphalt_grid_texture();
        let data = image.data.as_ref().unwrap();
        let mut darkest = 255_u8;
        let mut lightest = 0_u8;
        for pixel in data.as_chunks::<4>().0 {
            darkest = darkest.min(pixel[0]);
            lightest = lightest.max(pixel[0]);
        }
        assert!(lightest > darkest + 60, "grid lines should be visible");
        assert_eq!(image.texture_descriptor.size.width, 256);
    }
}
