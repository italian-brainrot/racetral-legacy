use std::f32::consts::TAU;

use avian3d::{
    parry::{
        math::Vector as ParryVector,
        shape::{HeightField, HeightFieldFlags, SharedShape},
        utils::Array2,
    },
    prelude::Collider,
};
use bevy::{asset::RenderAssetUsages, prelude::*, render::render_resource::PrimitiveTopology};

use crate::content::{MapDefinition, RampDefinition, TerrainTexture};

/// Height is deliberately analytic as well as meshed. It is useful for spawn
/// placement, minimaps, and content tools. Current height-only maps use the
/// same samples for rendering and a heightfield collision shape; arbitrary
/// overhang/cave geometry will need a separate triangle-mesh collision contract.
pub fn height_at(map: &MapDefinition, x: f32, z: f32) -> f32 {
    let x = map.wrap_x(x);
    let z = map.wrap_z(z);
    let u = x / map.size * TAU;
    let v = z / map.size * TAU;
    let phase = (map.seed % 997) as f32 * 0.37;
    let terrain = &map.terrain;

    let broad_dunes = terrain.dune_height
        * (0.58 * (2.0 * u + phase).sin() * (2.0 * v - phase * 0.4).cos()
            + 0.27 * (5.0 * u - phase * 0.7).sin() * (3.0 * v + phase).sin()
            + 0.15 * (8.0 * u + phase).cos() * (5.0 * v - phase * 0.3).cos());
    let detail = terrain.roughness
        * (0.16 * (17.0 * u + phase).sin() * (13.0 * v - phase).cos()
            + 0.08 * (29.0 * u - phase).cos() * (23.0 * v + phase).sin());

    // Flatten only the immediate spawn area. The blend distance is deliberately
    // larger than the radius so there is no visible seam in the dunes.
    let spawn_dx = map.wrap_x(x - map.spawn[0]);
    let spawn_dz = map.wrap_z(z - map.spawn[1]);
    let spawn_distance = spawn_dx.hypot(spawn_dz);
    let flatten = smoothstep(
        terrain.flat_spawn_radius,
        terrain.flat_spawn_radius + 22.0,
        spawn_distance,
    );
    let mut height = terrain.base_height + (broad_dunes + detail) * flatten;

    for ramp in &map.ramps {
        height += ramp_height(map, ramp, x, z);
    }
    height
}

pub fn normal_at(map: &MapDefinition, x: f32, z: f32) -> Vec3 {
    let epsilon = (map.size / map.grid_resolution as f32) * 0.25;
    let dx = height_at(map, x + epsilon, z) - height_at(map, x - epsilon, z);
    let dz = height_at(map, x, z + epsilon) - height_at(map, x, z - epsilon);
    Vec3::new(-dx, 2.0 * epsilon, -dz).normalize()
}

fn ramp_height(map: &MapDefinition, ramp: &RampDefinition, x: f32, z: f32) -> f32 {
    // Evaluate the ramp in the neighbouring periodic images as well as the
    // canonical tile. A ramp centred on an edge therefore continues onto the
    // opposite edge instead of disappearing at the seam. Normal maps only
    // have one contributing image; the extra checks are cheap compared with
    // terrain normal generation.
    let center_x = map.wrap_x(ramp.position[0]);
    let center_z = map.wrap_z(ramp.position[1]);
    let mut height = 0.0;
    for tile_x in -1..=1 {
        for tile_z in -1..=1 {
            let dx = x + tile_x as f32 * map.size - center_x;
            let dz = z + tile_z as f32 * map.size - center_z;
            height += ramp_height_at(ramp, dx, dz);
        }
    }
    height
}

