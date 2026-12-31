//! Headless physics stress-test objects and socket commands.
//!
//! This module is deliberately a debug/automation interface rather than game
//! content. Rigid primitives use Avian directly. Soft primitives use the same
//! welded mass-spring solver as vehicle panels, with an Avian rigid collision
//! proxy supplying the root motion and contacts.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::mpsc::Sender,
};

use avian3d::prelude::*;
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::NoFrustumCulling,
    ecs::system::SystemParam,
    math::Affine3A,
    mesh::{Indices, MeshBuilder, Meshable, PrimitiveTopology, SphereKind},
    prelude::*,
    time::Fixed,
};

use crate::{
    content::{Content, ContentCatalog},
    graphics::material,
    menu::{MenuScreen, MenuState},
    softbody::{DeformableBody, DeformableShapePart},
    suspension::{SuspensionJoint, WheelBody},
    terrain::height_at,
    vehicle::{Vehicle, spawn_vehicle_with_rotation},
};

const DEFAULT_POSITION: Vec3 = Vec3::new(0.0, 5.0, 0.0);
const MAX_MESH_RESOLUTION: u32 = 32;
const MAX_STACK_OBJECTS: usize = 100_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Cuboid(Vec3),
    Sphere(f32),
    Cylinder { radius: f32, height: f32 },
}

