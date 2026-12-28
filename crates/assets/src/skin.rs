//! Indexed GLB character parts sharing a bind space. Joint deltas rotate
//! around bind pivots in model axes and propagate to descendants.
pub mod actor;
pub mod blend;
mod cuff;
mod layers;
pub use cuff::Cuff;
pub mod director;
mod drape;
pub use drape::Around;
pub mod dynamics;
pub mod gaze;
pub mod hold;
pub mod rest;
mod ik;
mod plant;
mod walk;
pub use walk::WalkCycle;
mod player;
pub mod reduce;
use glam::{Mat4, Quat, Vec3};
use gltf::Node;
pub use plant::{Leg, Stance};
pub use player::{Playback, Player};
use std::collections::HashMap;

#[derive(Clone)]
struct Joint {
    name: String,
    pivot: Vec3,
    bind: Mat4,
    parent: Option<usize>,
}

#[derive(Clone, Default)]
pub struct Skin {
    joints: Vec<Joint>,
    /// Bind position, linear colour, joint indices, weights and surface normal.
    pub vertices: Vec<[[f32; 4]; 5]>,
    pub indices: Vec<u32>,
    /// A texture coordinate for each vertex added by `append`, `attach` or `mount`.
    pub uvs: Vec<[f32; 2]>,
    pub uv1: Vec<[f32; 2]>,
    /// Runs of `indices` and the material in `materials` that paints each, or none
    /// for flat colour. They follow each other and cover every index those calls added.
    pub sections: Vec<(std::ops::Range<u32>, Option<u32>)>,
    pub materials: Vec<crate::Material>,
    /// The images the materials name.
    pub textures: Vec<crate::Texture>,
    /// Shape keys (glTF morph targets), one per name. Parts appended later add to
    /// the key of the same name, so hair and clothes follow the body.
    pub morphs: Vec<Morph>,
    /// What `reshape` started from, so the next call starts there too.
    rest: Option<Rest>,
    build: Fit,
    /// How far `shift_joint` has moved each joint from where the clips have it. Empty: nowhere.
    shifted: Vec<Vec3>,
    /// Vertices `mount` and `attach` hung on one joint. They move as it moves.
    carried: Vec<(std::ops::Range<u32>, usize)>,
    /// The triangles each appended mesh brought, by the mesh's name in its file.
    meshes: Vec<(String, std::ops::Range<u32>)>,
    /// Triangles that are not drawn, with the corners they had.
    hidden: HashMap<u32, [u32; 3]>,
    /// Masks for a mesh that is not appended yet.
    waiting: Vec<Hide>,
    /// Joints on which the cloth below the hips hangs.
    drape: Option<std::sync::Arc<drape::Drape>>,
}
/// Triangles of one mesh that something worn over it covers, so they are not
/// drawn and cannot show through. A part's file carries them in its mesh's
/// `extras.hides`: `{"mesh": "body", "triangles": [12, 13, 40]}`, or a list of
/// those. Triangles count from zero through the named mesh's primitives in
/// the order of the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Hide {
    pub mesh: String,
    pub triangles: Vec<u32>,
}
fn masks(hides: &serde_json::Value) -> Result<Vec<Hide>, String> {
    let one = |mask: &serde_json::Value| {
        let mesh = mask["mesh"].as_str().ok_or("hides: expected a mesh name")?;
        let triangles = serde_json::from_value(mask["triangles"].clone())
            .map_err(|_| "hides: expected a list of triangle numbers")?;
        Ok::<_, String>(Hide {
            mesh: mesh.to_owned(),
            triangles,
        })
    };
    match hides {
        serde_json::Value::Null => Ok(vec![]),
        serde_json::Value::Array(all) => all.iter().map(one).collect(),
        mask => Ok(vec![one(mask)?]),
    }
}
fn extras(mesh: &gltf::Mesh<'_>) -> serde_json::Value {
    mesh.extras()
        .as_ref()
        .and_then(|raw| serde_json::from_str(raw.get()).ok())
        .unwrap_or_default()
}
/// Whether a GLB draws a skinned mesh, read from its JSON alone.
pub fn is_skinned(bytes: &[u8]) -> Result<bool, String> {
    let file = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
    Ok(file
        .nodes()
        .any(|n| n.skin().is_some() && n.mesh().is_some()))
}
/// The names of a GLB's animation clips, in file order.
pub fn clip_names(bytes: &[u8]) -> Result<Vec<String>, String> {
    let file = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
    Ok(file
        .animations()
        .map(|a| a.name().unwrap_or_default().to_owned())
        .collect())
}
/// The masks a part's file carries, for a part that is drawn as its own skin
/// and not appended to the body's. `Skin::hide` applies one.
pub fn hides(bytes: &[u8]) -> Result<Vec<Hide>, String> {
    let doc = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
    let mut out = vec![];
    for mesh in doc.meshes() {
        out.extend(masks(&extras(&mesh)["hides"])?);
    }
    Ok(out)
}
/// Where a joint lies on another skeleton (`Skin::carry`): a point at rest `from + d` goes to
/// `to + by * d`.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub from: Vec3,
    pub to: Vec3,
    pub by: glam::Mat3,
}
#[derive(Clone)]
struct Rest {
    vertices: Vec<[[f32; 4]; 5]>,
    joints: Vec<(Vec3, Mat4)>,
    weights: Vec<f32>,
}
/// How far a build moved each joint of a rig from where its animation expects it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fit(Vec<(Option<usize>, Vec3)>);
impl Fit {
    /// Move a palette made for the rig at rest onto the build, as `Skin::fit` does.
    pub fn apply(&self, palette: &mut [Mat4]) {
        if self.0.is_empty() {
            return;
        }
        assert_eq!(palette.len(), self.0.len(), "another rig's palette");
        // Where each joint's own turning has carried it, on top of its offset.
        let mut carried = vec![Vec3::ZERO; palette.len()];
        for (i, &(parent, offset)) in self.0.iter().enumerate() {
            carried[i] = match parent {
                // A longer thigh swings the knee through a wider arc. Moving a
                // palette never changes how it turns, so reading the parent
                // after it was moved is the same as reading it before.
                Some(p) => carried[p] + glam::Mat3::from_mat4(palette[p]) * (offset - self.0[p].1),
                None => offset,
            };
            palette[i] =
                Mat4::from_translation(carried[i]) * palette[i] * Mat4::from_translation(-offset);
        }
    }
}
/// A shape key: how far each vertex it touches moves, and how its normal turns,
/// when the key is fully on. Vertices it leaves alone are not listed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Morph {
    /// From the mesh's `extras.targetNames`, or the key's number in its mesh.
    pub name: String,
    pub moves: Vec<Move>,
    /// Joints the key moves, by their place in the rig, and how far in the
    /// model's bind space. From the mesh's `extras.joint_offsets`.
    pub joints: Vec<(u32, [f32; 3])>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub vertex: u32,
    pub position: [f32; 3],
    pub normal: [f32; 3],
}
/// What a shape key holds for the vertices it touches. A sparse accessor with
/// nothing under it is read entry by entry and not vertex by vertex, so a face
/// key on a whole person costs what the face costs.
pub(crate) fn deltas(
    accessor: &gltf::Accessor<'_>,
    data: &[u8],
    count: u32,
) -> Result<Vec<(u32, [f32; 3])>, String> {
    use gltf::accessor::{DataType, Dimensions, Iter, sparse::IndexType};
    if accessor.count() != count as usize {
        return Err("shape key of another size".into());
    }
    if accessor.data_type() != DataType::F32 || accessor.dimensions() != Dimensions::Vec3 {
        return Err("shape key is not three floats a vertex".into());
    }
    let mut out = vec![];
    match (accessor.view(), accessor.sparse()) {
        (None, Some(sparse)) => {
            let n = sparse.count();
            let bytes = |view: gltf::buffer::View<'_>, offset: usize, len: usize| {
                let start = view.offset() + offset;
                (view.buffer().index() == 0)
                    .then(|| data.get(start..start + len))
                    .flatten()
                    .ok_or("shape key outside the file")
            };
            let (indices, values) = (sparse.indices(), sparse.values());
            let width = match indices.index_type() {
                IndexType::U8 => 1,
                IndexType::U16 => 2,
                IndexType::U32 => 4,
            };
            let index = bytes(indices.view(), indices.offset(), n * width)?;
            let value = bytes(values.view(), values.offset(), n * 12)?;
            for (index, value) in index.chunks_exact(width).zip(value.as_chunks::<12>().0) {
                let mut wide = [0; 4];
                wide[..width].copy_from_slice(index);
                let v = u32::from_le_bytes(wide);
                if v >= count {
                    return Err("shape key names a vertex past the end".into());
                }
                let part = |k: usize| f32::from_le_bytes(value[k * 4..][..4].try_into().unwrap());
                out.push((v, [part(0), part(1), part(2)]));
            }
        }
        _ => {
            let all = Iter::<[f32; 3]>::new(accessor.clone(), |b| (b.index() == 0).then_some(data))
                .ok_or("missing shape key")?;
            out.extend(all.enumerate().map(|(v, value)| (v as u32, value)));
        }
    }
    if !out
        .iter()
        .all(|(_, value)| value.iter().all(|x| x.is_finite()))
    {
        return Err("shape key is not finite".into());
    }
    out.retain(|(_, value)| *value != [0.; 3]);
    Ok(out)
}
/// How the rounded normal of every point near a moved vertex turns when a key
/// that brought no normals is fully on. Points are vertices that share a
/// position, so a seam in the texture does not become a seam in the light.
struct Turns {
    base: u32,
    /// The point each vertex of the primitive belongs to.
    point: Vec<u32>,
    /// The primitive's vertices sorted by point, and where each point's run starts.
    members: (Vec<u32>, Vec<u32>),
    /// The same for the triangles around each point.
    faces: (Vec<[u32; 3]>, Vec<u32>),
    /// Scratch: how far a key moves each vertex, and the key that last looked at each point.
    moved: Vec<Vec3>,
    seen: Vec<u32>,
    key: u32,
}
impl Turns {
    fn new(vertices: &[[[f32; 4]; 5]], base: u32, indices: &[u32]) -> Self {
        let count = vertices.len() - base as usize;
        let place = |v: u32| [0, 1, 2].map(|k| vertices[(base + v) as usize][0][k].to_bits());
        let mut sorted: Vec<u32> = (0..count as u32).collect();
        sorted.sort_unstable_by_key(|v| place(*v));
        let mut point = vec![0; count];
        let mut starts = vec![];
        for (i, &v) in sorted.iter().enumerate() {
            if i == 0 || place(v) != place(sorted[i - 1]) {
                starts.push(i as u32);
            }
            point[v as usize] = starts.len() as u32 - 1;
        }
        let points = starts.len();
        starts.push(count as u32);
        let triangles = indices.as_chunks::<3>().0;
        let of = |v: u32| point[(v - base) as usize] as usize;
        let mut runs = vec![0u32; points + 1];
        for &v in triangles.iter().flatten() {
            runs[of(v) + 1] += 1;
        }
        for i in 0..points {
            runs[i + 1] += runs[i];
        }
        let mut around = vec![[0; 3]; runs[points] as usize];
        let mut next = runs.clone();
        for corners in triangles {
            for &v in corners {
                around[next[of(v)] as usize] = *corners;
                next[of(v)] += 1;
            }
        }
        Self {
            base,
            members: (sorted, starts),
            faces: (around, runs),
            moved: vec![Vec3::ZERO; count],
            seen: vec![0; points],
            point,
            key: 0,
        }
    }
    fn of(&mut self, vertices: &[[[f32; 4]; 5]], moved: &HashMap<u32, Vec3>) -> Vec<(u32, Vec3)> {
        let base = self.base;
        for (v, by) in moved {
            self.moved[(v - base) as usize] = *by;
        }
        self.key += 1;
        let run = |starts: &[u32], point: usize| starts[point] as usize..starts[point + 1] as usize;
        let mut out = vec![];
        // Every point of every triangle that has a moved corner.
        for v in moved.keys() {
            let around = run(&self.faces.1, self.point[(v - base) as usize] as usize);
            for corner in around.flat_map(|face| self.faces.0[face]) {
                let point = self.point[(corner - base) as usize] as usize;
                if std::mem::replace(&mut self.seen[point], self.key) == self.key {
                    continue;
                }
                // Larger triangles weigh more, as the cross product's length does.
                let normal = |on: bool| {
                    let place = |v: u32| {
                        let rest = Vec3::from_slice(&vertices[v as usize][0]);
                        if on {
                            rest + self.moved[(v - base) as usize]
                        } else {
                            rest
                        }
                    };
                    self.faces.0[run(&self.faces.1, point)]
                        .iter()
                        .map(|[a, b, c]| (place(*b) - place(*a)).cross(place(*c) - place(*a)))
                        .sum::<Vec3>()
                        .try_normalize()
                };
                if let (Some(before), Some(after)) = (normal(false), normal(true))
                    && (after - before).length_squared() > 1e-10
                {
                    let members = &self.members.0[run(&self.members.1, point)];
                    out.extend(members.iter().map(|&v| (base + v, after - before)));
                }
            }
        }
        for v in moved.keys() {
            self.moved[(v - base) as usize] = Vec3::ZERO;
        }
        out
    }
}

