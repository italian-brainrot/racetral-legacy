use std::f32::consts::TAU;

use bevy::{asset::RenderAssetUsages, prelude::*, render::render_resource::PrimitiveTopology};

use crate::content::{MapDefinition, RampDefinition};

/// Height is deliberately analytic as well as meshed. It is useful for spawn
/// placement, minimaps, and content tools; collision itself uses the mesh so
/// future maps can replace this with arbitrary triangle geometry.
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

fn ramp_height(_map: &MapDefinition, ramp: &RampDefinition, x: f32, z: f32) -> f32 {
    let dx = x - ramp.position[0];
    let dz = z - ramp.position[1];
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

pub struct TerrainGeometry {
    pub mesh: Mesh,
    pub vertices: Vec<Vec3>,
    pub indices: Vec<[u32; 3]>,
}

pub fn build_terrain(map: &MapDefinition) -> TerrainGeometry {
    let resolution = map.grid_resolution as usize;
    let step = map.size / resolution as f32;
    let half = map.size * 0.5;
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
            uvs.push([x / map.size * 64.0, z / map.size * 64.0]);
            let grain = 0.94 + 0.06 * ((x * 1.73 + z * 2.17).sin() * 0.5 + 0.5);
            let height_tint = (y * 0.018).clamp(-0.08, 0.08);
            colors.push([
                (0.98 * grain + height_tint).min(1.0),
                (0.88 * grain + height_tint).min(1.0),
                (0.76 * grain + height_tint).min(1.0),
                1.0,
            ]);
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
    use crate::content::{MapDefinition, TerrainDefinition};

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
            ramps: vec![],
            rocks: vec![],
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
}