impl Shape {
    fn label(self) -> &'static str {
        match self {
            Self::Cuboid(_) => "cuboid",
            Self::Sphere(_) => "sphere",
            Self::Cylinder { .. } => "cylinder",
        }
    }

    fn validate(self) -> Result<(), String> {
        match self {
            Self::Cuboid(size) => {
                if !size.is_finite() || size.x <= 0.0 || size.y <= 0.0 || size.z <= 0.0 {
                    return Err("cuboid size must be finite and positive".into());
                }
            }
            Self::Sphere(radius) => {
                if !radius.is_finite() || radius <= 0.0 {
                    return Err("sphere radius must be finite and positive".into());
                }
            }
            Self::Cylinder { radius, height } => {
                if !radius.is_finite() || !height.is_finite() || radius <= 0.0 || height <= 0.0 {
                    return Err("cylinder radius and height must be finite and positive".into());
                }
            }
        }
        Ok(())
    }

    fn collider(self) -> Collider {
        match self {
            Self::Cuboid(size) => Collider::cuboid(size.x, size.y, size.z),
            Self::Sphere(radius) => Collider::sphere(radius),
            Self::Cylinder { radius, height } => Collider::cylinder(radius, height),
        }
    }

    /// Build the render mesh. Soft cuboids are subdivided on every face so
    /// `resolution` changes the particle/mesh density rather than just the
    /// number of render triangles.
    fn mesh(self, resolution: u32, soft: bool) -> Mesh {
        match self {
            Self::Cuboid(size) if soft => subdivided_cuboid(size, resolution),
            Self::Cuboid(size) => Cuboid::new(size.x, size.y, size.z).into(),
            Self::Sphere(radius) => Sphere::new(radius)
                .mesh()
                .kind(SphereKind::Uv {
                    sectors: (resolution * 4).clamp(8, 256),
                    stacks: (resolution * 2).clamp(4, 128),
                })
                .build(),
            Self::Cylinder { radius, height } => Cylinder::new(radius, height)
                .mesh()
                .resolution((resolution * 8).clamp(8, 256))
                .segments(resolution.clamp(1, 64))
                .build(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BodyKind {
    Static,
    #[default]
    Dynamic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StackAnchor {
    /// The position is the center of the bottom face of the stack.
    #[default]
    Base,
    /// The position is the center of the complete stack.
    Center,
}

#[derive(Clone, Debug)]
pub struct ObjectProperties {
    pub density: f32,
    pub mass: Option<f32>,
    pub friction: f32,
    pub restitution: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub gravity_scale: f32,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
    pub color: Color,
    pub sleeping_disabled: bool,
}

impl Default for ObjectProperties {
    fn default() -> Self {
        Self {
            density: 1.0,
            mass: None,
            friction: 0.5,
            restitution: 0.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            gravity_scale: 1.0,
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            color: Color::srgb(0.72, 0.76, 0.82),
            sleeping_disabled: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SpawnOptions {
    pub body: BodyKind,
    /// `None` uses the default shape position or the catalog vehicle spawn.
    pub position: Option<Vec3>,
    pub rotation: Quat,
    pub properties: ObjectProperties,
    pub id: Option<String>,
    pub resolution: u32,
}

#[derive(Clone, Debug)]
pub enum SpawnRequest {
    Shape {
        shape: Shape,
        options: SpawnOptions,
        soft: bool,
    },
    Stack {
        size: Vec3,
        counts: [u32; 3],
        gap: f32,
        spacing: Option<Vec3>,
        anchor: StackAnchor,
        options: SpawnOptions,
    },
    Car {
        vehicle_id: Option<String>,
        position: Option<Vec3>,
        rotation: Quat,
        id: Option<String>,
        linear_velocity: Vec3,
        angular_velocity: Vec3,
        mass: Option<f32>,
    },
}

#[derive(Clone, Debug)]
pub struct ForceRequest {
    pub target: String,
    pub vector: Vec3,
    pub point: Option<Vec3>,
    pub torque: Vec3,
    pub impulse: bool,
}

#[derive(Clone, Debug)]
pub enum StressCommand {
    Spawn(SpawnRequest),
    Force(ForceRequest),
    Objects,
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StressObjectKind {
    Rigid,
    Soft,
    Car,
}

impl StressObjectKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Rigid => "rigid",
            Self::Soft => "soft",
            Self::Car => "car",
        }
    }
}

#[derive(Component, Clone, Debug)]
pub struct StressObject {
    pub id: String,
    /// A stack group ID is shared by all of its cuboids. Single objects and
    /// cars use their own ID as the group ID.
    pub group: String,
    pub kind: StressObjectKind,
    pub label: String,
}

#[derive(Resource, Default)]
pub struct StressRegistry {
    next_id: u64,
    used_ids: HashSet<String>,
}

impl StressRegistry {
    fn allocate(&mut self, requested: Option<String>, prefix: &str) -> Result<String, String> {
        let id = if let Some(id) = requested {
            validate_id(&id)?;
            if self.used_ids.contains(&id) {
                return Err(format!("duplicate stress object id: {id}"));
            }
            id
        } else {
            loop {
                self.next_id = self.next_id.wrapping_add(1);
                let candidate = format!("{prefix}-{}", self.next_id);
                if !self.used_ids.contains(&candidate) {
                    break candidate;
                }
            }
        };
        self.used_ids.insert(id.clone());
        Ok(id)
    }

    fn reserve(&mut self, id: &str) -> Result<(), String> {
        validate_id(id)?;
        if !self.used_ids.insert(id.to_owned()) {
            return Err(format!("duplicate stress object id: {id}"));
        }
        Ok(())
    }
}

fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || !id.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
        })
    {
        return Err("object id must contain only letters, digits, _, -, or .".into());
    }
    Ok(())
}

pub struct StressRequest {
    pub command: StressCommand,
    pub response: Option<Sender<String>>,
}

#[derive(Resource, Default)]
pub struct StressRequestQueue {
    requests: VecDeque<StressRequest>,
}

impl StressRequestQueue {
    pub fn push(&mut self, request: StressRequest) {
        self.requests.push_back(request);
    }
}

// ---------------------------------------------------------------------------
// Command parsing

#[derive(Default)]
struct ParsedArgs {
    positional: Vec<String>,
    options: HashMap<String, String>,
}

fn parse_args(tokens: &[&str]) -> Result<ParsedArgs, String> {
    let mut parsed = ParsedArgs::default();
    for token in tokens {
        let token = token.strip_prefix("--").unwrap_or(token);
        if token == "static" || token == "dynamic" {
            parsed.positional.push(token.to_owned());
            continue;
        }
        if let Some((key, value)) = token.split_once('=') {
            if key.is_empty() || value.is_empty() {
                return Err(format!("invalid option: {token}"));
            }
            if parsed
                .options
                .insert(key.to_owned(), value.to_owned())
                .is_some()
            {
                return Err(format!("duplicate option: {key}"));
            }
        } else {
            parsed.positional.push((*token).to_owned());
        }
    }
    Ok(parsed)
}

fn take_option(options: &mut HashMap<String, String>, names: &[&str]) -> Option<String> {
    for name in names {
        if let Some(value) = options.remove(*name) {
            return Some(value);
        }
    }
    None
}

fn ensure_no_options(options: HashMap<String, String>) -> Result<(), String> {
    if let Some(key) = options.keys().next() {
        return Err(format!("unknown option: {key}"));
    }
    Ok(())
}

fn parse_f32(value: &str, name: &str) -> Result<f32, String> {
    let value = value
        .parse::<f32>()
        .map_err(|_| format!("invalid {name}: expected a number"))?;
    if !value.is_finite() {
        return Err(format!("{name} must be finite"));
    }
    Ok(value)
}

fn parse_u32(value: &str, name: &str) -> Result<u32, String> {
    let value = value
        .parse::<u32>()
        .map_err(|_| format!("invalid {name}: expected a positive integer"))?;
    if value == 0 {
        return Err(format!("{name} must be greater than zero"));
    }
    Ok(value)
}

fn parse_vec3(value: &str, name: &str) -> Result<Vec3, String> {
    // Accept both `1,2,3` and the compact stack notation `10x10x10`.
    let normalized = value.replace(['x', 'X'], ",");
    let parts: Vec<&str> = normalized.split(',').collect();
    if parts.len() != 3 {
        return Err(format!("{name} must contain three numbers"));
    }
    Ok(Vec3::new(
        parse_f32(parts[0], name)?,
        parse_f32(parts[1], name)?,
        parse_f32(parts[2], name)?,
    ))
}

fn parse_counts(value: &str) -> Result<[u32; 3], String> {
    if !value.contains([',', 'x', 'X']) {
        let count = parse_u32(value, "count")?;
        return Ok([count; 3]);
    }
    let normalized = value.replace(['x', 'X'], ",");
    let parts: Vec<&str> = normalized.split(',').collect();
    if parts.len() != 3 {
        return Err("count must be N or NX,NY,NZ".into());
    }
    Ok([
        parse_u32(parts[0], "count X")?,
        parse_u32(parts[1], "count Y")?,
        parse_u32(parts[2], "count Z")?,
    ])
}

fn parse_bool(value: &str) -> Result<bool, String> {
    match value.to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Ok(true),
        "0" | "false" | "off" | "no" => Ok(false),
        _ => Err("expected 0/1, true/false, on/off, or yes/no".into()),
    }
}

fn take_body(args: &mut ParsedArgs) -> Result<BodyKind, String> {
    if let Some(value) = take_option(&mut args.options, &["body", "mode"]) {
        return match value.to_ascii_lowercase().as_str() {
            "static" => Ok(BodyKind::Static),
            "dynamic" => Ok(BodyKind::Dynamic),
            _ => Err("body must be static or dynamic".into()),
        };
    }
    if let Some(index) = args
        .positional
        .iter()
        .position(|value| matches!(value.to_ascii_lowercase().as_str(), "static" | "dynamic"))
    {
        let value = args.positional.remove(index).to_ascii_lowercase();
        return Ok(if value == "static" {
            BodyKind::Static
        } else {
            BodyKind::Dynamic
        });
    }
    Ok(BodyKind::Dynamic)
}

fn take_position(args: &mut ParsedArgs) -> Result<Option<Vec3>, String> {
    if let Some(value) = take_option(&mut args.options, &["position", "pos", "at"]) {
        return parse_vec3(&value, "position").map(Some);
    }
    if args.positional.len() >= 3 {
        let position = Vec3::new(
            parse_f32(&args.positional[0], "x")?,
            parse_f32(&args.positional[1], "y")?,
            parse_f32(&args.positional[2], "z")?,
        );
        args.positional.drain(..3);
        return Ok(Some(position));
    }
    if args.positional.is_empty() {
        Ok(None)
    } else {
        Err("position requires X Y Z or position=X,Y,Z".into())
    }
}

fn take_rotation(options: &mut HashMap<String, String>) -> Result<Quat, String> {
    let euler = take_option(options, &["rotation", "euler"]);
    let yaw = take_option(options, &["yaw"]);
    if euler.is_some() && yaw.is_some() {
        return Err("use either rotation or yaw, not both".into());
    }
    if let Some(value) = euler {
        let angles = parse_vec3(&value, "rotation")?;
        return Ok(Quat::from_euler(
            EulerRot::XYZ,
            angles.x,
            angles.y,
            angles.z,
        ));
    }
    if let Some(value) = yaw {
        return Ok(Quat::from_rotation_y(parse_f32(&value, "yaw")?));
    }
    Ok(Quat::IDENTITY)
}

fn take_f32_option(
    options: &mut HashMap<String, String>,
    names: &[&str],
    name: &str,
) -> Result<Option<f32>, String> {
    take_option(options, names)
        .map(|value| parse_f32(&value, name))
        .transpose()
}

struct CommonOptions {
    rotation: Quat,
    properties: ObjectProperties,
    id: Option<String>,
    resolution: u32,
}

fn parse_common(args: &mut ParsedArgs) -> Result<CommonOptions, String> {
    let rotation = take_rotation(&mut args.options)?;
    let mut properties = ObjectProperties::default();
    if let Some(value) = take_f32_option(&mut args.options, &["density"], "density")? {
        if value <= 0.0 {
            return Err("density must be positive".into());
        }
        properties.density = value;
    }
    if let Some(value) = take_f32_option(&mut args.options, &["mass"], "mass")? {
        if value <= 0.0 {
            return Err("mass must be positive".into());
        }
        properties.mass = Some(value);
    }
    if let Some(value) = take_f32_option(&mut args.options, &["friction"], "friction")? {
        if value < 0.0 {
            return Err("friction must be non-negative".into());
        }
        properties.friction = value;
    }
    if let Some(value) =
        take_f32_option(&mut args.options, &["restitution", "bounce"], "restitution")?
    {
        if !(0.0..=1.0).contains(&value) {
            return Err("restitution must be between 0 and 1".into());
        }
        properties.restitution = value;
    }
    if let Some(value) = take_f32_option(&mut args.options, &["linear_damping"], "linear damping")?
    {
        if value < 0.0 {
            return Err("linear damping must be non-negative".into());
        }
        properties.linear_damping = value;
    }
    if let Some(value) =
        take_f32_option(&mut args.options, &["angular_damping"], "angular damping")?
    {
        if value < 0.0 {
            return Err("angular damping must be non-negative".into());
        }
        properties.angular_damping = value;
    }
    if let Some(value) = take_f32_option(&mut args.options, &["damping"], "damping")? {
        if value < 0.0 {
            return Err("damping must be non-negative".into());
        }
        properties.linear_damping = value;
        properties.angular_damping = value;
    }
    if let Some(value) = take_f32_option(
        &mut args.options,
        &["gravity_scale", "gravity"],
        "gravity scale",
    )? {
        properties.gravity_scale = value;
    }
    if let Some(value) = take_option(&mut args.options, &["velocity", "linear_velocity", "v"]) {
        properties.linear_velocity = parse_vec3(&value, "linear velocity")?;
    }
    if let Some(value) = take_option(&mut args.options, &["angular_velocity", "omega"]) {
        properties.angular_velocity = parse_vec3(&value, "angular velocity")?;
    }
    if let Some(value) = take_option(&mut args.options, &["color", "colour"]) {
        let hex = value.trim_start_matches('#');
        properties.color = Srgba::hex(hex)
            .map(Into::into)
            .map_err(|_| format!("invalid color: {value}"))?;
    }
    if let Some(value) = take_option(&mut args.options, &["sleeping"]) {
        properties.sleeping_disabled = match value.to_ascii_lowercase().as_str() {
            "disabled" | "off" | "no" | "0" => true,
            "enabled" | "on" | "yes" | "1" => false,
            _ => return Err("sleeping must be enabled or disabled".into()),
        };
    }
    if let Some(value) = take_option(&mut args.options, &["sleeping_disabled"]) {
        properties.sleeping_disabled = parse_bool(&value)?;
    }
    let id = take_option(&mut args.options, &["id", "object_id"]);
    let resolution = if let Some(value) = take_option(
        &mut args.options,
        &[
            "resolution",
            "subdivisions",
            "mesh_density",
            "mesh_resolution",
        ],
    ) {
        let resolution = parse_u32(&value, "resolution")?;
        if resolution > MAX_MESH_RESOLUTION {
            return Err(format!("resolution must be at most {MAX_MESH_RESOLUTION}"));
        }
        resolution
    } else {
        4
    };
    Ok(CommonOptions {
        rotation,
        properties,
        id,
        resolution,
    })
}

#[derive(Clone, Copy)]
enum ShapeKind {
    Cuboid,
    Sphere,
    Cylinder,
}

fn shape_kind(value: &str) -> Option<ShapeKind> {
    match value.to_ascii_lowercase().as_str() {
        "cuboid" | "box" => Some(ShapeKind::Cuboid),
        "sphere" | "ball" => Some(ShapeKind::Sphere),
        "cylinder" | "cyl" => Some(ShapeKind::Cylinder),
        _ => None,
    }
}

fn take_positional_f32(positional: &mut Vec<String>, name: &str) -> Result<f32, String> {
    if positional.is_empty() {
        return Err(format!("missing {name}"));
    }
    parse_f32(&positional.remove(0), name)
}

fn parse_shape(args: &mut ParsedArgs, kind: ShapeKind) -> Result<Shape, String> {
    let shape = match kind {
        ShapeKind::Cuboid => {
            let size = if let Some(value) =
                take_option(&mut args.options, &["size", "dimensions", "dims"])
            {
                parse_vec3(&value, "size")?
            } else if args.positional.len() == 1 {
                Vec3::splat(parse_f32(&args.positional.remove(0), "size")?)
            } else if args.positional.len() >= 3 {
                Vec3::new(
                    parse_f32(&args.positional.remove(0), "size X")?,
                    parse_f32(&args.positional.remove(0), "size Y")?,
                    parse_f32(&args.positional.remove(0), "size Z")?,
                )
            } else if args.positional.is_empty() {
                Vec3::ONE
            } else {
                return Err("cuboid size requires SIZE or SX SY SZ".into());
            };
            Shape::Cuboid(size)
        }
        ShapeKind::Sphere => {
            let radius = if let Some(value) = take_option(&mut args.options, &["radius", "r"]) {
                parse_f32(&value, "radius")?
            } else if !args.positional.is_empty() {
                take_positional_f32(&mut args.positional, "radius")?
            } else {
                0.5
            };
            Shape::Sphere(radius)
        }
        ShapeKind::Cylinder => {
            let radius = if let Some(value) = take_option(&mut args.options, &["radius", "r"]) {
                parse_f32(&value, "radius")?
            } else if !args.positional.is_empty() {
                take_positional_f32(&mut args.positional, "radius")?
            } else {
                0.5
            };
            let height = if let Some(value) = take_option(&mut args.options, &["height", "h"]) {
                parse_f32(&value, "height")?
            } else if !args.positional.is_empty() {
                take_positional_f32(&mut args.positional, "height")?
            } else {
                1.0
            };
            Shape::Cylinder { radius, height }
        }
    };
    if !args.positional.is_empty() {
        return Err(format!("unexpected shape argument: {}", args.positional[0]));
    }
    shape.validate()?;
    Ok(shape)
}

fn parse_shape_request(
    kind: ShapeKind,
    tokens: &[&str],
    soft: bool,
) -> Result<StressCommand, String> {
    let mut args = parse_args(tokens)?;
    let body = take_body(&mut args)?;
    let position = take_position(&mut args)?;
    let shape = parse_shape(&mut args, kind)?;
    let common = parse_common(&mut args)?;
    ensure_no_options(args.options)?;
    Ok(StressCommand::Spawn(SpawnRequest::Shape {
        shape,
        options: SpawnOptions {
            body,
            position,
            rotation: common.rotation,
            properties: common.properties,
            id: common.id,
            resolution: common.resolution,
        },
        soft,
    }))
}

fn parse_spawn(tokens: &[&str]) -> Result<StressCommand, String> {
    let Some(first) = tokens.first() else {
        return Err("spawn requires a shape, stack, soft, or car".into());
    };
    if let Some(kind) = shape_kind(first) {
        return parse_shape_request(kind, &tokens[1..], false);
    }
    match first.to_ascii_lowercase().as_str() {
        "soft" | "soft-body" | "softbody" | "soft_body" => parse_soft(&tokens[1..]),
        "stack" | "stack-cuboids" | "stack_cuboids" | "cuboid-stack" => parse_stack(&tokens[1..]),
        "car" | "vehicle" | "spawn-car" | "spawn_car" => parse_car(&tokens[1..]),
        "shape" => parse_spawn(&tokens[1..]),
        _ if first.starts_with("shape=") => {
            let kind = shape_kind(first.trim_start_matches("shape="))
                .ok_or_else(|| "shape must be cuboid, sphere, or cylinder".to_string())?;
            parse_shape_request(kind, &tokens[1..], false)
        }
        _ => Err(format!("unknown spawn type: {first}")),
    }
}

fn parse_soft(tokens: &[&str]) -> Result<StressCommand, String> {
    let Some(first) = tokens.first() else {
        return Err("soft requires cuboid, sphere, or cylinder".into());
    };
    let kind = if let Some(kind) = shape_kind(first) {
        kind
    } else if let Some(value) = first.strip_prefix("shape=") {
        shape_kind(value)
            .ok_or_else(|| "soft shape must be cuboid, sphere, or cylinder".to_string())?
    } else {
        return Err("soft requires cuboid, sphere, or cylinder".into());
    };
    parse_shape_request(kind, &tokens[1..], true)
}

fn parse_stack(tokens: &[&str]) -> Result<StressCommand, String> {
    let compact_count = tokens
        .first()
        .is_some_and(|first| first.contains(['x', 'X']) || first.parse::<u32>().is_ok())
        && tokens[1..].iter().all(|token| {
            matches!(*token, "static" | "dynamic") || token.contains('=') || token.starts_with("--")
        });
    let mut args = if compact_count {
        // Compact stress-test form: `stack 10` or `stack 10x10x10` uses the
        // default position and interprets the value as a per-axis count.
        // Options and body selection may follow the compact count.
        let mut args = parse_args(&tokens[1..])?;
        if !args.options.contains_key("position")
            && !args.options.contains_key("pos")
            && !args.options.contains_key("at")
        {
            args.options.insert("position".into(), "0,0,0".into());
        }
        args.options.insert("count".into(), tokens[0].into());
        args
    } else {
        parse_args(tokens)?
    };
    let body = take_body(&mut args)?;
    let position = take_position(&mut args)?;
    let size_option = take_option(&mut args.options, &["size", "dimensions", "dims"]);
    let count_option = take_option(&mut args.options, &["count", "counts", "grid"]);
    let nx = take_option(&mut args.options, &["nx"]);
    let ny = take_option(&mut args.options, &["ny"]);
    let nz = take_option(&mut args.options, &["nz"]);
    if count_option.is_some() && (nx.is_some() || ny.is_some() || nz.is_some()) {
        return Err("use either count or nx/ny/nz, not both".into());
    }

    let mut counts = if let Some(value) = count_option {
        Some(parse_counts(&value)?)
    } else if nx.is_some() || ny.is_some() || nz.is_some() {
        Some([
            nx.as_deref()
                .map(|value| parse_u32(value, "nx"))
                .transpose()?
                .unwrap_or(1),
            ny.as_deref()
                .map(|value| parse_u32(value, "ny"))
                .transpose()?
                .unwrap_or(1),
            nz.as_deref()
                .map(|value| parse_u32(value, "nz"))
                .transpose()?
                .unwrap_or(1),
        ])
    } else {
        None
    };
    if counts.is_none() {
        if args.positional.len() == 1 || args.positional.len() == 4 {
            let count = parse_u32(&args.positional.remove(0), "count")?;
            counts = Some([count; 3]);
        } else if args.positional.len() >= 3 {
            counts = Some([
                parse_u32(&args.positional.remove(0), "count X")?,
                parse_u32(&args.positional.remove(0), "count Y")?,
                parse_u32(&args.positional.remove(0), "count Z")?,
            ]);
        } else {
            counts = Some([1; 3]);
        }
    }
    let counts = counts.expect("counts initialized above");

    let size = if let Some(value) = size_option {
        parse_vec3(&value, "size")?
    } else if args.positional.len() == 1 {
        Vec3::splat(parse_f32(&args.positional.remove(0), "size")?)
    } else if args.positional.len() >= 3 {
        Vec3::new(
            parse_f32(&args.positional.remove(0), "size X")?,
            parse_f32(&args.positional.remove(0), "size Y")?,
            parse_f32(&args.positional.remove(0), "size Z")?,
        )
    } else if args.positional.is_empty() {
        Vec3::ONE
    } else {
        return Err("stack size requires SIZE or SX SY SZ".into());
    };
    if !args.positional.is_empty() {
        return Err(format!("unexpected stack argument: {}", args.positional[0]));
    }
    Shape::Cuboid(size).validate()?;

    let gap = if let Some(value) = take_f32_option(&mut args.options, &["gap"], "gap")? {
        if value < 0.0 {
            return Err("gap must be non-negative".into());
        }
        value
    } else {
        0.0
    };
    let spacing = take_option(&mut args.options, &["spacing"])
        .map(|value| parse_vec3(&value, "spacing"))
        .transpose()?;
    if let Some(spacing) = spacing
        && (spacing.x <= 0.0 || spacing.y <= 0.0 || spacing.z <= 0.0)
    {
        return Err("spacing must be positive".into());
    }
    let anchor = match take_option(&mut args.options, &["anchor"]).as_deref() {
        None | Some("base") => StackAnchor::Base,
        Some("center" | "centre") => StackAnchor::Center,
        Some(_) => return Err("anchor must be base or center".into()),
    };
    let common = parse_common(&mut args)?;
    ensure_no_options(args.options)?;
    Ok(StressCommand::Spawn(SpawnRequest::Stack {
        size,
        counts,
        gap,
        spacing,
        anchor,
        options: SpawnOptions {
            body,
            position,
            rotation: common.rotation,
            properties: common.properties,
            id: common.id,
            resolution: common.resolution,
        },
    }))
}

fn parse_car(tokens: &[&str]) -> Result<StressCommand, String> {
    let mut args = parse_args(tokens)?;
    let mut vehicle_id = take_option(&mut args.options, &["vehicle", "car"]);
    if vehicle_id.is_none()
        && args
            .positional
            .first()
            .is_some_and(|value| value.parse::<f32>().is_err())
    {
        vehicle_id = Some(args.positional.remove(0));
    }
    let position = take_position(&mut args)?;
    let has_rotation_option = args.options.contains_key("rotation")
        || args.options.contains_key("euler")
        || args.options.contains_key("yaw");
    let mut rotation = take_rotation(&mut args.options)?;
    if args.positional.len() == 1 {
        if has_rotation_option {
            return Err("use either rotation or positional yaw, not both".into());
        }
        let yaw = parse_f32(&args.positional.remove(0), "yaw")?;
        rotation = Quat::from_rotation_y(yaw);
    } else if !args.positional.is_empty() {
        return Err("car expects vehicle ID, X Y Z, and optional yaw".into());
    }
    let id = take_option(&mut args.options, &["id", "object_id"]);
    let linear_velocity = take_option(&mut args.options, &["velocity", "linear_velocity", "v"])
        .map(|value| parse_vec3(&value, "linear velocity"))
        .transpose()?
        .unwrap_or(Vec3::ZERO);
    let angular_velocity = take_option(&mut args.options, &["angular_velocity", "omega"])
        .map(|value| parse_vec3(&value, "angular velocity"))
        .transpose()?
        .unwrap_or(Vec3::ZERO);
    let mass = take_f32_option(&mut args.options, &["mass"], "mass")?;
    if mass.is_some_and(|mass| mass <= 0.0) {
        return Err("mass must be positive".into());
    }
    ensure_no_options(args.options)?;
    Ok(StressCommand::Spawn(SpawnRequest::Car {
        vehicle_id,
        position,
        rotation,
        id,
        linear_velocity,
        angular_velocity,
        mass,
    }))
}

fn parse_force(tokens: &[&str], impulse: bool) -> Result<StressCommand, String> {
    let mut args = parse_args(tokens)?;
    let target = if let Some(target) = take_option(&mut args.options, &["target", "id"]) {
        target
    } else if !args.positional.is_empty() {
        args.positional.remove(0)
    } else {
        return Err("force requires a target object ID or group".into());
    };
    let vector =
        if let Some(value) = take_option(&mut args.options, &["force", "impulse", "vector"]) {
            parse_vec3(&value, if impulse { "impulse" } else { "force" })?
        } else {
            if args.positional.len() < 3 {
                return Err("force requires FX FY FZ or force=FX,FY,FZ".into());
            }
            Vec3::new(
                parse_f32(&args.positional.remove(0), "force X")?,
                parse_f32(&args.positional.remove(0), "force Y")?,
                parse_f32(&args.positional.remove(0), "force Z")?,
            )
        };
    let point = if let Some(value) = take_option(&mut args.options, &["point", "at"]) {
        Some(parse_vec3(&value, "point")?)
    } else if !args.positional.is_empty() {
        if args.positional.len() < 3 {
            return Err("force point requires PX PY PZ".into());
        }
        Some(Vec3::new(
            parse_f32(&args.positional.remove(0), "point X")?,
            parse_f32(&args.positional.remove(0), "point Y")?,
            parse_f32(&args.positional.remove(0), "point Z")?,
        ))
    } else {
        None
    };
    let torque = take_option(&mut args.options, &["torque"])
        .map(|value| parse_vec3(&value, "torque"))
        .transpose()?
        .unwrap_or(Vec3::ZERO);
    if !args.positional.is_empty() {
        return Err(format!("unexpected force argument: {}", args.positional[0]));
    }
    ensure_no_options(args.options)?;
    Ok(StressCommand::Force(ForceRequest {
        target,
        vector,
        point,
        torque,
        impulse,
    }))
}

/// Return whether the socket should route this line to the stress parser.
/// Keeping this beside the parser prevents alias lists from drifting apart.
pub fn is_command(line: &str) -> bool {
    let mut tokens = line.split_whitespace();
    let first = tokens.next().unwrap_or_default();
    if first == "stress" {
        return true;
    }
    matches!(
        first,
        "spawn"
            | "shape"
            | "cuboid"
            | "box"
            | "spawn-cuboid"
            | "spawn_cuboid"
            | "spawn-box"
            | "spawn_box"
            | "sphere"
            | "ball"
            | "spawn-sphere"
            | "spawn_sphere"
            | "cylinder"
            | "cyl"
            | "spawn-cylinder"
            | "spawn_cylinder"
            | "soft"
            | "soft-body"
            | "softbody"
            | "soft_body"
            | "spawn-soft"
            | "spawn_soft"
            | "spawn-soft-body"
            | "spawn_soft_body"
            | "stack"
            | "stack-cuboids"
            | "stack_cuboids"
            | "cuboid-stack"
            | "spawn-stack"
            | "spawn_stack"
            | "car"
            | "vehicle"
            | "spawn-car"
            | "spawn_car"
            | "force"
            | "apply-force"
            | "apply_force"
            | "impulse"
            | "apply-impulse"
            | "apply_impulse"
            | "objects"
            | "stress-objects"
            | "stress-status"
            | "list-objects"
            | "list_objects"
            | "clear"
            | "clear-objects"
            | "stress-clear"
    )
}

/// Parse a stress command. The optional leading `stress` makes namespaced
/// commands such as `stress spawn cuboid ...` equivalent to `spawn cuboid ...`.
pub fn parse_command(line: &str) -> Result<StressCommand, String> {
    let mut tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.first().is_some_and(|token| *token == "stress") {
        tokens.remove(0);
    }
    let Some(first) = tokens.first().copied() else {
        return Err("empty stress command".into());
    };
    match first.to_ascii_lowercase().as_str() {
        "spawn" | "shape" => parse_spawn(&tokens[1..]),
        "cuboid" | "box" | "spawn-cuboid" | "spawn_cuboid" | "spawn-box" | "spawn_box" => {
            parse_shape_request(ShapeKind::Cuboid, &tokens[1..], false)
        }
        "sphere" | "ball" | "spawn-sphere" | "spawn_sphere" => {
            parse_shape_request(ShapeKind::Sphere, &tokens[1..], false)
        }
        "cylinder" | "cyl" | "spawn-cylinder" | "spawn_cylinder" => {
            parse_shape_request(ShapeKind::Cylinder, &tokens[1..], false)
        }
        "soft" | "soft-body" | "softbody" | "soft_body" | "spawn-soft" | "spawn_soft"
        | "spawn-soft-body" | "spawn_soft_body" => parse_soft(&tokens[1..]),
        "stack" | "stack-cuboids" | "stack_cuboids" | "cuboid-stack" | "spawn-stack"
        | "spawn_stack" => parse_stack(&tokens[1..]),
        "car" | "vehicle" | "spawn-car" | "spawn_car" => parse_car(&tokens[1..]),
        "force" | "apply-force" | "apply_force" => parse_force(&tokens[1..], false),
        "impulse" | "apply-impulse" | "apply_impulse" => parse_force(&tokens[1..], true),
        "objects" | "stress-objects" | "stress-status" | "list-objects" | "list_objects" => {
            if tokens.len() != 1 {
                return Err("objects takes no arguments".into());
            }
            Ok(StressCommand::Objects)
        }
        "clear" | "clear-objects" | "stress-clear" => {
            if tokens.len() != 1 {
                return Err("clear takes no arguments; it clears spawned stress objects".into());
            }
            Ok(StressCommand::Clear)
        }
        _ => Err(format!("unknown stress command: {first}")),
    }
}

// ---------------------------------------------------------------------------
// ECS execution

#[derive(SystemParam)]
pub struct StressContext<'w, 's> {
    commands: Commands<'w, 's>,
    registry: ResMut<'w, StressRegistry>,
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    asset_server: Res<'w, AssetServer>,
    catalog: Res<'w, ContentCatalog>,
    content: Res<'w, Content>,
    menu: Res<'w, MenuState>,
    time: Res<'w, Time<Fixed>>,
    objects: Query<'w, 's, (Entity, &'static StressObject, &'static RigidBody)>,
    forces: Query<'w, 's, (Entity, Forces, &'static RigidBody, &'static ComputedMass)>,
    soft_bodies: Query<
        'w,
        's,
        (
            Entity,
            &'static mut DeformableBody,
            &'static DeformableShapePart,
        ),
    >,
    vehicles: Query<'w, 's, (Entity, &'static Vehicle, Option<&'static StressObject>)>,
    wheels: Query<'w, 's, (Entity, &'static WheelBody)>,
    suspension_joints: Query<'w, 's, (Entity, &'static PrismaticJoint), With<SuspensionJoint>>,
}

/// Drain requests queued by `apply_commands` and send their responses only
/// after the corresponding operation has been attempted.
pub fn apply_requests(mut queue: ResMut<StressRequestQueue>, mut context: StressContext) {
    // Commands are deferred until the end of the ECS system. Execute only one
    // request per update so a pipelined spawn is visible to the following
    // force, objects, or clear request instead of being reordered by deferred
    // entity creation.
    let Some(request) = queue.requests.pop_front() else {
        return;
    };
    let response = match context.apply(request.command) {
        Ok(response) => response,
        Err(error) => format!("error {error}"),
    };
    if let Some(sender) = request.response {
        let _ = sender.send(response);
    }
}

impl StressContext<'_, '_> {
    fn apply(&mut self, command: StressCommand) -> Result<String, String> {
        match command {
            StressCommand::Objects => self.objects_response(),
            StressCommand::Clear => self.clear_objects(),
            StressCommand::Spawn(request) => {
                self.require_playing()?;
                self.spawn(request)
            }
            StressCommand::Force(request) => {
                self.require_playing()?;
                self.apply_force(request)
            }
        }
    }

    fn require_playing(&self) -> Result<(), String> {
        if self.menu.screen == MenuScreen::Playing {
            Ok(())
        } else {
            Err(
                "stress commands require an active free-roam world; use --skip-menu or menu start"
                    .into(),
            )
        }
    }

    fn spawn(&mut self, request: SpawnRequest) -> Result<String, String> {
        match request {
            SpawnRequest::Shape {
                shape,
                options,
                soft,
            } => self.spawn_shape(shape, options, soft),
            SpawnRequest::Stack {
                size,
                counts,
                gap,
                spacing,
                anchor,
                options,
            } => self.spawn_stack(size, counts, gap, spacing, anchor, options),
            SpawnRequest::Car {
                vehicle_id,
                position,
                rotation,
                id,
                linear_velocity,
                angular_velocity,
                mass,
            } => self.spawn_car(
                vehicle_id,
                position,
                rotation,
                id,
                linear_velocity,
                angular_velocity,
                mass,
            ),
        }
    }

    fn spawn_shape(
        &mut self,
        shape: Shape,
        options: SpawnOptions,
        soft: bool,
    ) -> Result<String, String> {
        let position = options.position.unwrap_or(DEFAULT_POSITION);
        let mesh = shape.mesh(options.resolution, soft);
        let deformation = if soft {
            Some(
                DeformableBody::new(&mesh, Affine3A::IDENTITY).ok_or_else(|| {
                    "could not build soft-body particles for this shape".to_string()
                })?,
            )
        } else {
            None
        };
        let id = self.registry.allocate(options.id.clone(), "shape")?;
        let group = id.clone();
        let mesh_handle = self.meshes.add(mesh);
        let material_handle = material(
            &mut self.materials,
            options.properties.color,
            if soft { 0.85 } else { 0.65 },
        );
        let entity = self.spawn_rigid_with_handles(
            shape,
            position,
            &options,
            id.clone(),
            group,
            if soft {
                StressObjectKind::Soft
            } else {
                StressObjectKind::Rigid
            },
            mesh_handle,
            material_handle,
        );
        if let Some(deformation) = deformation {
            self.commands.entity(entity).insert((
                deformation,
                DeformableShapePart { body: entity },
                NoFrustumCulling,
            ));
        }
        Ok(format!(
            "ok id={id} kind={} shape={} soft={} resolution={}",
            if soft { "soft" } else { "rigid" },
            shape.label(),
            soft,
            options.resolution
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_rigid_with_handles(
        &mut self,
        shape: Shape,
        position: Vec3,
        options: &SpawnOptions,
        id: String,
        group: String,
        kind: StressObjectKind,
        mesh_handle: Handle<Mesh>,
        material_handle: Handle<StandardMaterial>,
    ) -> Entity {
        let rigid_body = match options.body {
            BodyKind::Static => RigidBody::Static,
            BodyKind::Dynamic => RigidBody::Dynamic,
        };
        let properties = &options.properties;
        let mut entity = self.commands.spawn((
            rigid_body,
            shape.collider(),
            ColliderDensity(properties.density),
            Friction::new(properties.friction),
            Restitution::new(properties.restitution),
            LinearDamping(properties.linear_damping),
            AngularDamping(properties.angular_damping),
            GravityScale(properties.gravity_scale),
            LinearVelocity(properties.linear_velocity),
            AngularVelocity(properties.angular_velocity),
            Transform::from_translation(position).with_rotation(options.rotation),
            GlobalTransform::default(),
            Mesh3d(mesh_handle),
            MeshMaterial3d(material_handle),
            Name::new(format!("Stress {id} — {}", shape.label())),
        ));
        entity.insert((
            Visibility::Visible,
            InheritedVisibility::default(),
            StressObject {
                id: id.clone(),
                group,
                kind,
                label: shape.label().to_owned(),
            },
        ));
        if let Some(mass) = properties.mass {
            entity.insert(Mass(mass));
        }
        if properties.sleeping_disabled {
            entity.insert(SleepingDisabled);
        }
        entity.id()
    }

    fn spawn_stack(
        &mut self,
        size: Vec3,
        counts: [u32; 3],
        gap: f32,
        spacing: Option<Vec3>,
        anchor: StackAnchor,
        options: SpawnOptions,
    ) -> Result<String, String> {
        let total = counts
            .iter()
            .try_fold(1_usize, |total, count| total.checked_mul(*count as usize))
            .ok_or_else(|| "stack object count overflow".to_string())?;
        if total > MAX_STACK_OBJECTS {
            return Err(format!("stack exceeds {MAX_STACK_OBJECTS} objects"));
        }
        let position = options.position.unwrap_or(Vec3::ZERO);
        let group = self.registry.allocate(options.id.clone(), "stack")?;
        let spacing = spacing.unwrap_or(size + Vec3::splat(gap));
        if !spacing.is_finite() || spacing.x <= 0.0 || spacing.y <= 0.0 || spacing.z <= 0.0 {
            return Err("stack spacing must be finite and positive".into());
        }
        let centered = |index: u32, count: u32| index as f32 - (count - 1) as f32 * 0.5;
        let mut placements = Vec::with_capacity(total);
        for ix in 0..counts[0] {
            for iy in 0..counts[1] {
                for iz in 0..counts[2] {
                    let offset = match anchor {
                        StackAnchor::Base => Vec3::new(
                            centered(ix, counts[0]) * spacing.x,
                            iy as f32 * spacing.y + size.y * 0.5,
                            centered(iz, counts[2]) * spacing.z,
                        ),
                        StackAnchor::Center => Vec3::new(
                            centered(ix, counts[0]) * spacing.x,
                            centered(iy, counts[1]) * spacing.y,
                            centered(iz, counts[2]) * spacing.z,
                        ),
                    };
                    let child_position = position + options.rotation * offset;
                    if !child_position.is_finite() {
                        return Err("stack transform is not finite".into());
                    }
                    let id = format!("{group}-{ix}-{iy}-{iz}");
                    self.registry.reserve(&id)?;
                    placements.push((id, child_position));
                }
            }
        }

        // All stack cuboids share one mesh and material; only their rigid-body
        // transforms and IDs differ.
        let mesh_handle = self.meshes.add(Shape::Cuboid(size).mesh(1, false));
        let material_handle = material(&mut self.materials, options.properties.color, 0.65);
        for (id, child_position) in placements {
            self.spawn_rigid_with_handles(
                Shape::Cuboid(size),
                child_position,
                &options,
                id,
                group.clone(),
                StressObjectKind::Rigid,
                mesh_handle.clone(),
                material_handle.clone(),
            );
        }
        Ok(format!("ok group={group} count={total} shape=cuboid"))
    }

    fn spawn_car(
        &mut self,
        vehicle_id: Option<String>,
        position: Option<Vec3>,
        rotation: Quat,
        id: Option<String>,
        linear_velocity: Vec3,
        angular_velocity: Vec3,
        mass: Option<f32>,
    ) -> Result<String, String> {
        let vehicle_id = vehicle_id.unwrap_or_else(|| self.content.vehicle.id.clone());
        let definition = self
            .catalog
            .vehicle(&vehicle_id)
            .cloned()
            .ok_or_else(|| format!("unknown vehicle: {vehicle_id}"))?;
        let position = position.unwrap_or_else(|| {
            let x = self.content.map.spawn[0] + definition.spawn[0];
            let z = self.content.map.spawn[1] + definition.spawn[1];
            Vec3::new(x, height_at(&self.content.map, x, z) + 1.25, z)
        });
        let id = self.registry.allocate(id, "car")?;
        let root = spawn_vehicle_with_rotation(
            &mut self.commands,
            &self.asset_server,
            &mut self.materials,
            definition,
            position,
            rotation,
        );
        self.commands.entity(root).insert((
            StressObject {
                id: id.clone(),
                group: id.clone(),
                kind: StressObjectKind::Car,
                label: vehicle_id.clone(),
            },
            LinearVelocity(linear_velocity),
            AngularVelocity(angular_velocity),
        ));
        if let Some(mass) = mass {
            self.commands.entity(root).insert(Mass(mass));
        }
        Ok(format!("ok id={id} kind=car vehicle={vehicle_id}"))
    }

    fn objects_response(&self) -> Result<String, String> {
        let mut objects: Vec<(String, String, StressObjectKind, String)> = self
            .objects
            .iter()
            .map(|(_, object, _)| {
                (
                    object.id.clone(),
                    object.group.clone(),
                    object.kind,
                    object.label.clone(),
                )
            })
            .collect();
        objects.sort_by(|a, b| a.0.cmp(&b.0));
        let groups: HashSet<&str> = objects
            .iter()
            .map(|(_, group, _, _)| group.as_str())
            .collect();
        let shown = objects
            .iter()
            .take(64)
            .map(|(id, group, kind, label)| format!("{id}:{}:{}:{label}", kind.as_str(), group))
            .collect::<Vec<_>>()
            .join(",");
        let truncated = if objects.len() > 64 {
            format!(",truncated={}", objects.len() - 64)
        } else {
            String::new()
        };
        Ok(format!(
            "ok count={} groups={} ids={shown}{truncated}",
            objects.len(),
            groups.len()
        ))
    }

    fn clear_objects(&mut self) -> Result<String, String> {
        let targets: HashSet<Entity> = self.objects.iter().map(|(entity, _, _)| entity).collect();
        let wheels: Vec<Entity> = self
            .wheels
            .iter()
            .filter(|(_, wheel)| targets.contains(&wheel.vehicle))
            .map(|(entity, _)| entity)
            .collect();
        let joints: Vec<Entity> = self
            .suspension_joints
            .iter()
            .filter(|(_, joint)| targets.contains(&joint.body1) || targets.contains(&joint.body2))
            .map(|(entity, _)| entity)
            .collect();
        let count = targets.len();
        // Wheels and suspension joints are unparented in the vehicle design;
        // explicitly remove them before recursively despawning car roots.
        for entity in joints.into_iter().chain(wheels).chain(targets) {
            self.commands.entity(entity).despawn();
        }
        Ok(format!("ok cleared={count}"))
    }

    fn apply_force(&mut self, request: ForceRequest) -> Result<String, String> {
        let mut targets: Vec<Entity> = self
            .objects
            .iter()
            .filter(|(_, object, _)| force_target_matches(object, &request.target))
            .map(|(entity, _, _)| entity)
            .collect();
        match request.target.as_str() {
            "player" => {
                // Spawned cars carry a StressObject marker; the original
                // free-roam player does not. Prefer that unmarked root so
                // `player` remains deterministic with multiple cars.
                if let Some((entity, _, _)) =
                    self.vehicles.iter().find(|(_, _, stress)| stress.is_none())
                {
                    targets.push(entity);
                }
            }
            "all" | "*" | "car" | "cars" => {
                targets.extend(self.vehicles.iter().map(|(entity, _, _)| entity));
            }
            _ => {}
        }
        targets.sort();
        targets.dedup();
        if targets.is_empty() {
            return Err(format!("unknown stress target: {}", request.target));
        }

        let dt = self.time.delta_secs().clamp(0.001, 0.02);
        let mut affected = 0_usize;
        for entity in targets {
            let mass = {
                let Ok((_, mut forces, rigid_body, mass)) = self.forces.get_mut(entity) else {
                    continue;
                };
                if !rigid_body.is_dynamic() {
                    continue;
                }
                if request.impulse {
                    if let Some(point) = request.point {
                        forces.apply_linear_impulse_at_point(request.vector, point);
                    } else {
                        forces.apply_linear_impulse(request.vector);
                    }
                    if request.torque != Vec3::ZERO {
                        forces.apply_angular_impulse(request.torque);
                    }
                } else {
                    if let Some(point) = request.point {
                        forces.apply_force_at_point(request.vector, point);
                    } else {
                        forces.apply_force(request.vector);
                    }
                    if request.torque != Vec3::ZERO {
                        forces.apply_torque(request.torque);
                    }
                }
                mass.value()
            };
            if let Ok((_, mut body, _)) = self.soft_bodies.get_mut(entity) {
                body.apply_external_force(
                    request.vector,
                    request.point,
                    if request.impulse { 1.0 } else { dt },
                    mass,
                );
            }
            affected += 1;
        }
        if affected == 0 {
            return Err(format!("target is not a dynamic body: {}", request.target));
        }
        Ok(format!(
            "ok target={} affected={affected} mode={}",
            request.target,
            if request.impulse { "impulse" } else { "force" }
        ))
    }
}

fn force_target_matches(object: &StressObject, target: &str) -> bool {
    match target {
        "all" | "*" => true,
        "rigid" => object.kind == StressObjectKind::Rigid,
        "soft" | "softbody" | "soft-body" => object.kind == StressObjectKind::Soft,
        "car" | "cars" => object.kind == StressObjectKind::Car,
        _ => object.id == target || object.group == target,
    }
}

// ---------------------------------------------------------------------------
// Primitive mesh helpers

fn subdivided_cuboid(size: Vec3, resolution: u32) -> Mesh {
    let n = resolution.max(1) as usize;
    let half = size * 0.5;
    let faces = [
        // origin, full U edge, full V edge, outward normal
        (
            Vec3::new(-half.x, -half.y, half.z),
            Vec3::new(size.x, 0.0, 0.0),
            Vec3::new(0.0, size.y, 0.0),
            Vec3::Z,
        ),
        (
            Vec3::new(half.x, -half.y, -half.z),
            Vec3::new(-size.x, 0.0, 0.0),
            Vec3::new(0.0, size.y, 0.0),
            Vec3::NEG_Z,
        ),
        (
            Vec3::new(half.x, -half.y, half.z),
            Vec3::new(0.0, 0.0, -size.z),
            Vec3::new(0.0, size.y, 0.0),
            Vec3::X,
        ),
        (
            Vec3::new(-half.x, -half.y, -half.z),
            Vec3::new(0.0, 0.0, size.z),
            Vec3::new(0.0, size.y, 0.0),
            Vec3::NEG_X,
        ),
        (
            Vec3::new(-half.x, half.y, half.z),
            Vec3::new(size.x, 0.0, 0.0),
            Vec3::new(0.0, 0.0, -size.z),
            Vec3::Y,
        ),
        (
            Vec3::new(-half.x, -half.y, -half.z),
            Vec3::new(size.x, 0.0, 0.0),
            Vec3::new(0.0, 0.0, size.z),
            Vec3::NEG_Y,
        ),
    ];
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for (origin, u_edge, v_edge, normal) in faces {
        let base = positions.len() as u32;
        for j in 0..=n {
            for i in 0..=n {
                let u = i as f32 / n as f32;
                let v = j as f32 / n as f32;
                positions.push((origin + u_edge * u + v_edge * v).to_array());
                normals.push(normal.to_array());
                uvs.push([u, v]);
            }
        }
        for j in 0..n {
            for i in 0..n {
                let a = base + j as u32 * (n as u32 + 1) + i as u32;
                let b = a + 1;
                let c = a + n as u32 + 1;
                let d = c + 1;
                indices.extend_from_slice(&[a, b, d, a, d, c]);
            }
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_indices(Indices::U32(indices))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rigid_shapes_and_properties() {
        let command = parse_command(
            "spawn cuboid 1 8 2 2 4 6 dynamic density=1000 friction=0.7 restitution=0.2 id=box",
        )
        .unwrap();
        let StressCommand::Spawn(SpawnRequest::Shape {
            shape: Shape::Cuboid(size),
            options,
            soft: false,
        }) = command
        else {
            panic!("expected rigid cuboid");
        };
        assert_eq!(size, Vec3::new(2.0, 4.0, 6.0));
        assert_eq!(options.body, BodyKind::Dynamic);
        assert_eq!(options.position, Some(Vec3::new(1.0, 8.0, 2.0)));
        assert_eq!(options.properties.density, 1000.0);
        assert_eq!(options.properties.friction, 0.7);
        assert_eq!(options.id.as_deref(), Some("box"));

        assert!(matches!(
            parse_command("sphere position=0,5,0 radius=2 body=static"),
            Ok(StressCommand::Spawn(SpawnRequest::Shape {
                shape: Shape::Sphere(radius),
                options,
                ..
            })) if radius == 2.0 && options.body == BodyKind::Static
        ));
        assert!(matches!(
            parse_command("cylinder 0 5 0 0.5 3"),
            Ok(StressCommand::Spawn(SpawnRequest::Shape {
                shape: Shape::Cylinder { radius, height },
                ..
            })) if radius == 0.5 && height == 3.0
        ));
    }

    #[test]
    fn parses_stacks_soft_shapes_cars_and_forces() {
        assert!(matches!(
            parse_command("stack 0 0 0 10 10 10 1 1 1 dynamic id=stack"),
            Ok(StressCommand::Spawn(SpawnRequest::Stack {
                counts: [10, 10, 10],
                options,
                ..
            })) if options.id.as_deref() == Some("stack")
        ));
        assert!(matches!(
            parse_command("soft cuboid 0 4 0 2 2 2 resolution=6 density=500"),
            Ok(StressCommand::Spawn(SpawnRequest::Shape {
                soft: true,
                options,
                ..
            })) if options.resolution == 6 && options.properties.density == 500.0
        ));
        assert!(matches!(
            parse_command("car dune_rattler 1 3 2 0.5 id=car"),
            Ok(StressCommand::Spawn(SpawnRequest::Car {
                vehicle_id: Some(id),
                position: Some(position),
                ..
            })) if id == "dune_rattler" && position == Vec3::new(1.0, 3.0, 2.0)
        ));
        assert!(matches!(
            parse_command("force stack 100 0 0 point=1,2,3 torque=0,1,0"),
            Ok(StressCommand::Force(request))
                if request.target == "stack"
                    && request.vector == Vec3::new(100.0, 0.0, 0.0)
                    && request.point == Some(Vec3::new(1.0, 2.0, 3.0))
                    && request.torque == Vec3::Y
        ));
        assert!(matches!(
            parse_command("impulse box impulse=5,0,0"),
            Ok(StressCommand::Force(request)) if request.impulse
        ));
        assert!(matches!(
            parse_command("spawn stack 10x10x10 dynamic density=10 id=bigstack"),
            Ok(StressCommand::Spawn(SpawnRequest::Stack {
                counts: [10, 10, 10],
                options,
                ..
            })) if options.id.as_deref() == Some("bigstack")
        ));
        assert!(matches!(
            parse_command("stack position=0,0,0 count=2x3x4 size=1,1,1"),
            Ok(StressCommand::Spawn(SpawnRequest::Stack {
                counts: [2, 3, 4],
                ..
            }))
        ));
        assert!(parse_command("car dune_rattler 0 2 0 0.5 yaw=1").is_err());
        assert!(parse_command("spawn cuboid 0 0 nope").is_err());
        assert!(parse_command("soft sphere 0 0 0 radius=-1").is_err());
        assert!(parse_command("force box 1 2").is_err());
    }

    #[test]
    fn ids_are_unique_and_stack_mesh_density_is_real() {
        let mut registry = StressRegistry::default();
        assert_eq!(
            registry.allocate(Some("box".into()), "shape").unwrap(),
            "box"
        );
        assert!(registry.allocate(Some("box".into()), "shape").is_err());
        registry.reserve("stack-0-0-0").unwrap();
        assert!(registry.reserve("stack-0-0-0").is_err());

        let coarse = subdivided_cuboid(Vec3::ONE, 1);
        let fine = subdivided_cuboid(Vec3::ONE, 3);
        assert!(fine.count_vertices() > coarse.count_vertices());
        let coarse_body = DeformableBody::new(&coarse, Affine3A::IDENTITY).unwrap();
        let fine_body = DeformableBody::new(&fine, Affine3A::IDENTITY).unwrap();
        assert!(fine_body.rest_positions.len() > coarse_body.rest_positions.len());
        assert!(!fine_body.springs.is_empty());
    }
}