fn visit(
    node: Node<'_>,
    parent: Option<usize>,
    bind: &HashMap<usize, (usize, Mat4)>,
    remap: &mut [usize],
    joints: &mut Vec<Joint>,
) {
    let mut parent = parent;
    if let Some(&(i, matrix)) = bind.get(&node.index()) {
        let pivot = matrix.transform_point3(Vec3::ZERO);
        let name = node.name().unwrap_or("").to_owned();
        let index = joints
            .iter()
            .position(|j| j.name == name && j.parent == parent && j.pivot.distance(pivot) < 1e-5)
            .unwrap_or_else(|| {
                joints.push(Joint {
                    name,
                    bind: matrix,
                    pivot,
                    parent,
                });
                joints.len() - 1
            });
        remap[i] = index;
        parent = Some(index);
    }
    for child in node.children() {
        visit(child, parent, bind, remap, joints)
    }
}
impl Skin {
    /// The number of the shape key with this name, for `reshape`'s weights.
    pub fn morph(&self, name: &str) -> Option<usize> {
        self.morphs.iter().position(|m| m.name == name)
    }
    fn key(&mut self, name: &str) -> usize {
        self.morph(name).unwrap_or_else(|| {
            self.morphs.push(Morph {
                name: name.to_owned(),
                ..Morph::default()
            });
            self.morphs.len() - 1
        })
    }
    /// Give the character the build these shape-key weights describe: `weights[i]`
    /// is for `morphs[i]`, and keys past the end of the slice stay off. Every call
    /// starts from the shape at rest, so the weights are the whole build and not a
    /// change to the last one.
    ///
    /// `vertices` become the new shape, with normals turned to match. Joints the
    /// keys move take their new places, so `matrices`, the foot and reach helpers
    /// and `mount` all work on the build, and what was mounted on a joint goes
    /// with it. A palette sampled from a `Clip` or a `Player` is still for the rig
    /// at rest: pass it through `fit` once before anything else reads it.
    pub fn reshape(&mut self, weights: &[f32]) {
        self.unshape();
        let mut vertices = self.vertices.clone();
        let mut shift = vec![Vec3::ZERO; self.joints.len()];
        let on = || {
            self.morphs
                .iter()
                .zip(weights)
                .filter(|(_, w)| **w != 0. && w.is_finite())
        };
        if on().next().is_none() {
            return;
        }
        for (morph, &w) in on() {
            for m in &morph.moves {
                let [place, _, _, _, normal] = &mut vertices[m.vertex as usize];
                for (at, by) in place.iter_mut().zip(m.position) {
                    *at += by * w;
                }
                for (at, by) in normal.iter_mut().zip(m.normal) {
                    *at += by * w;
                }
            }
            for &(joint, offset) in &morph.joints {
                shift[joint as usize] += Vec3::from(offset) * w;
            }
        }
        // Only what a key touched has left unit length, and doing one twice is harmless.
        for (morph, _) in on() {
            for m in &morph.moves {
                let rest = Vec3::from_slice(&self.vertices[m.vertex as usize][4]);
                let v = &mut vertices[m.vertex as usize];
                let n = Vec3::from_slice(&v[4]).try_normalize().unwrap_or(rest);
                v[4] = n.extend(0.).to_array();
            }
        }
        for (run, joint) in &self.carried {
            for v in &mut vertices[run.start as usize..run.end as usize] {
                for (at, by) in v[0].iter_mut().zip(shift[*joint].to_array()) {
                    *at += by;
                }
            }
        }
        self.rest = Some(Rest {
            vertices: std::mem::replace(&mut self.vertices, vertices),
            joints: self.joints.iter().map(|j| (j.pivot, j.bind)).collect(),
            weights: weights.to_vec(),
        });
        if shift.iter().any(|offset| *offset != Vec3::ZERO) {
            for (j, offset) in self.joints.iter_mut().zip(&shift) {
                j.pivot += *offset;
                j.bind = Mat4::from_translation(*offset) * j.bind;
            }
            self.build = self.fit_of(&shift);
        }
    }
    /// What a palette of the clips needs with the joints moved this far by the build.
    fn fit_of(&self, shift: &[Vec3]) -> Fit {
        let own = |i: usize| self.shifted.get(i).copied().unwrap_or_default() + shift.get(i).copied().unwrap_or_default();
        Fit(self.joints.iter().enumerate().map(|(i, j)| (j.parent, own(i))).collect())
    }
    fn shift(&mut self, key: &str, joint: usize, offset: &serde_json::Value) -> Result<(), String> {
        let offset: [f32; 3] = serde_json::from_value(offset.clone())
            .ok()
            .filter(|o: &[f32; 3]| o.iter().all(|x| x.is_finite()))
            .ok_or("joint_offsets: expected three numbers")?;
        if offset == [0.; 3] {
            return Ok(());
        }
        let at = self.key(key);
        let joints = &mut self.morphs[at].joints;
        match joints.iter().find(|(j, _)| *j == joint as u32) {
            // Parts on one skeleton each say where the key moves it.
            Some((_, was)) if Vec3::from(*was).distance(offset.into()) < 1e-5 => {}
            Some(_) => return Err(format!("parts disagree on how {key} moves a joint")),
            None => joints.push((joint as u32, offset)),
        }
        Ok(())
    }
    /// Move the whole figure at rest onto another skeleton with the same joints: every point,
    /// normal and shape key by its own joints and weights, and the joints themselves. Joints keep
    /// how they are turned, so the same clips play. `place` has the last word on where a point
    /// lies: it gets the vertex as it was and its new place. `frames` has one entry for each joint.
    pub fn carry(
        &mut self,
        frames: &[Frame],
        place: impl Fn(&[[f32; 4]; 5], Vec3) -> Vec3,
    ) -> Result<(), String> {
        if frames.len() != self.joints.len() {
            return Err("carry: a frame for each joint is needed".into());
        }
        self.at_rest(|skin| {
            let turned: Vec<glam::Mat3> = frames.iter().map(|f| f.by.inverse().transpose()).collect();
            // A shape key's joints first: each moves with the bone above it.
            let mut offsets = vec![Vec3::ZERO; frames.len()];
            let mut after = offsets.clone();
            for key in &mut skin.morphs {
                if key.joints.is_empty() {
                    continue;
                }
                offsets.fill(Vec3::ZERO);
                for (j, o) in &key.joints {
                    offsets[*j as usize] = Vec3::from(*o);
                }
                for (i, joint) in skin.joints.iter().enumerate() {
                    let (by, before, moved) = joint.parent.map_or((frames[i].by, Vec3::ZERO, Vec3::ZERO), |p| {
                        (frames[p].by, offsets[p], after[p])
                    });
                    after[i] = moved + by * (offsets[i] - before);
                }
                for m in &mut key.moves {
                    let v = &skin.vertices[m.vertex as usize];
                    let d = Vec3::from(m.position);
                    let (mut to, mut n) = (Vec3::ZERO, Vec3::ZERO);
                    for (&j, &w) in v[2].iter().zip(&v[3]).filter(|(_, w)| **w != 0.) {
                        let j = j as usize;
                        to += w * (after[j] + frames[j].by * (d - offsets[j]));
                        n += w * (turned[j] * Vec3::from(m.normal));
                    }
                    m.position = to.to_array();
                    m.normal = n.to_array();
                }
                // A point the key left where it was has no move, but on the new bones its own may
                // go somewhere: shorter legs bring other shoulders down. It goes along, or a
                // sleeve stays behind while the hand goes.
                let rests: Vec<Vec3> = (0..frames.len()).map(|j| after[j] - frames[j].by * offsets[j]).collect();
                if rests.iter().any(|r| r.length_squared() > 1e-12) {
                    let mut moved = vec![false; skin.vertices.len()];
                    for m in &key.moves {
                        moved[m.vertex as usize] = true;
                    }
                    for (i, v) in skin.vertices.iter().enumerate().filter(|(i, _)| !moved[*i]) {
                        let to: Vec3 = v[2].iter().zip(&v[3]).filter(|(_, w)| **w != 0.).map(|(&j, &w)| w * rests[j as usize]).sum();
                        if to.length_squared() > 1e-12 {
                            key.moves.push(Move { vertex: i as u32, position: to.to_array(), normal: [0.; 3] });
                        }
                    }
                }
                key.joints = after
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| o.length_squared() > 1e-14)
                    .map(|(j, o)| (j as u32, o.to_array()))
                    .collect();
            }
            for key in &mut skin.morphs {
                if !key.joints.is_empty() {
                    continue;
                }
                for m in &mut key.moves {
                    let v = &skin.vertices[m.vertex as usize];
                    let (mut to, mut n) = (Vec3::ZERO, Vec3::ZERO);
                    for (&j, &w) in v[2].iter().zip(&v[3]).filter(|(_, w)| **w != 0.) {
                        to += w * (frames[j as usize].by * Vec3::from(m.position));
                        n += w * (turned[j as usize] * Vec3::from(m.normal));
                    }
                    m.position = to.to_array();
                    m.normal = n.to_array();
                }
            }
            for v in &mut skin.vertices {
                let (p, normal) = (Vec3::from_slice(&v[0]), Vec3::from_slice(&v[4]));
                let (mut to, mut n) = (Vec3::ZERO, Vec3::ZERO);
                for (&j, &w) in v[2].iter().zip(&v[3]).filter(|(_, w)| **w != 0.) {
                    let f = &frames[j as usize];
                    to += w * (f.to + f.by * (p - f.from));
                    n += w * (turned[j as usize] * normal);
                }
                let to = place(v, to);
                v[0] = to.extend(1.).to_array();
                v[4] = n.try_normalize().unwrap_or(normal).extend(0.).to_array();
            }
            for (joint, f) in skin.joints.iter_mut().zip(frames) {
                joint.bind = Mat4::from_translation(f.to - joint.pivot) * joint.bind;
                joint.pivot = f.to;
            }
            Ok(())
        })
    }
    /// Move the place of one joint at rest, where the points that hang on it have been moved. The clips
    /// go on turning it as they did (`fit`).
    pub fn shift_joint(&mut self, name: &str, by: Vec3) -> Result<(), String> {
        self.at_rest(|skin| {
            let index = skin.unique(name)?;
            let joint = &mut skin.joints[index];
            joint.bind = Mat4::from_translation(by) * joint.bind;
            joint.pivot += by;
            skin.shifted.resize(skin.joints.len(), Vec3::ZERO);
            skin.shifted[index] += by;
            skin.build = skin.fit_of(&[]);
            Ok(())
        })
    }
    /// Back to the shape at rest. Returns the weights it had, if it had a build.
    fn unshape(&mut self) -> Option<Vec<f32>> {
        let rest = self.rest.take()?;
        self.vertices = rest.vertices;
        for (j, (pivot, bind)) in self.joints.iter_mut().zip(rest.joints) {
            (j.pivot, j.bind) = (pivot, bind);
        }
        self.build = if self.shifted.is_empty() { Fit::default() } else { self.fit_of(&[]) };
        Some(rest.weights)
    }
    /// Add to the rig as it is at rest, then give it its build back.
    fn at_rest<T>(
        &mut self,
        add: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let weights = self.unshape();
        let out = add(self);
        if let Some(weights) = weights {
            self.reshape(&weights);
        }
        out
    }
    /// Keep the build and forget how to change it: the shape keys and the shape
    /// at rest are dropped, which for a person with many keys is most of the
    /// skin's memory. For someone whose build is fixed, once every part is on.
    /// `fit` still works, and a later `mount` lands on the moved joint.
    pub fn settle(&mut self) {
        self.rest = None;
        self.morphs = vec![];
    }
    /// Give `parent` joints of its own for what moves softly on it, such as the jaw and the brows on a
    /// head: each has its name and its place at rest, and `shares` says how much of what a point hangs
    /// on `parent` with goes over to each of them. For a figure whose build is kept (`settle`). Clips
    /// that don't know the new joints leave them with `parent`.
    pub fn split<const N: usize>(&mut self, parent: &str, joints: [(&str, Vec3); N], shares: &[(u32, [f32; N])]) -> Result<(), String> {
        if self.rest.is_some() {
            return Err("split: the build is not kept yet".into());
        }
        let above = self.unique(parent)?;
        let first = self.joints.len();
        for (name, pivot) in joints {
            self.joints.push(Joint { name: name.to_owned(), pivot, bind: Mat4::from_translation(pivot), parent: Some(above) });
        }
        // The build moved them as far as it moved what they are on.
        if let Some(&along) = self.shifted.get(above) {
            self.shifted.resize(first, Vec3::ZERO);
            self.shifted.resize(self.joints.len(), along);
        }
        if let Some(&(_, along)) = self.build.0.get(above) {
            self.build.0.resize(self.joints.len(), (Some(above), along));
        }
        for (vertex, shares) in shares {
            let v = self.vertices.get_mut(*vertex as usize).ok_or("split: no such point")?;
            let Some(own) = (0..4).find(|&k| v[2][k] == above as f32 && v[3][k] > 0.) else { continue };
            let whole = v[3][own];
            let most = shares.iter().sum::<f32>().max(1.);
            for (j, share) in shares.iter().enumerate().filter(|(_, s)| **s > 0.004) {
                let Some(free) = (0..4).find(|&k| k != own && v[3][k] <= 0.) else { break };
                let part = whole * share / most;
                (v[2][free], v[3][free]) = ((first + j) as f32, part);
                v[3][own] -= part;
            }
            v[3][own] = v[3][own].max(0.);
        }
        Ok(())
    }
    /// Keep the fitted skeleton for animation and equipment sockets after the
    /// renderer takes ownership of a fixed outfit. Creation and portrait views
    /// that still need the mesh must retain the original skin instead.
    pub fn into_skeleton(self) -> Self {
        Self {
            joints: self.joints,
            build: self.build,
            shifted: self.shifted,
            drape: self.drape,
            // Empty keys can identify a skeleton and its animation set.
            morphs: self.morphs.into_iter()
                .filter(|m| m.moves.is_empty() && m.joints.is_empty()).collect(),
            ..Self::default()
        }
    }
    /// The mesh with its surfaces and nothing that moves or reshapes it.
    pub fn geometry(&self) -> Self {
        Self {
            vertices: self.vertices.clone(),
            indices: self.indices.clone(),
            uvs: self.uvs.clone(),
            uv1: self.uv1.clone(),
            sections: self.sections.clone(),
            materials: self.materials.clone(),
            textures: self.textures.clone(),
            ..Self::default()
        }
    }
    /// This figure with the fewer triangles `with` names, for the same skeleton
    /// and clips. It has no shape keys and leaves out the images, which are the
    /// original's.
    pub fn reduced(&self, with: &reduce::Reduced) -> Self {
        let pick = |from: &[[f32; 2]]| if from.len() == self.vertices.len() {
            with.vertices.iter().map(|v| from[v[1] as usize]).collect()
        } else {
            vec![]
        };
        Self {
            vertices: with.vertices.iter().map(|&[place, look]| {
                let (p, l) = (&self.vertices[place as usize], &self.vertices[look as usize]);
                [p[0], l[1], p[2], p[3], l[4]]
            }).collect(),
            indices: with.indices.clone(),
            uvs: pick(&self.uvs),
            uv1: pick(&self.uv1),
            sections: with.sections.iter()
                .map(|(run, k)| (run.clone(), self.sections.get(*k as usize).and_then(|s| s.1)))
                .collect(),
            materials: self.materials.clone(),
            joints: self.joints.clone(),
            build: self.build.clone(),
            shifted: self.shifted.clone(),
            // Every field is named, so that a new one has to be thought of here.
            textures: vec![],
            morphs: vec![],
            rest: None,
            carried: vec![],
            meshes: vec![],
            hidden: HashMap::new(),
            waiting: vec![],
            drape: self.drape.clone(),
        }
    }
    /// Move a palette made for the rig at rest onto this build: each joint turns
    /// about where `reshape` put it. Call it once on every palette a `Clip` or a
    /// `Player` gives, before the foot and reach helpers and before drawing. A
    /// palette from `matrices` is already for the build. Does nothing when no
    /// joint was moved.
    pub fn fit(&self, palette: &mut [Mat4]) {
        self.build.apply(palette);
    }
    /// `fit` for a caller that does not keep the skin.
    pub fn fitting(&self) -> Fit {
        self.build.clone()
    }
    /// Stop drawing the triangles a worn part covers. In `indices` each one
    /// becomes three times the same corner, which draws nothing and casts no
    /// shadow, so `sections` and every other triangle keep their places. A
    /// skin made into an `Animator` afterwards is drawn without them; one made
    /// before has to be made again. `append` does this by itself for a part
    /// whose file carries masks, whichever of the two is appended first.
    pub fn hide(&mut self, hide: &Hide) -> Result<(), String> {
        let mut named = self.meshes.iter().filter(|(name, _)| *name == hide.mesh);
        let run = match (named.next(), named.next()) {
            (Some((_, run)), None) => run.clone(),
            (None, _) => return Err(format!("hides: no mesh named {}", hide.mesh)),
            _ => return Err(format!("hides: several meshes named {}", hide.mesh)),
        };
        if hide.triangles.iter().any(|t| *t >= run.len() as u32) {
            return Err(format!("hides: {} has {} triangles", hide.mesh, run.len()));
        }
        for t in &hide.triangles {
            let at = ((run.start + t) * 3) as usize;
            let corners = [self.indices[at], self.indices[at + 1], self.indices[at + 2]];
            // Hidden twice is hidden once, and the first corners are the real ones.
            self.hidden.entry(run.start + t).or_insert(corners);
            self.indices[at..at + 3].fill(corners[0]);
        }
        Ok(())
    }
    /// Draw every triangle again, and forget masks waiting for their mesh.
    pub fn show_all(&mut self) {
        for (triangle, corners) in self.hidden.drain() {
            let at = triangle as usize * 3;
            self.indices[at..at + 3].copy_from_slice(&corners);
        }
        self.waiting.clear();
    }
    /// How many triangles are hidden.
    pub fn hidden(&self) -> usize {
        self.hidden.len()
    }
    /// The triangles an appended mesh brought, as a run of `indices` in threes.
    pub fn mesh(&self, name: &str) -> Option<std::ops::Range<u32>> {
        self.meshes
            .iter()
            .find(|(mesh, _)| mesh == name)
            .map(|(_, run)| run.clone())
    }
    /// Whether any triangle was authored with rounded shading: normals that
    /// differ across it or lean away from its face.
    pub fn rounded(&self) -> bool {
        self.indices.as_chunks::<3>().0.iter().any(|corners| {
            let corner =
                |part: usize| corners.map(|i| Vec3::from_slice(&self.vertices[i as usize][part]));
            // A hidden triangle has no face to lean from.
            corners[0] != corners[1] && !crate::faceted(corner(0), corner(4))
        })
    }
    fn section(&mut self, start: u32, paint: Option<u32>) {
        let end = self.indices.len() as u32;
        match self.sections.last_mut() {
            Some((run, image)) if *image == paint && run.end == start => run.end = end,
            _ if start < end => self.sections.push((start..end, paint)),
            _ => {}
        }
    }
    /// A joint of the skin's own hanging on `parent`, which no clip knows: it goes where its
    /// parent goes until a pose says otherwise. For a skin that will not be reshaped again.
    pub fn hang_joint(&mut self, name: &str, parent: &str, pivot: Vec3) -> Result<usize, String> {
        let above = self.unique(parent)?;
        let at = self.joints.len();
        self.joints.push(Joint { name: name.into(), parent: Some(above), pivot, bind: Mat4::from_translation(pivot) });
        if !self.build.0.is_empty() {
            let moved = self.build.0[above].1;
            self.build.0.push((Some(above), moved));
        }
        if let Some(&moved) = self.shifted.get(above) {
            self.shifted.resize(at, Vec3::ZERO);
            self.shifted.push(moved);
        }
        Ok(at)
    }
    /// Align an authored socket at the named joint. The offset is relative
    /// to the bind pivot in model axes. Return the added triangle range.
    pub fn mount(
        &mut self,
        joint: &str,
        asset: &crate::Asset,
        socket: &str,
        offset: Mat4,
    ) -> Result<std::ops::Range<u32>, String> {
        self.at_rest(|skin| {
            let j = &skin.joints[skin.unique(joint)?];
            let local = j.bind.inverse()
                * Mat4::from_translation(j.pivot)
                * offset
                * asset.socket(socket)?.inverse();
            let first = (skin.indices.len() / 3) as u32;
            skin.attach_at_rest(joint, asset, local)?;
            Ok(first..(skin.indices.len() / 3) as u32)
        })
    }
    /// Mount rigid local geometry at a named bone. Its vertices share the
    /// character's skinning and shadow passes without an extra draw call.
    pub fn attach(&mut self, name: &str, asset: &crate::Asset, offset: Mat4) -> Result<(), String> {
        self.at_rest(|skin| skin.attach_at_rest(name, asset, offset))
    }
    fn attach_at_rest(
        &mut self,
        name: &str,
        asset: &crate::Asset,
        offset: Mat4,
    ) -> Result<(), String> {
        let index = self.unique(name)?;
        let hung = self.vertices.len() as u32;
        let joint = &self.joints[index];
        let pose = joint.bind * offset;
        let normal = glam::Mat3::from_mat4(pose).inverse().transpose();
        if !pose.is_finite() || !normal.is_finite() {
            return Err("invalid attachment transform".into());
        }
        let first = self.materials.len() as u32;
        let images = self.textures.len() as u32;
        self.materials
            .extend(asset.materials.iter().map(|m| m.clone().shifted(images)));
        self.textures.extend(asset.textures.iter().cloned());
        for root in &asset.roots {
            root.visit(&mut |node| {
                for (triangle, paint) in node.triangles.iter().zip(&node.paints) {
                    let start = self.indices.len() as u32;
                    for v in triangle {
                        self.indices.push(self.vertices.len() as u32);
                        self.vertices.push([
                            pose.transform_point3(v.position).extend(1.).to_array(),
                            v.color,
                            [index as f32, 0., 0., 0.],
                            [1., 0., 0., 0.],
                            (normal * v.normal).normalize().extend(0.).to_array(),
                        ]);
                        self.uvs.push(v.uv);
                        self.uv1.push(v.uv1);
                    }
                    self.section(start, paint.map(|material| first + material));
                }
            })
        }
        self.carried.push((hung..self.vertices.len() as u32, index));
        Ok(())
    }
    /// CPU reference for the four-influence GPU deformation. Use this off
    /// the draw path to measure posed bounds and contact with scenery.
    pub fn posed_positions(&self, pose: &[Mat4]) -> Result<Vec<Vec3>, String> {
        if pose.len() != self.joints.len() {
            return Err("palette size mismatch".into());
        }
        self.vertices
            .iter()
            .map(|vertex| {
                let mut p = Vec3::ZERO;
                for (&id, &w) in vertex[2].iter().zip(&vertex[3]) {
                    if id.fract() != 0. || id < 0. {
                        return Err("invalid skin index".to_owned());
                    }
                    let matrix = pose.get(id as usize).ok_or("missing skin matrix")?;
                    p += (*matrix * glam::Vec4::from_array(vertex[0])).truncate() * w;
                }
                if !p.is_finite() {
                    return Err("non-finite posed vertex".into());
                }
                Ok(p)
            })
            .collect()
    }
    /// The joints' names, in palette order.
    pub fn joint_names(&self) -> Vec<&str> {
        self.joints.iter().map(|j| j.name.as_str()).collect()
    }
    /// Current fitted global rest frames, in the same order as joint_names and parents.
    /// Multiply a frame on the left by its pose palette entry for a posed joint.
    /// Use the inverse of each rest frame for glTF inverseBindMatrices.
    pub fn bind_matrices(&self) -> Vec<Mat4> {
        self.joints.iter().map(|j| j.bind).collect()
    }
    /// Each joint's parent, by its place in the palette. A parent comes before its children.
    pub fn parents(&self) -> Vec<Option<usize>> {
        self.joints.iter().map(|j| j.parent).collect()
    }
    pub fn matrices(&self, pose: impl Fn(&str) -> Quat) -> Vec<Mat4> {
        let mut out = Vec::with_capacity(self.joints.len());
        for j in &self.joints {
            let parent = j.parent.map_or(Mat4::IDENTITY, |index| out[index]);
            out.push(
                parent
                    * Mat4::from_translation(j.pivot)
                    * Mat4::from_quat(pose(&j.name))
                    * Mat4::from_translation(-j.pivot),
            );
        }
        out
    }
    /// Append a self-contained part with one skin and indexed triangles. Its
    /// shape keys join the rig's by name. A key may also move joints: the mesh's
    /// `extras.joint_offsets` gives, for a key's name, an `[x, y, z]` in the bind
    /// space of the model for each joint's name. (A list in the order of the
    /// keys, or of the skin's joints, is read too.)
    pub fn append(
        &mut self,
        bytes: &[u8],
        color: impl Fn(&str, [f32; 3]) -> [f32; 3],
    ) -> Result<(), String> {
        self.at_rest(|skin| skin.append_at_rest(bytes, color))
    }
    fn append_at_rest(
        &mut self,
        bytes: &[u8],
        color: impl Fn(&str, [f32; 3]) -> [f32; 3],
    ) -> Result<(), String> {
        let doc = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
        let data = doc.blob.as_deref().ok_or("missing GLB payload")?;
        let buffer = |b: gltf::Buffer<'_>| (b.index() == 0).then_some(data);
        let mut skins = doc.skins();
        let skin = skins.next().ok_or("missing skin")?;
        if skins.next().is_some() {
            return Err("expected one skin".into());
        }
        let matrices = skin
            .reader(buffer)
            .read_inverse_bind_matrices()
            .ok_or("missing bind matrices")?;
        let mut bind = HashMap::new();
        for (i, (n, m)) in skin.joints().zip(matrices).enumerate() {
            let p = Mat4::from_cols_array_2d(&m).inverse();
            if !p.is_finite() {
                return Err("bad bind matrix".into());
            }
            bind.insert(n.index(), (i, p));
        }
        let mut remap = vec![usize::MAX; skin.joints().len()];
        for root in doc
            .default_scene()
            .or_else(|| doc.scenes().next())
            .ok_or("missing scene")?
            .nodes()
        {
            visit(root, None, &bind, &mut remap, &mut self.joints);
        }
        if remap.contains(&usize::MAX) {
            return Err("missing joint".into());
        }
        let start = self.indices.len();
        let mut found = crate::Materials::new(&doc);
        let first = self.materials.len() as u32;
        let mut worn = vec![];
        for mesh in doc
            .nodes()
            .filter(|n| n.skin().is_some())
            .filter_map(|n| n.mesh())
        {
            let extras = extras(&mesh);
            let brought = (self.indices.len() / 3) as u32;
            worn.extend(masks(&extras["hides"])?);
            let names: Vec<String> =
                serde_json::from_value(extras["targetNames"].clone()).unwrap_or_default();
            let named = |key: usize| names.get(key).cloned().unwrap_or_else(|| key.to_string());
            // Keys keep the order the file names them in, whatever moves joints.
            for name in &names {
                self.key(name);
            }
            let joint = |name: &str| {
                let mut found = skin
                    .joints()
                    .enumerate()
                    .filter(|(_, n)| n.name() == Some(name));
                match (found.next(), found.next()) {
                    (Some((i, _)), None) => Ok(remap[i]),
                    (None, _) => Err(format!("joint_offsets: no joint named {name}")),
                    _ => Err(format!("joint_offsets: several joints named {name}")),
                }
            };
            let mut offsets = |key: &str, joints: &serde_json::Value| -> Result<(), String> {
                use serde_json::Value;
                match joints {
                    Value::Object(by_name) => by_name
                        .iter()
                        .try_for_each(|(name, offset)| self.shift(key, joint(name)?, offset)),
                    Value::Array(all) if all.len() == remap.len() => all
                        .iter()
                        .zip(&remap)
                        .try_for_each(|(offset, joint)| self.shift(key, *joint, offset)),
                    _ => Err("joint_offsets: expected a joint's name or every joint".into()),
                }
            };
            match &extras["joint_offsets"] {
                serde_json::Value::Null => {}
                serde_json::Value::Object(keys) => keys
                    .iter()
                    .try_for_each(|(key, joints)| offsets(key, joints))?,
                serde_json::Value::Array(keys) => keys
                    .iter()
                    .enumerate()
                    .try_for_each(|(key, joints)| offsets(&named(key), joints))?,
                _ => return Err("joint_offsets: expected a key's name or every key".into()),
            }
            for p in mesh.primitives() {
                if p.mode() != gltf::mesh::Mode::Triangles {
                    return Err("expected triangles".into());
                }
                let m = p.material();
                let [r, g, b, _] = m.pbr_metallic_roughness().base_color_factor();
                let [r, g, b] = color(m.name().unwrap_or(""), [r, g, b]);
                let reader = p.reader(buffer);
                let mut uvs = reader.read_tex_coords(0).map(|t| t.into_f32());
                let mut uv1 = reader.read_tex_coords(1).map(|t| t.into_f32());
                // COLOR_0 multiplies the base colour, as glTF has it.
                let mut colors = reader.read_colors(0).map(|c| c.into_rgba_f32());
                let paint = found
                    .of(&m, data, uvs.is_some(), uv1.is_some())?
                    .map(|material| first + material);
                let run = self.indices.len() as u32;
                let mut normals = reader.read_normals().ok_or("missing normals")?;
                let ids = reader.read_joints(0).ok_or("missing joints")?.into_u16();
                let weights = reader.read_weights(0).ok_or("missing weights")?.into_f32();
                let base = self.vertices.len() as u32;
                for (([x, y, z], ids), weights) in reader
                    .read_positions()
                    .ok_or("missing positions")?
                    .zip(ids)
                    .zip(weights)
                {
                    if ids.iter().any(|&i| i as usize >= remap.len()) {
                        return Err("bad joint index".into());
                    }
                    let tint = colors.as_mut().and_then(Iterator::next).unwrap_or([1.; 4]);
                    let second = match &mut uv1 {
                        Some(v) => v.next().ok_or("short TEXCOORD_1")?,
                        None => [0.; 2],
                    };
                    if !second.iter().chain(&tint).all(|v| v.is_finite()) {
                        return Err("bad UV or colour".into());
                    }
                    self.uv1.push(second);
                    let [nx, ny, nz] = normals.next().ok_or("short normals")?;
                    self.vertices.push([
                        [x, y, z, 1.],
                        [r * tint[0], g * tint[1], b * tint[2], 1.],
                        ids.map(|i| remap[i as usize] as f32),
                        weights,
                        [nx, ny, nz, 0.],
                    ]);
                    let uv = uvs.as_mut().and_then(Iterator::next).unwrap_or([0.; 2]);
                    if !uv[0].is_finite() || !uv[1].is_finite() {
                        return Err("bad texture coordinate".into());
                    }
                    self.uvs.push(uv);
                }
                let indices = reader.read_indices().ok_or("missing indices")?.into_u32();
                if !indices.len().is_multiple_of(3) {
                    return Err("incomplete triangle".into());
                }
                for i in indices {
                    if i >= self.vertices.len() as u32 - base {
                        return Err("invalid vertex index".into());
                    }
                    self.indices.push(base + i);
                }
                self.section(run, paint);
                let count = self.vertices.len() as u32 - base;
                let mut turns = None;
                for (key, target) in p.morph_targets().enumerate() {
                    let read = |values: Option<gltf::Accessor<'_>>| {
                        let values = values.map(|a| deltas(&a, data, count)).transpose()?;
                        let at = |(v, value): (u32, [f32; 3])| (base + v, Vec3::from(value));
                        Ok::<_, String>(
                            values.map(|v| v.into_iter().map(at).collect::<HashMap<_, _>>()),
                        )
                    };
                    let moved = read(target.positions())?.unwrap_or_default();
                    let turned = match read(target.normals())? {
                        Some(turned) => turned,
                        // A key without normals still has to shade as its new shape.
                        None => {
                            let turns = turns.get_or_insert_with(|| {
                                Turns::new(&self.vertices, base, &self.indices[run as usize..])
                            });
                            turns.of(&self.vertices, &moved).into_iter().collect()
                        }
                    };
                    let mut touched: Vec<u32> =
                        moved.keys().chain(turned.keys()).copied().collect();
                    touched.sort_unstable();
                    touched.dedup();
                    let at = self.key(&named(key));
                    self.morphs[at]
                        .moves
                        .extend(touched.into_iter().map(|vertex| Move {
                            vertex,
                            position: moved.get(&vertex).map_or([0.; 3], |p| p.to_array()),
                            normal: turned.get(&vertex).map_or([0.; 3], |n| n.to_array()),
                        }));
                }
            }
            let name = mesh.name().unwrap_or("").to_owned();
            self.meshes
                .push((name, brought..(self.indices.len() / 3) as u32));
        }
        if self.indices.len() == start {
            return Err("empty skin".into());
        }
        // What this part covers, and what earlier parts were waiting to cover.
        worn.append(&mut self.waiting);
        for hide in worn {
            if self.meshes.iter().any(|(name, _)| *name == hide.mesh) {
                self.hide(&hide)?;
            } else {
                self.waiting.push(hide);
            }
        }
        let images = self.textures.len() as u32;
        self.materials
            .extend(found.list.into_iter().map(|m| m.shifted(images)));
        self.textures.extend(found.textures);
        Ok(())
    }
}