fn ramp_height_at(ramp: &RampDefinition, dx: f32, dz: f32) -> f32 {
    let (sin, cos) = ramp.rotation.sin_cos();
    // Rotate into the ramp's local frame. The ramp rises towards local -Z,
    // matching the vehicle's forward direction.
    let local_x = dx * cos - dz * sin;
    let local_z = dx * sin + dz * cos;
    let half_width = ramp.size[0] * 0.5;
    let half_length = ramp.size[1] * 0.5;
    if local_x.abs() > half_width || local_z.abs() > half_length {
        return 0.0;
    }
    let along = (half_length - local_z) / ramp.size[1];
    let across_edge = (half_width - local_x.abs()).min(0.8) / 0.8;
    let edge_blend = smoothstep(0.0, 1.0, across_edge);
    ramp.height * along * edge_blend
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    if edge1 <= edge0 {
        return if value >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn terrain_grain(map: &MapDefinition, x: f32, z: f32) -> f32 {
    // Integer wave frequencies make the colour at +size/2 match the colour
    // at -size/2, just like the repeating UVs and analytic terrain height.
    let phase = (x / map.size * 97.0 + z / map.size * 83.0) * TAU;
    0.94 + 0.06 * (phase.sin() * 0.5 + 0.5)
}

pub struct TerrainGeometry {
    pub mesh: Mesh,
    pub vertices: Vec<Vec3>,
    pub indices: Vec<[u32; 3]>,
}

/// Build the collision shape for the analytic heightfield terrain.
///
/// A triangle mesh and a heightfield contain the same heights and triangulation,
/// but Parry's heightfield contact path can account for adjacent triangle
/// normals. `FIX_INTERNAL_EDGES` is important on flat or gently varying grids:
/// without it, a wheel can receive different contact normals on the two sides
/// of a shared triangle edge, which pumps the suspension and can yaw the car.
/// Keeping this as a heightfield also avoids treating a height-only map as an
/// arbitrary hollow triangle soup.
pub fn terrain_collider(map: &MapDefinition, geometry: &TerrainGeometry) -> Collider {
    let resolution = map.grid_resolution as usize;
    let row_length = resolution + 1;
    debug_assert_eq!(geometry.vertices.len(), row_length * row_length);
    debug_assert_eq!(geometry.indices.len(), resolution * resolution * 2);
    // Parry's Array2 is column-major. Build it by indices rather than
    // flattening the render mesh's row-major vertex buffer.
    let heights = Array2::from_fn(row_length, row_length, |row, column| {
        geometry.vertices[row * row_length + column].y
    });
    let field = HeightField::with_flags(
        heights,
        ParryVector::new(map.size, 1.0, map.size),
        HeightFieldFlags::FIX_INTERNAL_EDGES,
    );
    Collider::from(SharedShape::new(field))
}

pub fn build_terrain(map: &MapDefinition) -> TerrainGeometry {
    let resolution = map.grid_resolution as usize;
    let step = map.size / resolution as f32;
    let half = map.size * 0.5;
    // Keep the legacy 64 repeats for old maps, while allowing a map to choose
    // a world-space tile size. Whole repeats are important at periodic seams.
    let texture_repeats = map.surface.texture_repeats(map.size);
    let row_length = resolution + 1;
    let mut vertices = Vec::with_capacity(row_length * row_length);
    let mut normals = Vec::with_capacity(vertices.capacity());
    let mut uvs = Vec::with_capacity(vertices.capacity());
    let mut colors = Vec::with_capacity(vertices.capacity());

    for row in 0..=resolution {
        let z = -half + row as f32 * step;
        for column in 0..=resolution {
            let x = -half + column as f32 * step;
            let y = height_at(map, x, z);
            vertices.push(Vec3::new(x, y, z));
            let normal = normal_at(map, x, z);
            normals.push([normal.x, normal.y, normal.z]);
            // Repeating UVs let a small procedural texture provide close-up
            // detail without making the collision mesh more dense.
            uvs.push([
                x / map.size * texture_repeats,
                z / map.size * texture_repeats,
            ]);
            let grain = terrain_grain(map, x, z);
            let height_tint = (y * 0.018).clamp(-0.08, 0.08);
            colors.push(match map.surface.texture() {
                TerrainTexture::Desert => [
                    (0.98 * grain + height_tint).min(1.0),
                    (0.88 * grain + height_tint).min(1.0),
                    (0.76 * grain + height_tint).min(1.0),
                    1.0,
                ],
                // The asphalt texture already contains its colour. Keep the
                // vertex tint neutral instead of multiplying it by sand.
                TerrainTexture::AsphaltGrid => [grain, grain, grain, 1.0],
            });
        }
    }

    let mut indices = Vec::with_capacity(resolution * resolution * 2);
    for row in 0..resolution {
        for column in 0..resolution {
            let a = (row * row_length + column) as u32;
            let b = a + 1;
            let c = a + row_length as u32;
            let d = c + 1;
            // X cross Z points down, so reverse the usual grid winding.
            indices.push([a, c, b]);
            indices.push([b, c, d]);
        }
    }

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vertices.iter().map(|v| v.to_array()).collect::<Vec<_>>(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh.insert_indices(bevy::mesh::Indices::U32(
        indices
            .iter()
            .flat_map(|triangle| triangle.iter().copied())
            .collect(),
    ));

    TerrainGeometry {
        mesh,
        vertices,
        indices,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{MapDefinition, SurfaceType, TerrainDefinition};

    fn test_map() -> MapDefinition {
        MapDefinition {
            id: "test".into(),
            name: "Test".into(),
            size: 100.0,
            grid_resolution: 32,
            seed: 4,
            spawn: [0.0, 0.0],
            preview: None,
            sky_color: "#fff".into(),
            fog_color: "#fff".into(),
            sun_color: "#fff".into(),
            terrain: TerrainDefinition {
                base_height: 0.0,
                dune_height: 2.0,
                roughness: 0.2,
                flat_spawn_radius: 2.0,
            },
            surface: crate::content::SurfaceDefinition::default(),
            ramps: vec![],
            rocks: vec![],
        }
    }

    #[test]
    fn heightfield_collision_preserves_render_heights_and_edge_handling() {
        let map = test_map();
        let geometry = build_terrain(&map);
        let collider = terrain_collider(&map, &geometry);
        let field = collider.shape().as_heightfield().unwrap();
        assert!(field.flags().contains(HeightFieldFlags::FIX_INTERNAL_EDGES));

        let row = 7;
        let column = 11;
        let step = map.size / map.grid_resolution as f32;
        let half = map.size * 0.5;
        let x0 = -half + column as f32 * step;
        let x1 = x0 + step;
        let z0 = -half + row as f32 * step;
        let z1 = z0 + step;
        let triangle = field.triangles_at(row, column).0.unwrap();
        for (point, x, z) in [
            (triangle.a, x0, z0),
            (triangle.b, x0, z1),
            (triangle.c, x1, z0),
        ] {
            assert!((point.x - x).abs() < 0.0001);
            assert!((point.z - z).abs() < 0.0001);
            assert!((point.y - height_at(&map, x, z)).abs() < 0.0001);
        }
    }

    #[test]
    fn opposite_edges_have_the_same_height() {
        let map = test_map();
        for z in [-40.0, -3.0, 17.0] {
            assert!((height_at(&map, -50.0, z) - height_at(&map, 50.0, z)).abs() < 0.0001);
        }
    }

    #[test]
    fn spawn_is_flat() {
        let map = test_map();
        assert_eq!(height_at(&map, 0.0, 0.0), 0.0);
        assert_eq!(height_at(&map, 1.0, 1.0), 0.0);
    }

    #[test]
    fn vertex_grain_is_periodic() {
        let map = test_map();
        for coordinate in [-49.9, -20.0, 0.0, 49.9] {
            assert!(
                (terrain_grain(&map, -50.0, coordinate) - terrain_grain(&map, 50.0, coordinate))
                    .abs()
                    < 0.0001
            );
            assert!(
                (terrain_grain(&map, coordinate, -50.0) - terrain_grain(&map, coordinate, 50.0))
                    .abs()
                    < 0.0001
            );
        }
    }

    #[test]
    fn edge_normals_match_with_ramps_at_the_corner() {
        let mut map = test_map();
        map.ramps.push(crate::content::RampDefinition {
            position: [50.0, 50.0],
            size: [4.0, 4.0],
            height: 2.0,
            rotation: 0.4,
        });

        for coordinate in [-49.9, -20.0, 0.0, 49.9] {
            let x_negative = normal_at(&map, -50.0, coordinate);
            let x_positive = normal_at(&map, 50.0, coordinate);
            assert!(
                (x_negative - x_positive).length() < 0.002,
                "X-edge normals differ at {coordinate}: {x_negative} vs {x_positive}"
            );
            let z_negative = normal_at(&map, coordinate, -50.0);
            let z_positive = normal_at(&map, coordinate, 50.0);
            assert!(
                (z_negative - z_positive).length() < 0.002,
                "Z-edge normals differ at {coordinate}: {z_negative} vs {z_positive}"
            );
        }
    }

    #[test]
    fn grid_map_is_completely_flat_with_upward_normals() {
        let catalog = crate::content::ContentCatalog::load().unwrap();
        let map = catalog.map("grid_map").expect("grid map should be listed");
        for (x, z) in [
            (0.0, 0.0),
            (-map.size * 0.5, -map.size * 0.5),
            (map.size * 0.5, map.size * 0.5),
            (17.0, -93.0),
        ] {
            assert_eq!(height_at(map, x, z), 0.0);
            assert_eq!(normal_at(map, x, z), Vec3::Y);
        }
        assert_eq!(map.surface.kind, SurfaceType::Asphalt);
        assert!(map.surface.grip_multiplier > 1.0);
    }

    #[test]
    fn ramps_continue_across_the_wrap_seam() {
        let mut map = test_map();
        map.terrain.dune_height = 0.0;
        map.terrain.roughness = 0.0;
        map.ramps.push(crate::content::RampDefinition {
            position: [0.0, 50.0],
            size: [4.0, 4.0],
            height: 2.0,
            rotation: 0.0,
        });

        // These are adjacent samples on either side of the +Z/-Z seam. The
        // ramp centred at z=50 must contribute to both canonical samples.
        let ramp = &map.ramps[0];
        let before = height_at(&map, 0.0, 49.9);
        let after = height_at(&map, 0.0, -49.9);
        assert!((before - ramp_height_at(ramp, 0.0, -0.1)).abs() < 0.0001);
        assert!((after - ramp_height_at(ramp, 0.0, 0.1)).abs() < 0.0001);
    }
}
