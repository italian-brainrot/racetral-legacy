use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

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

pub fn box_mesh(size: Vec3) -> Mesh {
    Cuboid::new(size.x, size.y, size.z).into()
}

pub fn cylinder_mesh(radius: f32, height: f32) -> Mesh {
    Cylinder::new(radius, height).mesh().resolution(16).into()
}

/// A low-poly boulder with a slightly irregular silhouette. The collider is a
/// cylinder, while this mesh is intentionally less regular than the collider.
pub fn rock_mesh(seed: u32) -> Mesh {
    let mut mesh = Sphere::new(1.0).mesh().uv(7, 4);
    if let Some(bevy::mesh::VertexAttributeValues::Float32x3(positions)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    {
        for (index, position) in positions.iter_mut().enumerate() {
            let n = hash01(index as u32 + seed);
            let scale = 0.82 + n * 0.30;
            position[0] *= scale;
            position[1] *= 0.82 + hash01(index as u32 + seed + 19) * 0.25;
            position[2] *= scale;
        }
    }
    mesh.duplicate_vertices();
    mesh.compute_flat_normals();
    mesh
}

pub fn beam_transform(start: Vec3, end: Vec3, thickness: f32) -> Transform {
    let direction = end - start;
    let length = direction.length().max(0.001);
    let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, direction / length);
    Transform::from_translation((start + end) * 0.5)
        .with_rotation(rotation)
        .with_scale(Vec3::new(thickness, thickness, length))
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
    fn beam_has_finite_transform() {
        let transform = beam_transform(Vec3::ZERO, Vec3::Y * 2.0, 0.1);
        assert!(transform.rotation.is_finite());
        assert!(transform.scale.z > 1.9);
    }
}