/// A named empty node of a skinned model, such as the wick of a lantern it carries.
#[derive(Clone, Debug, PartialEq)]
pub struct Socket {
    pub name: String,
    /// The joint it hangs from, by its place in the palette. None stands still in the model.
    joint: Option<usize>,
    /// Its place in the rig's bind space.
    at: Vec3,
    /// The length of its own x axis there: 1, or what the model says with the node's scale.
    pub wide: f32,
    /// The way of its own y axis in the rig's bind space, a metre long.
    up: Vec3,
}
impl Socket {
    /// Which way its y axis looks under this palette.
    pub fn up(&self, palette: &[Mat4]) -> Vec3 {
        self.joint.map_or(self.up, |j| palette[j].transform_vector3(self.up)).normalize_or(Vec3::Y)
    }
    /// How the joint it hangs from has turned from its rest under this palette.
    pub fn turn(&self, palette: &[Mat4]) -> Quat {
        self.joint.map_or(Quat::IDENTITY, |j| palette[j].to_scale_rotation_translation().1.normalize())
    }
    /// Where a body with this palette and placement carries the point.
    pub fn posed(&self, palette: &[Mat4], place: &glam::Affine3A) -> Vec3 {
        let at = self.joint.map_or(self.at, |j| palette[j].transform_point3(self.at));
        place.transform_point3(at)
    }
}
/// The joint `name` of `rig` as a point to follow, at the joint's own place. None without one joint
/// of that name.
pub fn joint_socket(rig: &Skin, name: &str) -> Option<Socket> {
    let joint = rig.unique(name).ok()?;
    let bind = rig.joints[joint].bind;
    Some(Socket {
        name: name.to_owned(), joint: Some(joint), at: bind.transform_point3(Vec3::ZERO),
        wide: bind.x_axis.truncate().length(), up: bind.y_axis.truncate().normalize_or(Vec3::Y),
    })
}
/// The empty nodes of the GLB `rig` was loaded from. Each follows the nearest joint above
/// it. A clip that moves the empty node itself does not move the socket.
pub fn sockets(bytes: &[u8], rig: &Skin) -> Result<Vec<Socket>, String> {
    fn walk(node: Node<'_>, parent: (Option<usize>, Mat4), joints: &HashMap<usize, usize>, rig: &Skin, out: &mut Vec<Socket>) {
        let (joint, world) = match joints.get(&node.index()) {
            Some(&j) => (Some(j), rig.joints[j].bind),
            None => (parent.0, parent.1 * Mat4::from_cols_array_2d(&node.transform().matrix())),
        };
        if !joints.contains_key(&node.index()) && node.mesh().is_none()
            && let Some(name) = node.name()
        {
            out.push(Socket { name: name.to_owned(), joint, at: world.transform_point3(Vec3::ZERO), wide: world.x_axis.truncate().length(), up: world.y_axis.truncate().normalize_or(Vec3::Y) });
        }
        for child in node.children() {
            walk(child, (joint, world), joints, rig, out)
        }
    }
    let doc = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
    let mut joints = HashMap::new();
    for node in doc.skins().next().ok_or("missing skin")?.joints() {
        joints.insert(node.index(), rig.unique(node.name().unwrap_or(""))?);
    }
    let mut out = vec![];
    for root in doc.default_scene().or_else(|| doc.scenes().next()).ok_or("missing scene")?.nodes() {
        walk(root, (None, Mat4::IDENTITY), &joints, rig, &mut out)
    }
    Ok(out)
}

