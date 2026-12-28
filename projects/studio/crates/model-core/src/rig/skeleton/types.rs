//! Core SHA skeleton data types.

use glam::{Mat3, Vec3};

use crate::config::BoneName;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RigStatus {
    Draft,
    /// Reserved for the deferred annotation confirmation loop.
    #[allow(dead_code)]
    Confirmed,
}

#[derive(Clone)]
pub struct SkeletonBone {
    pub name: String,
    pub parent: Option<String>,
    pub head: Vec3,
    pub tail: Vec3,
    pub deform: bool,
    /// Local basis (columns X, Y, Z) in character space; `+Y` runs head→tail.
    pub axes: Mat3,
}

impl SkeletonBone {
    /// Resolve the stable name back into the frozen `BoneName` contract.
    pub fn name_id(&self) -> Option<BoneName> {
        BoneName::parse(&self.name)
    }
}

#[derive(Clone)]
pub struct DraftSkeleton {
    pub status: RigStatus,
    pub bones: Vec<SkeletonBone>,
    pub character_height: f32,
}

impl DraftSkeleton {
    pub fn bone(&self, name: &str) -> Option<&SkeletonBone> {
        self.bones.iter().find(|bone| bone.name == name)
    }
}
