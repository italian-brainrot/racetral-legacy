use std::path::Path;

use avian3d::prelude::{ColliderConstructor, ColliderConstructorHierarchy};
use bevy::{gltf::GltfAssetLabel, prelude::*};

/// Load the first scene of a Blender-exported GLB with a normalized asset path.
pub fn scene_handle(asset_server: &AssetServer, path: &Path) -> Handle<WorldAsset> {
    let path = path.to_string_lossy().replace('\\', "/");
    asset_server.load(GltfAssetLabel::Scene(0).from_asset(path))
}

/// Build exact static collision from every imported mesh primitive.
///
/// A convex hull would fill in the rock's clefts and other concavities. Static
/// triangle meshes preserve the authored surface, including its node transforms
/// and any instance scale/rotation applied to the prop root.
pub fn static_mesh_collision() -> ColliderConstructorHierarchy {
    ColliderConstructorHierarchy::new(ColliderConstructor::TrimeshFromMesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use avian3d::{parry::shape::ShapeType, prelude::Collider};

    #[test]
    fn static_props_use_triangle_meshes_not_convex_hulls() {
        let hierarchy = static_mesh_collision();
        assert!(matches!(
            hierarchy.default_constructor,
            Some(ColliderConstructor::TrimeshFromMesh)
        ));

        // Check the actual Avian shape as well as the constructor choice. This
        // guards against accidentally replacing the static path with a hull.
        let mesh = crate::graphics::box_mesh(Vec3::ONE);
        let collider = Collider::trimesh_from_mesh(&mesh).expect("box mesh should collide");
        assert_eq!(collider.shape().shape_type(), ShapeType::TriMesh);
    }
}