/// Authored STEP and LINEAR animation for a single skinned GLB. Channels may use
/// different key times. Each sample produces the same palette as Skin::matrices.
#[derive(Clone)]
#[cfg_attr(feature = "import-cache", derive(serde::Serialize, serde::Deserialize))]
pub struct Clip {
    duration: f32,
    nodes: Vec<(usize, Option<usize>)>,
    rest: Vec<(Vec3, Quat, Vec3)>,
    tracks: Vec<Track>,
    palette: Vec<(usize, Mat4)>,
}
#[derive(Clone)]
#[cfg_attr(feature = "import-cache", derive(serde::Serialize, serde::Deserialize))]
struct Track {
    linear: bool,
    node: usize,
    times: Vec<f32>,
    values: Values,
}
#[derive(Clone)]
#[cfg_attr(feature = "import-cache", derive(serde::Serialize, serde::Deserialize))]
enum Values {
    Translation(Vec<Vec3>),
    Rotation(Vec<Quat>),
    Scale(Vec<Vec3>),
}
/// A validated animation file bound to one skeleton. Import a body's clips
/// together so the document, joint matching and scene walk are shared.
pub struct ClipSource {
    doc: gltf::Gltf,
    nodes: Vec<(usize, Option<usize>)>,
    rest: Vec<(Vec3, Quat, Vec3)>,
    palette: Vec<(usize, Mat4)>,
}
impl ClipSource {
    pub fn new(bytes: &[u8], rig: &Skin) -> Result<Self, String> {
        let doc = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
        let data = doc.blob.as_deref().ok_or("missing GLB payload")?;
        let buffer = |b: gltf::Buffer<'_>| (b.index() == 0).then_some(data);
        let skin = doc.skins().next().ok_or("missing skin")?;
        let inverse = skin
            .reader(buffer)
            .read_inverse_bind_matrices()
            .ok_or("missing inverse bind")?;
        let mut palette = Vec::new();
        for (node, m) in skin.joints().zip(inverse) {
            palette.push((
                node.index(),
                Mat4::from_cols_array_2d(&m),
                node.name().unwrap_or(""),
            ));
        }
        let palette = rig
            .joints
            .iter()
            .map(|joint| {
                let mut matching = palette.iter().filter(|(_, _, n)| *n == joint.name);
                let &(node, m, _) = matching.next().ok_or("missing named joint")?;
                if matching.next().is_some() {
                    return Err("ambiguous joint name");
                }
                Ok((node, m))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut nodes = vec![];
        fn walk(n: Node<'_>, parent: Option<usize>, order: &mut Vec<(usize, Option<usize>)>) {
            order.push((n.index(), parent));
            for c in n.children() {
                walk(c, Some(n.index()), order)
            }
        }
        for n in doc
            .default_scene()
            .or_else(|| doc.scenes().next())
            .ok_or("no scene")?
            .nodes()
        {
            walk(n, None, &mut nodes)
        }
        let rest = doc
            .nodes()
            .map(|n| {
                let (t, r, s) = n.transform().decomposed();
                (Vec3::from(t), Quat::from_array(r), Vec3::from(s))
            })
            .collect();
        Ok(Self { doc, nodes, rest, palette })
    }

    pub fn clip(&self, name: &str) -> Result<Clip, String> {
        use gltf::animation::{Interpolation, util::ReadOutputs};
        let doc = &self.doc;
        let data = doc.blob.as_deref().ok_or("missing GLB payload")?;
        let buffer = |b: gltf::Buffer<'_>| (b.index() == 0).then_some(data);
        let clip = doc
            .animations()
            .find(|a| a.name() == Some(name))
            .ok_or("missing animation")?;
        let mut duration = 0f32;
        let mut tracks = vec![];
        for ch in clip.channels() {
            if ch.sampler().interpolation() == Interpolation::CubicSpline {
                return Err("cubic splines unsupported".into());
            }
            let reader = ch.reader(buffer);
            let times: Vec<_> = reader.read_inputs().ok_or("missing key times")?.collect();
            if times.is_empty()
                || times.iter().any(|t| !t.is_finite() || *t < 0.)
                || times.windows(2).any(|p| p[0] >= p[1])
            {
                return Err("invalid key times".into());
            }
            duration = duration.max(*times.last().unwrap());
            let values = match reader.read_outputs().ok_or("missing key values")? {
                ReadOutputs::Translations(v) => Values::Translation(v.map(Vec3::from).collect()),
                ReadOutputs::Scales(v) => Values::Scale(v.map(Vec3::from).collect()),
                ReadOutputs::Rotations(v) => {
                    Values::Rotation(v.into_f32().map(Quat::from_array).collect())
                }
                _ => return Err("unsupported animation target".into()),
            };
            let count = match &values {
                Values::Translation(v) | Values::Scale(v) => v.len(),
                Values::Rotation(v) => v.len(),
            };
            if count != times.len() {
                return Err("inconsistent key counts".into());
            }
            tracks.push(Track {
                linear: ch.sampler().interpolation() == Interpolation::Linear,
                node: ch.target().node().index(),
                times,
                values,
            })
        }
        Ok(Clip {
            duration,
            nodes: self.nodes.clone(),
            rest: self.rest.clone(),
            tracks,
            palette: self.palette.clone(),
        })
    }
}
/// All the named animations bound to a single rig. Keep optional clips'
/// errors local to the callers that actually ask for them.
#[cfg(feature = "import-cache")]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct ClipBank {
    clips: HashMap<String, Result<Clip, String>>,
    extras: HashMap<String, String>,
}
#[cfg(feature = "import-cache")]
impl ClipBank {
    pub fn load(bytes: &[u8], rig: &Skin, dir: Option<&std::path::Path>) -> Result<Self, String> {
        let make = || {
            let source = ClipSource::new(bytes, rig)?;
            let mut clips = HashMap::new();
            let mut extras = HashMap::new();
            for animation in source.doc.animations() {
                let Some(name) = animation.name() else { continue };
                clips.entry(name.to_owned()).or_insert_with(|| source.clip(name));
                let data = animation.extras().as_ref().map_or("null", |raw| raw.get());
                extras.insert(name.to_owned(), data.to_owned());
            }
            Ok(Self { clips, extras })
        };
        let Some(dir) = dir else { return make() };
        let mut recipe = crate::fingerprint::Recipe::new("gamewright.skin.clips.v1");
        recipe.add("animations", bytes)?;
        // Binding depends on the order and names of the receiving joints.
        recipe.add("joints", &serde_json::to_vec(&rig.joint_names()).map_err(|e| e.to_string())?)?;
        crate::cache::imported(dir, &recipe, bytes.len().saturating_mul(8), make)
    }

