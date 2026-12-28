//! Slice 28: moves on any bone.
//!
//! A pose may move any bone (`mw.pose(spine=mw.Point(0, -0.1, 0))`): the bone's head is offset in
//! its parent's turned frame (world axes for a bone without a parent), which is exactly a glTF
//! node translation added to the bone's rest offset. The root bone's move keeps its old meaning.

use crate::anim::Clip;
use crate::rig::Skeleton;

/// Moves smaller than this (metres) count as no move.
pub const MOVE_EPS_M: f64 = 1e-9;

/// Indices of the bones of `skel` that any clip in `clips` moves (in bone order). The root is
/// included when it moves; callers that always export the root's translation skip it.
pub fn moved_bones(skel: &Skeleton, clips: &[Clip]) -> Vec<usize> {
    let mut out = Vec::new();
    for bi in 0..skel.bones.len() {
        let moved = clips.iter().any(|c| {
            c.keys
                .iter()
                .any(|(_, pose)| pose.move_for_bone(skel, bi).length() > MOVE_EPS_M)
        });
        if moved {
            out.push(bi);
        }
    }
    out
}
