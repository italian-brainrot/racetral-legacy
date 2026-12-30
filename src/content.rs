use std::{
    fs,
    path::{Path, PathBuf},
};

use bevy::prelude::*;
use serde::Deserialize;

/// The base game content is loaded from ordinary JSON files at startup.
/// Keeping these as data makes the first vehicle and map editable without a
/// Rust rebuild and gives later mesh/asset loaders a stable boundary.
#[derive(Resource, Clone, Debug)]
pub struct Content {
    pub vehicle: VehicleDefinition,
    pub map: MapDefinition,
}

impl Content {
    pub fn load() -> Result<Self, String> {
        let relative = PathBuf::from("assets/content");
        let root = if relative.is_dir() {
            relative
        } else {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/content")
        };
        Self::load_from(&root)
    }

    pub fn load_from(root: &Path) -> Result<Self, String> {
        let manifest: ContentManifest = read_json(&root.join("manifest.json"))?;
        let vehicle_path = root.join(&manifest.vehicle);
        let map_path = root.join(&manifest.map);
        let vehicle: VehicleDefinition = read_json(&vehicle_path)?;
        let map: MapDefinition = read_json(&map_path)?;
        vehicle.validate()?;
        map.validate()?;
        Ok(Self { vehicle, map })
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, String> {
    let bytes = fs::read(path)
        .map_err(|error| format!("could not read content {}: {error}", path.display()))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| format!("could not parse content {}: {error}", path.display()))
}

#[derive(Deserialize)]
struct ContentManifest {
    vehicle: PathBuf,
    map: PathBuf,
}

#[derive(Clone, Debug, Deserialize)]
pub struct VehicleDefinition {
    pub id: String,
    pub name: String,
    pub description: String,
    pub mass: f32,
    pub engine_torque: f32,
    pub wheel_radius: f32,
    pub wheel_width: f32,
    pub wheelbase: f32,
    pub track_width: f32,
    pub suspension_rest_length: f32,
    pub suspension_travel: f32,
    pub spring_rate: f32,
    pub damper: f32,
    pub tire_friction: f32,
    pub steering_angle: f32,
    pub body_color: String,
    pub accent_color: String,
    pub spawn: [f32; 2],
}

impl VehicleDefinition {
    fn validate(&self) -> Result<(), String> {
        let positive = [
            ("mass", self.mass),
            ("engine torque", self.engine_torque),
            ("wheel radius", self.wheel_radius),
            ("wheel width", self.wheel_width),
            ("wheelbase", self.wheelbase),
            ("track width", self.track_width),
            ("suspension rest length", self.suspension_rest_length),
            ("spring rate", self.spring_rate),
            ("damper", self.damper),
            ("tire friction", self.tire_friction),
        ];
        for (name, value) in positive {
            if !value.is_finite() || value <= 0.0 {
                return Err(format!("vehicle {name} must be finite and positive"));
            }
        }
        if self.suspension_travel < 0.0 || !self.suspension_travel.is_finite() {
            return Err("vehicle suspension travel must be finite and non-negative".into());
        }
        if self.spawn.iter().any(|v| !v.is_finite()) {
            return Err("vehicle spawn must be finite".into());
        }
        Ok(())
    }

    pub fn wheel_mounts(&self) -> [Vec3; 4] {
        let half_track = self.track_width * 0.5;
        let half_wheelbase = self.wheelbase * 0.5;
        // Local forward is -Z. Rear wheels are driven in this first vehicle.
        [
            Vec3::new(-half_track, -0.12, -half_wheelbase),
            Vec3::new(half_track, -0.12, -half_wheelbase),
            Vec3::new(-half_track, -0.12, half_wheelbase),
            Vec3::new(half_track, -0.12, half_wheelbase),
        ]
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct MapDefinition {
    pub id: String,
    pub name: String,
    pub size: f32,
    pub grid_resolution: u32,
    pub seed: u32,
    pub spawn: [f32; 2],
    pub sky_color: String,
    pub fog_color: String,
    pub sun_color: String,
    pub terrain: TerrainDefinition,
    #[serde(default)]
    pub ramps: Vec<RampDefinition>,
    #[serde(default)]
    pub rocks: Vec<RockDefinition>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TerrainDefinition {
    pub base_height: f32,
    pub dune_height: f32,
    pub roughness: f32,
    pub flat_spawn_radius: f32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RampDefinition {
    pub position: [f32; 2],
    pub size: [f32; 2],
    pub height: f32,
    pub rotation: f32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RockDefinition {
    pub position: [f32; 2],
    pub radius: f32,
    pub height: f32,
}

impl MapDefinition {
    fn validate(&self) -> Result<(), String> {
        if !self.size.is_finite() || self.size < 32.0 {
            return Err("map size must be finite and at least 32 metres".into());
        }
        if self.grid_resolution < 16 || self.grid_resolution > 512 {
            return Err("map grid resolution must be between 16 and 512".into());
        }
        if self.terrain.flat_spawn_radius < 0.0
            || self.terrain.flat_spawn_radius >= self.size * 0.45
        {
            return Err("map flat spawn radius is outside the usable range".into());
        }
        for ramp in &self.ramps {
            if ramp.size[0] <= 0.0
                || ramp.size[1] <= 0.0
                || ramp.height <= 0.0
                || ramp
                    .position
                    .iter()
                    .chain(&ramp.size)
                    .any(|v| !v.is_finite())
            {
                return Err("map contains an invalid ramp".into());
            }
        }
        for rock in &self.rocks {
            if rock.radius <= 0.0
                || rock.height <= 0.0
                || rock.position.iter().any(|v| !v.is_finite())
            {
                return Err("map contains an invalid rock".into());
            }
        }
        Ok(())
    }

    pub fn wrap_x(&self, x: f32) -> f32 {
        let half = self.size * 0.5;
        (x + half).rem_euclid(self.size) - half
    }

    pub fn wrap_z(&self, z: f32) -> f32 {
        self.wrap_x(z)
    }

    pub fn wrap_position(&self, position: Vec3) -> Vec3 {
        Vec3::new(self.wrap_x(position.x), position.y, self.wrap_z(position.z))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_is_seamless() {
        let map = MapDefinition {
            id: "test".into(),
            name: "Test".into(),
            size: 100.0,
            grid_resolution: 16,
            seed: 1,
            spawn: [0.0, 0.0],
            sky_color: "#fff".into(),
            fog_color: "#fff".into(),
            sun_color: "#fff".into(),
            terrain: TerrainDefinition {
                base_height: 0.0,
                dune_height: 1.0,
                roughness: 0.0,
                flat_spawn_radius: 1.0,
            },
            ramps: vec![],
            rocks: vec![],
        };
        assert_eq!(map.wrap_x(-50.0), -50.0);
        assert_eq!(map.wrap_x(50.0), -50.0);
        assert!((map.wrap_x(51.0) + 49.0).abs() < 0.001);
    }
}