    pub fn clip(&self, name: &str) -> Result<Clip, String> {
        self.clips.get(name).ok_or("missing animation")?.clone()
    }

    pub fn extras(&self) -> Result<HashMap<String, serde_json::Value>, String> {
        self.extras.iter().map(|(name, raw)| {
            Ok((name.clone(), serde_json::from_str(raw).map_err(|e| e.to_string())?))
        }).collect()
    }
}

impl Clip {
    pub fn load(bytes: &[u8], name: &str, rig: &Skin) -> Result<Self, String> {
        ClipSource::new(bytes, rig)?.clip(name)
    }
    pub fn duration(&self) -> f32 {
        self.duration
    }
    pub fn sample(&self, seconds: f32) -> Vec<Mat4> {
        self.transforms(&self.local(seconds))
    }
    /// A sphere about the origin containing the entire clip. Rotation
    /// preserves length and linear channels stay between their keys. Bound
    /// each joint box in bind space, then include all parent translations
    /// and scales. This also covers poses never sampled during loading.
    pub fn swept_radius(&self, boxes: impl Iterator<Item = (usize, Vec3, Vec3)>) -> f32 {
        let mut spans: Vec<_> = self.rest.iter()
            .map(|(p, _, s)| (p.length(), s.abs().max_element())).collect();
        for track in &self.tracks {
            let (distance, scale) = &mut spans[track.node];
            match &track.values {
                Values::Translation(v) => for p in v { *distance = (*distance).max(p.length()); },
                Values::Scale(v) => for s in v { *scale = (*scale).max(s.abs().max_element()); },
                Values::Rotation(_) => {}
            }
        }
        for &(i, parent) in &self.nodes {
            if let Some(parent) = parent {
                let (d, s) = spans[parent];
                spans[i] = (d + s * spans[i].0, s * spans[i].1);
            }
        }
        let mut radius = 0f32;
        for (i, lo, hi) in boxes {
            let (node, inv) = self.palette[i];
            let (d, s) = spans[node];
            let centre = inv.transform_point3((lo + hi) * 0.5);
            let half = (hi - lo) * 0.5;
            let extent = inv.x_axis.truncate().abs() * half.x
                + inv.y_axis.truncate().abs() * half.y + inv.z_axis.truncate().abs() * half.z;
            radius = radius.max(d + s * (centre.abs() + extent).length());
        }
        radius * 1.0001 + 0.001
    }

    /// Blend two clips from the same rig before composing the hierarchy.
    /// Interpolating final skin matrices directly would squash rotating limbs.
    pub fn blend(&self, seconds: f32, other: &Self, other_seconds: f32, weight: f32) -> Vec<Mat4> {
        assert!(
            self.nodes == other.nodes && self.palette == other.palette,
            "incompatible clip rigs"
        );
        if weight <= 0. {
            return self.sample(seconds);
        }
        if weight >= 1. {
            return other.sample(other_seconds);
        }
        let mut pose = self.local(seconds);
        for ((t, r, s), (translation, rotation, scale)) in
            pose.iter_mut().zip(other.local(other_seconds))
        {
            *t = t.lerp(translation, weight);
            *r = r.normalize().slerp(rotation.normalize(), weight);
            *s = s.lerp(scale, weight);
        }
        self.transforms(&pose)
    }
    fn local(&self, seconds: f32) -> Vec<(Vec3, Quat, Vec3)> {
        let t = seconds.rem_euclid(self.duration.max(f32::EPSILON));
        self.at(t)
    }
    fn at(&self, t: f32) -> Vec<(Vec3, Quat, Vec3)> {
        let mut local = self.rest.clone();
        for track in &self.tracks {
            let i = track.times.partition_point(|k| *k <= t).saturating_sub(1);
            let j = (i + 1).min(track.times.len() - 1);
            let f = if track.linear && i != j {
                ((t - track.times[i]) / (track.times[j] - track.times[i])).clamp(0., 1.)
            } else {
                0.
            };
            let node = &mut local[track.node];
            match &track.values {
                Values::Translation(v) => node.0 = v[i].lerp(v[j], f),
                Values::Rotation(v) => node.1 = v[i].normalize().slerp(v[j].normalize(), f),
                Values::Scale(v) => node.2 = v[i].lerp(v[j], f),
            }
        }
        local
    }
    fn transforms(&self, local: &[(Vec3, Quat, Vec3)]) -> Vec<Mat4> {
        let mut world = vec![Mat4::IDENTITY; local.len()];
        for &(id, parent) in &self.nodes {
            let (t, r, s) = local[id];
            world[id] = parent.map_or(Mat4::IDENTITY, |p| world[p])
                * Mat4::from_scale_rotation_translation(s, r, t)
        }
        self.palette
            .iter()
            .map(|(id, inv)| world[*id] * *inv)
            .collect()
    }
}

#[test]
fn parts_and_attachments_keep_coordinates_and_number_their_materials_in_order() {
    use crate::fixture;
    let mut skin = Skin::default();
    for _ in 0..2 {
        skin.append(&fixture::glb(true), |_, c| c).unwrap();
    }
    let prop = crate::Asset::from_glb(&fixture::glb(false)).unwrap();
    skin.attach("root", &prop, Mat4::IDENTITY).unwrap();
    assert_eq!(skin.vertices.len(), 27);
    assert_eq!(skin.uvs.len(), 27);
    assert_eq!(skin.uvs[10], [1., 0.]);
    assert_eq!(skin.indices.len(), 27);
    assert_eq!(skin.textures.len(), 6);
    assert_eq!(skin.materials.len(), 6);
    // The second part's and the attachment's materials name their own images.
    assert_eq!(
        skin.materials[2].images(),
        [Some(2), Some(3), Some(2), Some(2)]
    );
    assert_eq!(skin.materials[5].images(), [Some(5), None, None, None]);
    assert_eq!(
        skin.sections,
        [
            (0..3, Some(0)),
            (3..6, None),
            (6..9, Some(1)),
            (9..12, Some(2)),
            (12..15, None),
            (15..18, Some(3)),
            (18..21, Some(4)),
            (21..24, None),
            (24..27, Some(5)),
        ]
    );
}

/// A skinned unit square facing +z with two shape keys, on a root joint with a
/// tip joint one up that holds the top edge. "wide" moves the right edge out
/// and brings normals. "tall" is sparse, lifts one corner toward the viewer
/// and brings none.
#[cfg(test)]
fn shaped_square(joint_offsets: serde_json::Value) -> Vec<u8> {
    let mut extras = serde_json::json!({});
    if !joint_offsets.is_null() {
        extras["joint_offsets"] = joint_offsets;
    }
    square("square", extras)
}
/// The same square under a mesh name, with more in its mesh's extras.
#[cfg(test)]
fn square(name: &str, more: serde_json::Value) -> Vec<u8> {
    square_painted(name, more, None)
}
/// The square with a COLOR_0 per corner and a half-red base colour, and no
/// second UV set.
#[cfg(test)]
fn square_painted(name: &str, more: serde_json::Value, colours: Option<[[f32; 4]; 4]>) -> Vec<u8> {
    use serde_json::json;
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut view = |bytes: Vec<u8>| {
        views.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len()}));
        bin.extend(bytes);
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        views.len() - 1
    };
    let floats = |values: &[f32]| {
        values
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<u8>>()
    };
    let ints = |values: &[u32]| {
        values
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<u8>>()
    };
    view(floats(&[0., 0., 0., 1., 0., 0., 1., 1., 0., 0., 1., 0.]));
    view(floats(&[[0., 0., 1.]; 4].concat()));
    let held: [u16; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
    view(held.iter().flat_map(|j| j.to_le_bytes()).collect());
    view(floats(&[[1., 0., 0., 0.]; 4].concat()));
    view(ints(&[0, 1, 2, 0, 2, 3]));
    let up = Mat4::from_translation(-Vec3::Y);
    view(floats(
        &[Mat4::IDENTITY.to_cols_array(), up.to_cols_array()].concat(),
    ));
    view(floats(&[0., 0., 0., 1., 0., 0., 1., 0., 0., 0., 0., 0.]));
    view(floats(&[0., 0., 0., 0.5, 0., 0., 0.5, 0., 0., 0., 0., 0.]));
    view(ints(&[2]));
    view(floats(&[0., 0., 1.]));
    if let Some(c) = colours {
        view(floats(&c.concat()));
    }
    let float = |view: u32, count: u32, kind: &str| json!({"bufferView": view, "componentType": 5126, "count": count, "type": kind});
    let mut extras = json!({"targetNames": ["wide", "tall"]});
    for (key, value) in more.as_object().into_iter().flatten() {
        extras[key] = value.clone();
    }
    let mut doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [
            {"mesh": 0, "skin": 0},
            {"name": "root", "children": [2]},
            {"name": "tip", "translation": [0., 1., 0.]}
        ],
        "skins": [{"joints": [1, 2], "inverseBindMatrices": 5}],
        "meshes": [{
            "name": name,
            "extras": extras,
            "primitives": [{
                "attributes": {"POSITION": 0, "NORMAL": 1, "JOINTS_0": 2, "WEIGHTS_0": 3},
                "indices": 4,
                "targets": [{"POSITION": 6, "NORMAL": 7}, {"POSITION": 8}]
            }]
        }],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0., 0., 0.], "max": [1., 1., 0.]},
            float(1, 4, "VEC3"),
            {"bufferView": 2, "componentType": 5123, "count": 4, "type": "VEC4"},
            float(3, 4, "VEC4"),
            {"bufferView": 4, "componentType": 5125, "count": 6, "type": "SCALAR"},
            float(5, 2, "MAT4"),
            {"bufferView": 6, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0., 0., 0.], "max": [1., 0., 0.]},
            float(7, 4, "VEC3"),
            {"componentType": 5126, "count": 4, "type": "VEC3", "min": [0., 0., 0.], "max": [0., 0., 1.],
             "sparse": {"count": 1, "indices": {"bufferView": 8, "componentType": 5125}, "values": {"bufferView": 9}}}
        ],
        "bufferViews": views,
        "buffers": [{"byteLength": bin.len()}]
    });
    if colours.is_some() {
        doc["accessors"]
            .as_array_mut()
            .unwrap()
            .push(float(10, 4, "VEC4"));
        let primitive = &mut doc["meshes"][0]["primitives"][0];
        primitive["attributes"]["COLOR_0"] = 9.into();
        primitive["material"] = 0.into();
        doc["materials"] = json!([{"name": "skin", "pbrMetallicRoughness": {"baseColorFactor": [0.5, 1., 1., 1.]}}]);
    }
    let mut text = doc.to_string().into_bytes();
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let mut out = Vec::new();
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend((28 + text.len() as u32 + bin.len() as u32).to_le_bytes());
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(text);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}
#[cfg(test)]
fn part(v: &[[f32; 4]; 5], i: usize) -> Vec3 {
    Vec3::from_slice(&v[i])
}
#[test]
fn shape_keys_are_read_sparse_by_name_and_move_positions_and_normals() {
    let bytes = shaped_square(serde_json::Value::Null);
    let mut skin = Skin::default();
    skin.append(&bytes, |_, c| c).unwrap();
    assert_eq!(
        skin.morphs
            .iter()
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>(),
        ["wide", "tall"]
    );
    assert_eq!((skin.morph("tall"), skin.morph("long")), (Some(1), None));
    // Only the two vertices of the right edge are kept.
    let moved = |vertex| Move {
        vertex,
        position: [1., 0., 0.],
        normal: [0.5, 0., 0.],
    };
    assert_eq!(skin.morphs[0].moves, [moved(1), moved(2)]);
    // The sparse key moves one corner and turns the normals of every corner near it.
    let tall = &skin.morphs[1].moves;
    assert_eq!(
        tall.iter().map(|m| m.vertex).collect::<Vec<_>>(),
        [0, 1, 2, 3]
    );
    assert_eq!(tall.iter().filter(|m| m.position != [0.; 3]).count(), 1);
    assert_eq!(tall[2].position, [0., 0., 1.]);

    // Off, each alone, and both together. Every build starts from rest.
    let rest = skin.vertices.clone();
    let mut build = |weights: &[f32]| {
        skin.reshape(weights);
        skin.vertices.clone()
    };
    assert_eq!(build(&[]), rest);
    assert_eq!(build(&[0., 0.]), rest);
    let wide = build(&[1.]);
    assert_eq!(part(&wide[1], 0), Vec3::new(2., 0., 0.));
    assert!(part(&wide[1], 4).abs_diff_eq(Vec3::new(0.5, 0., 1.).normalize(), 1e-6));
    assert_eq!(wide[0], rest[0]);
    assert_eq!(part(&build(&[0.5])[2], 0), Vec3::new(1.5, 1., 0.));
    let tall = build(&[0., 1.]);
    assert_eq!(part(&tall[2], 0), Vec3::new(1., 1., 1.));
    assert_eq!(part(&tall[1], 0), Vec3::new(1., 0., 0.));
    // Corner 1 belongs to one triangle and takes that triangle's new face.
    assert!(
        part(&tall[1], 4).abs_diff_eq(Vec3::new(0., -1., 1.).normalize(), 1e-5),
        "{}",
        part(&tall[1], 4)
    );
    assert!(tall.iter().all(|v| (part(v, 4).length() - 1.).abs() < 1e-5));
    assert!(part(&tall[2], 4).z < 0.99 && part(&tall[0], 4).z < 0.99);
    assert_eq!(part(&build(&[1., 1.])[2], 0), Vec3::new(2., 1., 1.));
    // Weights past one or below zero push further, and a broken one is left off.
    assert_eq!(part(&build(&[-1.])[1], 0), Vec3::new(0., 0., 0.));
    assert_eq!(build(&[f32::NAN]), rest);
    assert_eq!(build(&[]), rest);

    // A second part with keys of the same names joins them at its own vertices,
    // and the build the skin had is kept.
    skin.reshape(&[1.]);
    skin.append(&bytes, |_, c| c).unwrap();
    assert_eq!(skin.morphs.len(), 2);
    assert_eq!(
        skin.morphs[0]
            .moves
            .iter()
            .map(|m| m.vertex)
            .collect::<Vec<_>>(),
        [1, 2, 5, 6]
    );
    let wide = &skin.vertices;
    assert_eq!(
        (part(&wide[1], 0), part(&wide[5], 0)),
        (Vec3::new(2., 0., 0.), Vec3::new(2., 0., 0.))
    );
    assert_eq!(skin.matrices(|_| Quat::IDENTITY).len(), 2);

    // With its keys forgotten the build stays.
    let before = skin.vertices.clone();
    skin.settle();
    skin.reshape(&[]);
    assert!(skin.morphs.is_empty());
    assert_eq!(skin.vertices, before);
}
#[test]
fn a_shape_key_that_moves_a_joint_takes_the_skeleton_and_its_load_along() {
    use serde_json::json;
    let offsets = json!({"wide": {"tip": [0., 0.5, 0.]}, "long": {"root": [0.25, 0., 0.], "tip": [0.25, 0., 0.]}});
    let bytes = shaped_square(offsets.clone());
    let mut skin = Skin::default();
    skin.append(&bytes, |_, c| c).unwrap();
    // A key may move joints and no vertices.
    assert_eq!(
        skin.morphs
            .iter()
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>(),
        ["wide", "tall", "long"]
    );
    assert_eq!(skin.morphs[0].joints, [(1, [0., 0.5, 0.])]);
    let prop = crate::Asset::from_glb(&crate::fixture::glb(false)).unwrap();
    skin.attach("tip", &prop, Mat4::IDENTITY).unwrap();
    let hung = skin.vertices.len() - 1;
    let rest = (skin.vertices.clone(), skin.bind_position("tip").unwrap());
    assert_eq!(rest.1, Vec3::Y);

    // A palette for the rig at rest: the root turned a quarter, the tip an eighth.
    let pose = |name: &str| match name {
        "root" => Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        _ => Quat::from_rotation_x(std::f32::consts::FRAC_PI_4),
    };
    let sampled = skin.matrices(pose);
    let mut same = sampled.clone();
    skin.fit(&mut same);
    assert_eq!(same, sampled);

    skin.reshape(&[1., 0., 0.5]);
    let moved = Vec3::new(0.125, 0.5, 0.);
    assert_eq!(skin.bind_position("tip").unwrap(), Vec3::Y + moved);
    let tip = skin.joint_names().iter().position(|n| *n == "tip").unwrap();
    assert_eq!(skin.bind_matrices()[tip].transform_point3(Vec3::ZERO), Vec3::Y + moved);
    assert_eq!(skin.bind_position("root").unwrap(), Vec3::X * 0.125);
    // What hangs on the tip goes with it. The skin's own vertices move by their keys alone.
    assert!(part(&skin.vertices[hung], 0).abs_diff_eq(part(&rest.0[hung], 0) + moved, 1e-6));
    assert_eq!(part(&skin.vertices[3], 0), part(&rest.0[3], 0));
    // The palette sampled at rest, fitted, is the one the build's own joints give.
    let mut fitted = sampled.clone();
    skin.fit(&mut fitted);
    let own = skin.matrices(pose);
    assert_ne!(own, sampled);
    for (fitted, own) in fitted.iter().zip(&own) {
        assert!(fitted.abs_diff_eq(*own, 1e-5), "{fitted} {own}");
    }
    let mut kept = sampled.clone();
    skin.fitting().apply(&mut kept);
    assert_eq!(kept, fitted);
    // The fitted tip turns about its new place.
    assert!(skin.joint_position(&fitted, "tip").unwrap().abs_diff_eq(
        Vec3::X * 0.125
            + Quat::from_rotation_z(std::f32::consts::FRAC_PI_2) * Vec3::new(0., 1.5, 0.),
        1e-5
    ));
    // Something mounted on a build lands on the moved joint and goes back with it.
    skin.attach("tip", &prop, Mat4::IDENTITY).unwrap();
    let later = skin.vertices.len() - 1;
    assert!(part(&skin.vertices[later], 0).abs_diff_eq(part(&skin.vertices[hung], 0), 1e-6));
    skin.reshape(&[]);
    assert_eq!(skin.bind_position("tip").unwrap(), rest.1);
    assert_eq!(skin.vertices[..rest.0.len()], rest.0);
    assert_eq!(skin.vertices[later], skin.vertices[hung]);
    assert_eq!(skin.fitting(), Fit::default());

    // A second part on the same skeleton may repeat an offset and may not change it.
    skin.append(&bytes, |_, c| c).unwrap();
    assert_eq!(skin.morphs[0].joints.len(), 1);
    let other = shaped_square(json!({"wide": {"tip": [0., 0.75, 0.]}}));
    assert!(
        skin.append(&other, |_, c| c)
            .unwrap_err()
            .contains("disagree")
    );
    // Offsets in the order of the keys and of the skin's joints read the same.
    let listed = shaped_square(json!([[[0., 0., 0.], [0., 0.5, 0.]], {"root": [0.25, 0., 0.]}]));
    let mut skin = Skin::default();
    skin.append(&listed, |_, c| c).unwrap();
    assert_eq!(skin.morphs[0].joints, [(1, [0., 0.5, 0.])]);
    assert_eq!(
        (skin.morphs[1].name.as_str(), &skin.morphs[1].joints[..]),
        ("tall", &[(0, [0.25, 0., 0.])][..])
    );
    for bad in [
        json!({"wide": {"elbow": [0., 1., 0.]}}),
        json!({"wide": {"tip": [0., 1.]}}),
        json!({"wide": [[0., 1., 0.]]}),
        json!(3),
    ] {
        assert!(
            Skin::default()
                .append(&shaped_square(bad), |_, c| c)
                .is_err()
        );
    }
}
#[test]
fn a_worn_part_hides_the_triangles_it_covers() {
    use serde_json::json;
    let body = square("body", json!({}));
    let helm = square("helm", json!({"hides": {"mesh": "body", "triangles": [1]}}));
    let mask = Hide {
        mesh: "body".into(),
        triangles: vec![1],
    };
    assert_eq!(hides(&helm).unwrap(), std::slice::from_ref(&mask));
    assert_eq!(hides(&body).unwrap(), []);

    // Bare, the body keeps both triangles. Under the helm it loses the second.
    let mut bare = Skin::default();
    bare.append(&body, |_, c| c).unwrap();
    assert_eq!(
        (bare.indices.clone(), bare.hidden()),
        (vec![0, 1, 2, 0, 2, 3], 0)
    );
    let mut worn = bare.clone();
    worn.append(&helm, |_, c| c).unwrap();
    assert_eq!(worn.indices, [0, 1, 2, 0, 0, 0, 4, 5, 6, 4, 6, 7]);
    assert_eq!(
        (worn.hidden(), worn.mesh("body"), worn.mesh("helm")),
        (1, Some(0..2), Some(2..4))
    );
    assert_eq!(worn.sections, [(0..12, None)]);
    // The other order gives the same figure.
    let mut early = Skin::default();
    early.append(&helm, |_, c| c).unwrap();
    assert_eq!(
        (early.indices.clone(), early.hidden()),
        (vec![0, 1, 2, 0, 2, 3], 0)
    );
    early.append(&body, |_, c| c).unwrap();
    assert_eq!(early.indices, [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 4, 4]);

    // By hand, for a part that is its own skin. Twice is once, and it comes back whole.
    bare.hide(&mask).unwrap();
    bare.hide(&mask).unwrap();
    assert_eq!(
        (bare.indices.clone(), bare.hidden()),
        (vec![0, 1, 2, 0, 0, 0], 1)
    );
    assert!(!bare.rounded());
    bare.show_all();
    assert_eq!(
        (bare.indices.clone(), bare.hidden()),
        (vec![0, 1, 2, 0, 2, 3], 0)
    );
    // A list of masks, a build under the helm, and what is refused.
    let both = square(
        "hood",
        json!({"hides": [{"mesh": "body", "triangles": [0]}, {"mesh": "body", "triangles": [1]}]}),
    );
    let mut hooded = bare.clone();
    hooded.reshape(&[1.]);
    hooded.append(&both, |_, c| c).unwrap();
    assert_eq!((hooded.hidden(), &hooded.indices[..6]), (2, &[0; 6][..]));
    assert_eq!(part(&hooded.vertices[1], 0), Vec3::new(2., 0., 0.));
    for bad in [
        json!({"mesh": "body", "triangles": [2]}),
        json!({"mesh": "body"}),
        json!({"triangles": [0]}),
        json!(7),
    ] {
        let mut skin = bare.clone();
        assert!(
            skin.append(&square("helm", json!({"hides": bad})), |_, c| c)
                .is_err()
        );
    }
    let unknown = Hide {
        mesh: "cloak".into(),
        triangles: vec![0],
    };
    assert!(
        bare.hide(&unknown)
            .unwrap_err()
            .contains("no mesh named cloak")
    );
    bare.append(&body, |_, c| c).unwrap();
    assert!(bare.hide(&mask).unwrap_err().contains("several"));
}
#[test]
fn vertex_colours_multiply_the_base_colour_without_a_second_uv_set() {
    let olive = [0.4, 0.5, 0.3, 1.];
    let mut corners = [[1.; 4]; 4];
    corners[2] = olive;
    let bytes = square_painted("body", serde_json::json!({}), Some(corners));
    let mut skin = Skin::default();
    skin.append(&bytes, |_, c| c).unwrap();
    let colour = |i: usize| skin.vertices[i][1];
    assert_eq!(
        colour(0),
        [0.5, 1., 1., 1.],
        "white corners keep the base colour"
    );
    assert_eq!(
        colour(2),
        [0.2, 0.5, 0.3, 1.],
        "a painted corner is its paint times the base"
    );
}
