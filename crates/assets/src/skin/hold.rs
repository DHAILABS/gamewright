//! One way of holding things, for everything that has a handle.
//!
//! The THING says how it is held, in its own model, with named empty nodes:
//!
//! * `grip_r`, `grip_l`, `grip` (either hand: as the right one has it, and the left one the same with its
//!   knuckles to the same side), with `.2` and so on behind the name for more of them.
//!   The node stands in the middle of the handle. Its y axis runs along the handle to the thumb, its
//!   z axis is the way the back of the hand looks, and its x axis is as long as the handle is thick to
//!   one side. The first one is the main hand's.
//! * `rest_r`: where it lies on the right shoulder of who carries it, a trunk.
//! * `edge`: where a tool strikes. Its x axis is the way it goes in.
//! * `line`, two of them: the ends of a line that gives, a bow's string. Its x axis is as long as the line
//!   is thick to one side. It is no part of the mesh: it goes from end to end, or through the fingers that
//!   pinch it and have drawn it back (`Hands::line`).
//!
//! A node's `extras` say the rest, all of it optional:
//!
//! | `take` | `fist` round a bar (as without it), `hook` under a handle, `flat` against something, `pinch` a line or a cup |
//! | `slide` | how far the hand may hold beside the node, metres along the handle: `[-0.1, 0.3]` |
//! | `turns` | how far the hand may turn round the handle to keep its wrist straight, degrees; any way without it |
//! | `leads` | the thing stands or rolls: it stays, and the hands go to it |
//! | `keeps` | `hangs`: it hangs plumb from the hand; `face`: it turns in its own plane, so that its top stays up; `level`: it lies level on both hands |
//! | `size` | it is this large when it is carried, of its model |
//! | `reaches` | how far the thing goes from this node to its butt and its tip, and half its head's width, metres |
//! | `ahead` | a longer shaft is held farther up in a fight, so that no more than this is before the hand |
//!
//! The HAND comes to it on the body that is drawn: `Palm` knows how this rig's hand lies round a bar of
//! this thickness, the arm bends to it, the wrist turns as far as a wrist turns, the forearm takes the
//! rest, and the fingers close until they touch. An arm is never stretched; `stoop` bends the back.
//! What is carried follows the main hand (`Hands::carried`, `Hands::between`), and the other hand goes to its own place
//! on it (`Hands::take`). All of it works on one palette, the one that is drawn.
use super::*;
use glam::{Affine3A, Mat3};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}
impl Side {
    pub const BOTH: [Side; 2] = [Side::Left, Side::Right];
    /// The end of the names of this side's bones.
    pub fn suffix(self) -> &'static str {
        match self {
            Side::Left => "l",
            Side::Right => "r",
        }
    }
    /// Which way out from the body: +X is the left.
    pub fn out(self) -> f32 {
        match self {
            Side::Left => 1.,
            Side::Right => -1.,
        }
    }
    pub fn other(self) -> Self {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Take {
    #[default]
    Fist,
    Hook,
    Flat,
    Pinch,
}
/// How a carried thing lies when the hand turns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Keeps {
    Hangs,
    Face,
    Level,
    /// In both hands, its top up, turned about the line between them: a crossbow.
    Upright,
}
#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct Extras {
    take: Take,
    slide: [f32; 2],
    turns: Option<f32>,
    leads: bool,
    keeps: Option<Keeps>,
    reaches: [f32; 3],
    ahead: Option<f32>,
    size: Option<f32>,
}
/// A place on a thing where a hand holds it.
#[derive(Clone, Debug)]
pub struct Anchor {
    /// None: either hand.
    pub side: Option<Side>,
    pub take: Take,
    /// Metres along the handle that the hand may hold beside it.
    pub slide: [f32; 2],
    /// Radians it may turn round the handle.
    pub turns: f32,
    /// Half the handle's thickness, metres.
    pub thick: f32,
    joint: Option<usize>,
    at: Vec3,
    along: Vec3,
    back: Vec3,
}
impl Anchor {
    /// Where it is on the thing under its own palette (none for a rigid one), as `side`'s hand has it:
    /// x to the knuckles, y along the handle to the thumb.
    fn frame(&self, side: Side, palette: &[Mat4]) -> Affine3A {
        let by = self.joint.and_then(|j| palette.get(j)).copied().unwrap_or(Mat4::IDENTITY);
        let along = by.transform_vector3(self.along).normalize_or(Vec3::Y);
        let back = by.transform_vector3(self.back).normalize_or(Vec3::Z);
        let back = if self.side.is_none() && side == Side::Left { -back } else { back };
        Affine3A::from_mat3_translation(basis(side, along, back), by.transform_point3(self.at))
    }
    /// A place on a rigid thing: the middle of the handle, the way to the thumb, that of the back of the
    /// hand, and half the handle's thickness.
    pub fn new(side: Option<Side>, take: Take, at: Vec3, along: Vec3, back: Vec3, thick: f32) -> Self {
        Self { side, take, slide: [0.; 2], turns: std::f32::consts::PI, thick, joint: None, at, along, back }
    }
    /// Its place on a rigid thing.
    pub fn at(&self) -> Vec3 {
        self.at
    }
}
/// The frame of a hand whose thumb and back look these ways: x to the knuckles, y to the thumb.
pub fn basis(side: Side, along: Vec3, back: Vec3) -> Mat3 {
    let y = along.normalize_or(Vec3::Y);
    let x = match side {
        Side::Right => y.cross(back),
        Side::Left => back.cross(y),
    };
    let x = x.try_normalize().unwrap_or_else(|| y.any_orthonormal_vector());
    Mat3::from_cols(x, y, x.cross(y))
}
/// Everything a thing says about how it is held.
#[derive(Clone, Debug, Default)]
pub struct Handles {
    pub anchors: Vec<Anchor>,
    pub leads: bool,
    pub keeps: Option<Keeps>,
    pub reaches: [f32; 3],
    pub ahead: Option<f32>,
    pub size: Option<f32>,
    /// Where it lies on a shoulder.
    pub rest: Option<Vec3>,
    /// Where it strikes and the way it goes in.
    pub edge: Option<[Vec3; 2]>,
    /// The ends of its line, and half the line's thickness.
    pub line: Vec<(Vec3, f32)>,
}
impl Handles {
    /// Read them out of a model. `rig` is the model's own skeleton, for one that moves by itself.
    pub fn read(bytes: &[u8], rig: Option<&Skin>) -> Result<Self, String> {
        fn walk(node: Node<'_>, parent: (Option<usize>, Mat4), rig: Option<&Skin>, joints: &HashMap<usize, usize>, out: &mut Handles) {
            let (joint, world) = match (joints.get(&node.index()), rig) {
                (Some(&j), Some(rig)) => (Some(j), rig.joints[j].bind),
                _ => (parent.0, parent.1 * Mat4::from_cols_array_2d(&node.transform().matrix())),
            };
            let kind = node.name().map(|n| n.split('.').next().unwrap_or(n)).unwrap_or_default();
            let side = match kind {
                "grip_l" => Some(Some(Side::Left)),
                "grip_r" => Some(Some(Side::Right)),
                "grip" => Some(None),
                _ => None,
            };
            let axis = |v: glam::Vec4| v.truncate();
            if let Some(side) = side.filter(|_| node.mesh().is_none()) {
                let extras: Extras = node.extras().as_ref().and_then(|raw| serde_json::from_str(raw.get()).ok()).unwrap_or_default();
                if out.anchors.is_empty() {
                    (out.leads, out.keeps, out.reaches, out.ahead, out.size) = (extras.leads, extras.keeps, extras.reaches, extras.ahead, extras.size);
                }
                out.anchors.push(Anchor {
                    side, take: extras.take, slide: extras.slide, turns: extras.turns.map_or(std::f32::consts::PI, f32::to_radians), joint,
                    thick: axis(world.x_axis).length(), at: axis(world.w_axis), along: axis(world.y_axis).normalize_or(Vec3::Y), back: axis(world.z_axis).normalize_or(Vec3::Z),
                });
            } else if kind == "rest_r" && node.mesh().is_none() {
                out.rest = Some(axis(world.w_axis));
            } else if kind == "edge" && node.mesh().is_none() {
                out.edge = Some([axis(world.w_axis), axis(world.x_axis).normalize_or(Vec3::X)]);
            } else if kind == "line" && node.mesh().is_none() {
                out.line.push((axis(world.w_axis), axis(world.x_axis).length()));
            }
            for child in node.children() {
                walk(child, (joint, world), rig, joints, out);
            }
        }
        let doc = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
        let mut joints = HashMap::new();
        if let (Some(rig), Some(skin)) = (rig, doc.skins().next()) {
            for node in skin.joints() {
                joints.insert(node.index(), rig.unique(node.name().unwrap_or(""))?);
            }
        }
        let mut out = Self::default();
        for root in doc.default_scene().or_else(|| doc.scenes().next()).ok_or("missing scene")?.nodes() {
            walk(root, (None, Mat4::IDENTITY), rig, &joints, &mut out);
        }
        Ok(out)
    }
    /// A plain bar up the y axis, for either hand.
    pub fn bar(thick: f32) -> Self {
        Self { anchors: vec![Anchor::new(None, Take::Fist, Vec3::ZERO, Vec3::Y, Vec3::Z, thick)], ..Default::default() }
    }
    /// The place this hand holds, if it holds the thing at all.
    pub fn of(&self, side: Side) -> Option<&Anchor> {
        self.anchors.iter().find(|a| a.side == Some(side)).or_else(|| self.anchors.iter().find(|a| a.side.is_none()))
    }
    /// Where it is when a hand has it in this frame (x to the knuckles, y to the thumb), as large as `size`
    /// and held `up` metres farther up its handle.
    pub fn lies(&self, side: Side, held: &Affine3A, size: Vec3, up: f32) -> Option<Affine3A> {
        let anchor = self.of(side)?;
        let own = Affine3A::from_mat3(Mat3::from(anchor.frame(side, &[]).matrix3).transpose());
        Some(*held * own * Affine3A::from_scale(size) * Affine3A::from_translation(-(anchor.at + anchor.along * up)))
    }
    /// The hand that carries it. What either hand can hold is in the right one.
    pub fn main(&self) -> Option<Side> {
        self.anchors.first().map(|a| a.side.unwrap_or(Side::Right))
    }
    /// The other hand has hold of the thing itself, and not of a line of it, which gives and comes to it.
    pub fn firm(&self) -> bool {
        let main = self.main();
        self.anchors.iter().any(|a| a.side.is_some() && a.side != main && a.take != Take::Pinch)
    }
    /// The other hand holds it too: how far along the main hand's handle.
    pub fn span(&self) -> Option<f32> {
        let main = self.anchors.first()?;
        let other = self.anchors.iter().find(|a| a.side.is_some() && a.side == main.side.map(Side::other))?;
        Some((other.at - main.at).dot(main.along))
    }
}

/// How a hand of one rig lies round something, all of it on the rig at rest.
pub struct Palm {
    side: Side,
    chain: [String; 3],
    wrist: usize,
    /// The wrist's place, and the way from it to the middle finger.
    hand: Vec3,
    ahead: Vec3,
    long: [f32; 2],
    /// The middle of what is held, x to the knuckles, y to the thumb.
    lies: Affine3A,
    fingers: Vec<(usize, Mat4)>,
}
const DIGITS: [&str; 5] = ["thumb", "index", "middle", "ring", "pinky"];
/// How thick a hand is round its bones, metres on its own rig.
#[derive(Clone, Copy, Debug)]
pub struct Flesh {
    /// From each bone's line to the skin that touches what is held, the thumb first.
    pub fingers: [[f32; 3]; 5],
    /// From the line through the knuckles' joints to the skin of the palm.
    pub palm: f32,
    /// A handle lies this far behind that line.
    pub behind: f32,
    /// How far farther back in the hand, and nearer its back, those joints are than on the old body.
    pub root: [f32; 2],
}
impl Flesh {
    /// The old body's hand, which a child still has, this large against a man's.
    pub fn old(size: f32) -> Self {
        const FINGERS: [[f32; 3]; 5] =
            [[0.026, 0.021, 0.031], [0.011, 0.019, 0.020], [0.010, 0.016, 0.022], [0.0145, 0.016, 0.023], [0.004, 0.010, 0.024]];
        Self { fingers: FINGERS, palm: 0.004, behind: 0.025, root: [0.; 2] }.scaled(size)
    }
    pub fn scaled(self, by: f32) -> Self {
        Self { fingers: self.fingers.map(|f| f.map(|x| x * by)), palm: self.palm * by, behind: self.behind * by, root: self.root.map(|x| x * by) }
    }
}
/// What a bar is like along the hand that holds it, in the frame of what the hand holds (x to the
/// knuckles, y to the thumb): how far along it is, how thick to one side, and where its middle lies.
#[derive(Clone, Copy, Debug, Default)]
pub struct Slice {
    pub along: f32,
    pub thick: f32,
    pub middle: Vec3,
}
/// Thickness and middle at this place along the bar; past its ends as at them.
fn under(bar: &[Slice], thick: f32, along: f32) -> (f32, Vec3) {
    let (Some(first), Some(last)) = (bar.first(), bar.last()) else { return (thick, Vec3::ZERO) };
    let at = |s: &Slice| (s.thick.max(THINNEST), s.middle);
    if along <= first.along { return at(first) }
    let Some(k) = bar.iter().position(|s| s.along >= along) else { return at(last) };
    let (a, b) = (at(&bar[k - 1]), at(&bar[k]));
    let t = (along - bar[k - 1].along) / (bar[k].along - bar[k - 1].along).max(1e-5);
    (a.0 + (b.0 - a.0) * t, a.1.lerp(b.1, t))
}
/// How far each of a finger's joints bends to the palm and back, radians.
const BENDS: [[f32; 2]; 3] = [[-0.25, 1.62], [-0.05, 1.95], [-0.05, 1.45]];
/// Nothing is held thinner than this, or the fingers go into the palm.
const THINNEST: f32 = 0.010;
/// A wrist bends no farther, radians.
const BEND: f32 = 1.12;
/// A forearm turns no farther, radians.
const TWIST: f32 = 1.75;
/// An arm is never quite straight.
const FULL: f32 = 0.995;

impl Palm {
    /// `size` is that of the hand against a man's. `bar` says more of what is held than how thick it is
    /// in the middle: each finger closes on what it finds under itself.
    pub fn of(rig: &Skin, side: Side, take: Take, radius: f32, size: f32, flesh: &Flesh, bar: &[Slice]) -> Option<Self> {
        let end = side.suffix();
        let name = |bone: &str| format!("{bone}_{end}");
        let at = |bone: &str| rig.bind_position(&name(bone)).ok();
        let joint = |bone: &str| rig.unique(&name(bone)).ok();
        let (index, pinky, hand) = (at("index_01")?, at("pinky_01")?, at("hand")?);
        let axis = (index - pinky).try_normalize()?;
        let ahead = at("middle_01")? - hand;
        let edge = (ahead - axis * ahead.dot(axis)).try_normalize()?;
        let palm = rig.palm_facing(end).ok()?;
        let radius = radius.max(THINNEST);
        let knuckles = (index + pinky) * 0.5;
        // Where the middle of the bar is: across the palm behind the knuckles, on the fingers' own first
        // bones, or between thumb and forefinger.
        let fist = knuckles - edge * flesh.behind + palm * (radius + flesh.palm);
        let root = edge * flesh.root[0] + palm * flesh.root[1];
        let middle = match take {
            Take::Fist => fist,
            Take::Hook => knuckles + root + edge * 0.022 * size + palm * (radius + 0.010 * size),
            Take::Flat => knuckles + root + palm * 0.014 * size,
            Take::Pinch => index + root + edge * 0.030 * size + palm * (radius + 0.018 * size),
        };
        let held = Mat3::from_cols(edge, axis, edge.cross(axis));
        let way = axis.cross(edge).dot(palm).signum();
        // The thumb goes round between the first two fingers.
        let over = (index + at("middle_01")?) * 0.5 - knuckles;
        let mut fingers = Vec::with_capacity(15);
        // Where the first two fingers are round the bar, for the thumb that lies on them.
        let mut under_thumb: Vec<Vec3> = vec![];
        // The thumb last.
        for digit in [1, 2, 3, 4, 0] {
            let name = DIGITS[digit];
            let [a, b, c] = [1, 2, 3].map(|k| at(&format!("{name}_0{k}")));
            let (a, b, c) = (a?, b?, c?);
            let bones = [a, b, c, c + (c - b) * 0.72];
            // The fingers that have no part in it: closed in a pinch.
            let (centre, radius, idle) = match take {
                Take::Fist => (fist, radius, false),
                Take::Hook => (middle, radius, digit == 0),
                Take::Flat => (middle, radius, true),
                Take::Pinch if digit > 2 => (fist, 0.012, false),
                Take::Pinch => (middle, radius, false),
            };
            let go = if digit == 0 { -way } else { way };
            let mut chain = Mat4::IDENTITY;
            for k in 0..3 {
                if !idle {
                    let base = chain.transform_point3(bones[k]);
                    let mut bone = chain.transform_vector3(bones[k + 1] - bones[k]);
                    let mut turn = Quat::IDENTITY;
                    if digit == 0 {
                        // First into the plane it runs round in.
                        let over = if take == Take::Pinch { 0. } else { over.dot(axis) };
                        let most = if k == 0 { 0.4 } else { 0.8 };
                        let x = ((centre + axis * over - base).dot(axis) / bone.length()).clamp(-most, most);
                        let flat = (bone - axis * bone.dot(axis)).try_normalize()?;
                        turn = Quat::from_rotation_arc(bone.try_normalize()?, axis * x + flat * (1. - x * x).sqrt());
                        bone = turn * bone;
                    }
                    // The angle at which this bone touches what is under it, with so much more between.
                    let bend = |more: f32| -> Option<f32> {
                        let along = (base + bone * 0.5 - centre).dot(axis);
                        let (thick, off) = if take == Take::Fist { under(bar, radius, along) } else { (radius, Vec3::ZERO) };
                        let to = centre + held * off.with_y(0.) - base;
                        let to = to - axis * to.dot(axis);
                        let flat = bone - axis * bone.dot(axis);
                        let (r, long, clear) = (to.length(), flat.length(), thick + flesh.fingers[digit][k] + more);
                        let off = if (r * r - clear * clear).max(0.).sqrt() < long {
                            (clear / r).min(1.).asin()
                        } else {
                            ((r * r + long * long - clear * clear) / (2. * r * long)).clamp(-1., 1.).acos()
                        };
                        let want = Quat::from_axis_angle(axis, -off * go) * to.try_normalize()?;
                        let flat = flat.try_normalize()?;
                        Some(flat.cross(want).dot(axis).atan2(flat.dot(want)))
                    };
                    let mut angle = bend(0.)?;
                    let lies = flesh.fingers[1][1];
                    if digit == 0 && k > 0 && take == Take::Fist {
                        // Where it comes to the first fingers it lies on them.
                        let tip = base + Quat::from_axis_angle(axis, angle) * bone;
                        if under_thumb.iter().any(|p| { let d = *p - tip; (d - axis * d.dot(axis)).length() < 2.1 * lies }) {
                            angle = bend(2. * lies)?;
                        }
                    }
                    let angle = if digit == 0 { angle.clamp(-1.4, 1.4) } else { go * (go * angle).clamp(BENDS[k][0], BENDS[k][1]) };
                    let turn = Quat::from_axis_angle(axis, angle) * turn;
                    chain = Mat4::from_translation(base) * Mat4::from_quat(turn) * Mat4::from_translation(-base) * chain;
                    if (digit == 1 || digit == 2) && k > 0 {
                        under_thumb.extend((0..4).map(|n| chain.transform_point3(bones[k].lerp(bones[k + 1], n as f32 / 3.))));
                    }
                } else if take == Take::Flat {
                    // Under a flat hand's thing no finger curls up into it.
                    let base = chain.transform_point3(bones[k]);
                    let bone = chain.transform_vector3(bones[k + 1] - bones[k]).try_normalize()?;
                    let turn = Quat::from_rotation_arc(bone, (bone - palm * bone.dot(palm).max(0.)).try_normalize()?);
                    chain = Mat4::from_translation(base) * Mat4::from_quat(turn) * Mat4::from_translation(-base) * chain;
                }
                fingers.push((joint(&format!("{name}_0{}", k + 1))?, chain));
            }
        }
        let (upper, lower) = (at("upperarm")?, at("lowerarm")?);
        Some(Self {
            side,
            chain: ["upperarm", "lowerarm", "hand"].map(name),
            wrist: joint("hand")?,
            hand,
            ahead: ahead.try_normalize()?,
            long: [upper.distance(lower), lower.distance(hand)],
            lies: Affine3A::from_mat3_translation(held, middle),
            fingers,
        })
    }
    pub fn side(&self) -> Side {
        self.side
    }
    /// How long the arm is on this rig.
    pub fn arm(&self) -> f32 {
        self.long[0] + self.long[1]
    }
    /// The middle of what the hand holds under this palette, x to the knuckles and y to the thumb.
    pub fn holds(&self, pose: &[Mat4]) -> Affine3A {
        let (_, turn, _) = pose[self.wrist].to_scale_rotation_translation();
        let at = pose[self.wrist].transform_point3(self.lies.translation.into());
        Affine3A::from_mat3_translation(Mat3::from_quat(turn.normalize()) * Mat3::from(self.lies.matrix3), at)
    }
    /// The frame of what is held when the hand is turned like this.
    pub fn turned(&self, turn: Quat) -> Mat3 {
        Mat3::from_quat(turn) * Mat3::from(self.lies.matrix3)
    }
    /// How the hand is turned and where its wrist is when it holds this.
    pub fn wrist(&self, held: &Affine3A) -> (Quat, Vec3) {
        let turn = Quat::from_mat3(&(Mat3::from(held.matrix3) * Mat3::from(self.lies.matrix3).transpose())).normalize();
        (turn, Vec3::from(held.translation) - turn * (Vec3::from(self.lies.translation) - self.hand))
    }
    fn elbow(&self, shoulder: Vec3, wrist: Vec3, pole: Vec3) -> Vec3 {
        let [upper, lower] = self.long;
        let way = wrist - shoulder;
        let away = way.length().clamp((upper - lower).abs() + 1e-3, upper + lower);
        let axis = way.normalize_or(Vec3::Z);
        let along = (upper * upper - lower * lower + away * away) / (2. * away);
        let pole = pole - shoulder;
        let out = (pole - axis * axis.dot(pole)).normalize_or(Vec3::NEG_Y);
        shoulder + axis * along + out * (upper * upper - along * along).max(0.).sqrt()
    }
    /// The hold nearest to `held` that this arm can have: the hand turns up to `turns` round the handle
    /// so that the wrist stays straight, and gives way where the wrist would bend too far. One that may
    /// not turn stays as it is.
    pub fn settled(&self, held: &Affine3A, turns: f32, shoulder: Vec3, pole: Vec3) -> (Quat, Vec3) {
        if turns <= 0. {
            return self.wrist(held);
        }
        let (x0, y) = (Vec3::from(held.matrix3.x_axis), Vec3::from(held.matrix3.y_axis));
        let at = Vec3::from(held.translation);
        let mut found = self.wrist(held);
        for _ in 0..8 {
            let fore = (found.1 - self.elbow(shoulder, found.1, pole)).normalize_or(x0);
            let want = fore - y * fore.dot(y);
            let mut x = x0;
            if want.length() > 0.08 {
                let want = want.normalize();
                let angle = x0.cross(want).dot(y).atan2(x0.dot(want));
                x = Quat::from_axis_angle(y, angle.clamp(-turns, turns)) * x0;
            }
            found = self.wrist(&Affine3A::from_mat3_translation(Mat3::from_cols(x, y, x.cross(y)), at));
            let ahead = found.0 * self.ahead;
            let bent = ahead.angle_between(fore);
            if bent > BEND && let Some(about) = ahead.cross(fore).try_normalize() {
                let turn = (Quat::from_axis_angle(about, bent - BEND) * found.0).normalize();
                found = (turn, at - turn * (Vec3::from(self.lies.translation) - self.hand));
            }
        }
        found
    }
    /// How far the wrist is out of this arm's reach then.
    pub fn short(&self, wrist: Vec3, shoulder: Vec3) -> f32 {
        (wrist.distance(shoulder) - FULL * self.arm()).max(0.)
    }
    pub fn shoulder(&self, rig: &Skin, pose: &[Mat4]) -> Result<Vec3, String> {
        rig.joint_position(pose, &self.chain[0])
    }
    /// Where the elbow is, and a little down and out, so that a straight arm bends that way.
    pub fn bends(&self, rig: &Skin, pose: &[Mat4]) -> Result<Vec3, String> {
        let elbow = rig.joint_position(pose, &self.chain[1])?;
        Ok(elbow + Vec3::new(self.side.out() * 0.12, -0.20, -0.12) * self.arm())
    }
    /// Bring the arm and the hand there, as far as `by`. The forearm takes the turn of the hand, so that
    /// none of it is left to the wrist, and the arm is no longer than it is.
    pub fn bring(&self, rig: &Skin, pose: &mut [Mat4], (turn, wrist): (Quat, Vec3), pole: Vec3, by: f32) -> Result<(), String> {
        let chain = [self.chain[0].as_str(), self.chain[1].as_str(), self.chain[2].as_str()];
        let shoulder = self.shoulder(rig, pose)?;
        let wrist = shoulder + (wrist - shoulder).clamp_length_max(FULL * self.arm());
        rig.reach(pose, chain, wrist, pole, by)?;
        self.turn_forearm(rig, pose, turn, by)?;
        rig.orient(pose, chain[2], turn, by)
    }
    fn turn_forearm(&self, rig: &Skin, pose: &mut [Mat4], turn: Quat, by: f32) -> Result<(), String> {
        let lower = rig.unique(&self.chain[1])?;
        let now = pose[lower].to_scale_rotation_translation().1.normalize();
        let arm = (rig.joint_position(pose, &self.chain[2])? - rig.joint_position(pose, &self.chain[1])?).normalize_or(Vec3::Z);
        let least = Quat::from_rotation_arc((now * self.ahead).normalize_or(arm), (turn * self.ahead).normalize_or(arm));
        let mut left = turn * (least * now).inverse();
        if left.w < 0. {
            left = -left;
        }
        let angle = (2. * left.xyz().dot(arm).atan2(left.w)).clamp(-TWIST, TWIST);
        rig.orient(pose, &self.chain[1], (Quat::from_axis_angle(arm, angle * by) * now).normalize(), 1.)
    }
    /// Close the fingers round it, as far as `by`, in place of the way they were bent.
    pub fn close(&self, pose: &mut [Mat4], by: f32) {
        let hand = pose[self.wrist];
        for &(i, local) in &self.fingers {
            pose[i] = pose[i] * (1. - by) + hand * local * by;
        }
    }
    /// The hand goes on from its forearm without a bend.
    pub fn straighten(&self, rig: &Skin, pose: &mut [Mat4], by: f32) -> Result<(), String> {
        let turn = pose[self.wrist].to_scale_rotation_translation().1.normalize();
        let arm = rig.joint_position(pose, &self.chain[2])? - rig.joint_position(pose, &self.chain[1])?;
        let least = Quat::from_rotation_arc((turn * self.ahead).normalize(), arm.normalize_or(turn * self.ahead));
        rig.orient(pose, &self.chain[2], (least * turn).normalize(), by)
    }
}

/// The two hands of one rig. It keeps how they lie round each thickness they have held.
pub struct Hands {
    size: f32,
    flesh: Flesh,
    made: Mutex<Vec<(Side, Take, i32, Arc<Palm>)>>,
}
impl Hands {
    /// `size` is that of the hands against a man's.
    pub fn new(size: f32) -> Self {
        Self { size, flesh: Flesh::old(size), made: Default::default() }
    }
    /// The same for hands of which it is known how thick they are.
    pub fn with(self, flesh: Flesh) -> Self {
        Self { flesh, ..self }
    }
    /// The hand round a bar that is not the same all along.
    pub fn round(&self, rig: &Skin, side: Side, radius: f32, bar: &[Slice]) -> Option<Palm> {
        Palm::of(rig, side, Take::Fist, radius, self.size, &self.flesh, bar)
    }
    pub fn palm(&self, rig: &Skin, side: Side, take: Take, radius: f32) -> Option<Arc<Palm>> {
        let key = (radius * 2000.).round() as i32;
        let mut made = self.made.lock().unwrap();
        if let Some(m) = made.iter().find(|m| (m.0, m.1, m.2) == (side, take, key)) {
            return Some(m.3.clone());
        }
        let palm = Arc::new(Palm::of(rig, side, take, key as f32 / 2000., self.size, &self.flesh, &[])?);
        // Few thicknesses are ever in a hand; what breathes in size starts anew.
        if made.len() > 24 {
            made.clear();
        }
        made.push((side, take, key, palm.clone()));
        Some(palm)
    }
    /// The hand as it lies at this place of the thing. `size` is how large the thing is drawn on the rig.
    pub fn at(&self, rig: &Skin, side: Side, anchor: &Anchor, size: Vec3) -> Option<Arc<Palm>> {
        self.palm(rig, side, anchor.take, anchor.thick * size.x)
    }
    /// Where a thing is that one hand carries: its place lies in the hand. The thing is drawn as large
    /// as `size` says, and held `up` metres farther up its handle.
    pub fn carried(&self, rig: &Skin, pose: &[Mat4], thing: &Handles, side: Side, size: Vec3, up: f32) -> Option<Affine3A> {
        let anchor = thing.of(side)?;
        let held = self.at(rig, side, anchor, size)?.holds(pose);
        let mut at = thing.lies(side, &held, size, up)?;
        if let Some(keeps) = thing.keeps {
            let (y, z) = (Vec3::from(at.matrix3.y_axis).normalize_or(Vec3::Y), Vec3::from(at.matrix3.z_axis).normalize_or(Vec3::Z));
            let turn = match keeps {
                Keeps::Hangs => Quat::from_rotation_arc(y, Vec3::Y),
                Keeps::Level | Keeps::Upright => Quat::IDENTITY,
                Keeps::Face => {
                    let want = (Vec3::Y - z * z.y).try_normalize().unwrap_or(y);
                    Quat::from_axis_angle(z, y.cross(want).dot(z).atan2(y.dot(want)))
                }
            };
            at = about(held.translation.into(), turn) * at;
        }
        Some(at)
    }
    /// Where a thing is that both hands have as the pose is now: the main hand carries it, held as far up
    /// as the other hand's distance asks, and its handle runs to the other hand.
    pub fn between(&self, rig: &Skin, pose: &[Mat4], thing: &Handles, size: Vec3) -> Option<Affine3A> {
        let side = thing.main()?;
        let main = thing.of(side)?;
        let Some(other) = thing.anchors.iter().find(|a| a.side == Some(side.other())).filter(|_| thing.firm()) else {
            return self.carried(rig, pose, thing, side, size, 0.);
        };
        if thing.keeps == Some(Keeps::Level) {
            return self.level(rig, pose, thing, size);
        }
        let from = Vec3::from(self.at(rig, side, main, size)?.holds(pose).translation);
        let way = Vec3::from(self.at(rig, side.other(), other, size)?.holds(pose).translation) - from;
        let apart = (other.at - main.at).dot(main.along);
        let long = (size * main.along).length().max(1e-3);
        let up = (apart - way.length().copysign(apart) / long).clamp(main.slide[0].min(main.slide[1]), main.slide[1].max(main.slide[0]));
        let at = self.carried(rig, pose, thing, side, size, up)?;
        let is = at.transform_vector3(other.at - main.at - main.along * up);
        let (Some(is), Some(way)) = (is.try_normalize(), way.try_normalize()) else { return Some(at) };
        let at = about(from, Quat::from_rotation_arc(is, way)) * at;
        if thing.keeps != Some(Keeps::Upright) {
            return Some(at);
        }
        let flat = |v: Vec3| (v - way * v.dot(way)).try_normalize();
        let (Some(top), Some(up)) = (flat(at.matrix3.y_axis.into()), flat(Vec3::Y)) else { return Some(at) };
        Some(about(from, Quat::from_axis_angle(way, top.cross(up).dot(way).atan2(top.dot(up)))) * at)
    }
    /// The pieces of the line of a thing at `at`, each with half its thickness: from end to end, or through
    /// the fingers that pinch it once they have it farther from the main hand than it is at rest.
    pub fn line(&self, rig: &Skin, pose: &[Mat4], thing: &Handles, at: &Affine3A, pinched: bool) -> Vec<(Vec3, Vec3, f32)> {
        /// Fingers farther than this from its place along the line, or beside it, have not got it, metres on the thing.
        const BESIDE: f32 = 0.5;
        let [(a, thick), (b, _)] = thing.line[..] else { return vec![] };
        let main = thing.main();
        let through = thing.anchors.iter().filter(|_| pinched).find(|o| o.take == Take::Pinch && o.side.is_some() && o.side != main).and_then(|o| {
            let fingers = at.inverse().transform_point3(self.palm(rig, o.side?, o.take, o.thick)?.holds(pose).translation.into());
            let away = o.at - thing.of(main?)?.at;
            let away = (away - o.along * away.dot(o.along)).try_normalize()?;
            let off = fingers - o.at;
            let drawn = off.dot(away);
            (drawn > 0. && (off - away * drawn).length() < BESIDE).then_some(fingers)
        });
        let r = thick * at.matrix3.x_axis.length();
        let to = |p| at.transform_point3(p);
        match through {
            Some(f) => vec![(to(a), to(f), r), (to(f), to(b), r)],
            None => vec![(to(a), to(b), r)],
        }
    }
    /// Where a thing is that lies level on both hands: its places' middle at the middle of the hands.
    fn level(&self, rig: &Skin, pose: &[Mat4], thing: &Handles, size: Vec3) -> Option<Affine3A> {
        let size = size * thing.size.unwrap_or(1.);
        let (mut hands, mut own) = (Vec3::ZERO, Vec3::ZERO);
        for side in Side::BOTH {
            let anchor = thing.of(side)?;
            hands += Vec3::from(self.at(rig, side, anchor, size)?.holds(pose).translation) * 0.5;
            own += anchor.at * 0.5;
        }
        Some(Affine3A::from_translation(hands) * Affine3A::from_scale(size) * Affine3A::from_translation(-own))
    }
    /// Where on a thing at `at` this hand holds, `palette` being the thing's own when it moves by itself.
    /// It holds `up` metres beside the place, or without that where it may slide to and is nearest.
    pub fn place(&self, rig: &Skin, pose: &[Mat4], thing: &Handles, at: &Affine3A, side: Side, up: Option<f32>, palette: &[Mat4]) -> Option<(Arc<Palm>, Affine3A)> {
        let anchor = thing.of(side)?;
        let size = Vec3::new(at.matrix3.x_axis.length(), at.matrix3.y_axis.length(), at.matrix3.z_axis.length());
        let palm = self.at(rig, side, anchor, size)?;
        let own = anchor.frame(side, palette);
        let way = at.transform_vector3(own.matrix3.y_axis.into());
        let (long, along) = (way.length().max(1e-4), way.normalize_or(Vec3::Y));
        let knuckles = at.transform_vector3(own.matrix3.x_axis.into());
        let x = (knuckles - along * knuckles.dot(along)).normalize_or(along.any_orthonormal_vector());
        let middle = at.transform_point3(own.translation.into());
        let slid = up.map(|up| up * long).unwrap_or_else(|| {
            let now = Vec3::from(palm.holds(pose).translation);
            (now - middle).dot(along).clamp(anchor.slide[0].min(anchor.slide[1]) * long, anchor.slide[1].max(anchor.slide[0]) * long)
        });
        Some((palm, Affine3A::from_mat3_translation(Mat3::from_cols(x, along, x.cross(along)), middle + along * slid)))
    }
    /// Every hand that has a place on the thing goes there, as far as `by`, and closes on it. A thing that
    /// is carried comes nearer until the arms reach it, and the main hand says how it lies. One that leads
    /// stays, and the back bends to it. Gives where the thing is.
    pub fn take(&self, rig: &Skin, pose: &mut [Mat4], thing: &Handles, at: &Affine3A, how: &How) -> Option<Affine3A> {
        let mut at = *at;
        let main = thing.main()?;
        let mut arms = Vec::with_capacity(2);
        for (side, pole) in Side::BOTH.into_iter().zip(how.poles) {
            let Some(anchor) = thing.of(side).filter(|_| how.only.is_none_or(|only| only == side)) else { continue };
            // What either hand can hold is in the main one.
            if anchor.side.is_none() && side != main && how.only.is_none() { continue }
            let (palm, held) = self.place(rig, pose, thing, &at, side, how.up, how.palette)?;
            let shoulder = palm.shoulder(rig, pose).ok()?;
            let pole = match pole {
                Some(pole) => pole,
                None => palm.bends(rig, pose).ok()?,
            };
            let turns = if side == main && !thing.leads { 0. } else { anchor.turns };
            let wrist = palm.settled(&held, turns, shoulder, pole).1;
            arms.push((palm, held, turns, pole, wrist, shoulder));
        }
        let mut shift = Vec3::ZERO;
        if thing.leads {
            let ends: Vec<_> = arms.iter().map(|a| (a.4, a.5, FULL * a.0.arm())).collect();
            stoop(rig, pose, how.back, &ends, how.by).ok()?;
        } else {
            // How low its lower end is.
            let low = |at: &Affine3A| {
                let a = &thing.anchors[0];
                let end = |far: f32, wide: f32| at.transform_point3(a.at + a.along * far).y - wide * at.matrix3.x_axis.length();
                end(-thing.reaches[0], 0.).min(end(thing.reaches[1], thing.reaches[2]))
            };
            let lift = how.clear.map(|clear| clear - low(&at));
            for _ in 0..16 {
                let before = shift;
                if let Some(lift) = lift {
                    shift.y = shift.y.max(lift);
                }
                for (palm, _, _, _, wrist, shoulder) in &arms {
                    let way = *wrist + shift - *shoulder;
                    shift += way.clamp_length_max(FULL * palm.arm()) - way;
                }
                if before.distance_squared(shift) < 1e-10 {
                    break;
                }
            }
            at.translation += glam::Vec3A::from(shift);
        }
        for (palm, mut held, turns, pole, ..) in arms {
            held.translation += glam::Vec3A::from(shift);
            // The shoulders may have come down with the back.
            let shoulder = palm.shoulder(rig, pose).ok()?;
            let to = palm.settled(&held, turns, shoulder, pole);
            palm.bring(rig, pose, to, pole, how.by).ok()?;
            palm.close(pose, how.by);
        }
        Some(at)
    }
}
/// How the hands go to a thing (`Hands::take`).
pub struct How<'a> {
    /// Where the elbows go, left and right, or where they are.
    pub poles: [Option<Vec3>; 2],
    /// Only this hand.
    pub only: Option<Side>,
    /// The bones of the back that bend to a thing that leads, from below.
    pub back: &'a [&'a str],
    /// How far beside its places it is held, or where the hands are nearest.
    pub up: Option<f32>,
    /// It stays this high above the ground.
    pub clear: Option<f32>,
    /// The thing's own palette, when it moves by itself.
    pub palette: &'a [Mat4],
    /// How much of it all.
    pub by: f32,
}
impl Default for How<'_> {
    fn default() -> Self {
        Self { poles: [None; 2], only: None, back: &[], up: None, clear: None, palette: &[], by: 1. }
    }
}
fn about(at: Vec3, turn: Quat) -> Affine3A {
    Affine3A::from_translation(at) * Affine3A::from_quat(turn) * Affine3A::from_translation(-at)
}
/// Bend the back, all of `back` a little, until the shoulders have the arms' ends within reach: each arm
/// says where its wrist is wanted, where its shoulder is and how far it reaches.
pub fn stoop(rig: &Skin, pose: &mut [Mat4], back: &[&str], arms: &[(Vec3, Vec3, f32)], by: f32) -> Result<(), String> {
    /// Nobody bends farther than this for it, radians.
    const MOST: f32 = 0.9;
    let Some(&first) = back.first() else { return Ok(()) };
    let foot = rig.joint_position(pose, first)?;
    let (mut turn, mut left) = (Quat::IDENTITY, MOST);
    for _ in 0..12 {
        let (mut miss, mut from, mut n) = (Vec3::ZERO, Vec3::ZERO, 0.);
        for &(wrist, shoulder, reach) in arms {
            let now = foot + turn * (shoulder - foot);
            let way = wrist - now;
            miss += way - way.clamp_length_max(reach);
            from += now - foot;
            n += 1.;
        }
        if n == 0. || miss.length() / n < 0.002 {
            break;
        }
        let (miss, from) = (miss / n, from / n);
        let Some(about) = from.cross(miss).try_normalize() else { break };
        let angle = (miss.length() / from.length().max(0.05)).min(left).min(0.35);
        left -= angle;
        turn = (Quat::from_axis_angle(about, angle) * turn).normalize();
    }
    let step = Quat::IDENTITY.slerp(turn, by / back.len() as f32).normalize();
    for bone in back {
        let i = rig.unique(bone)?;
        let now = pose[i].to_scale_rotation_translation().1.normalize();
        rig.orient(pose, bone, (step * now).normalize(), 1.)?;
    }
    Ok(())
}
impl Skin {
    /// The way one hand's palm faces at rest: the side its fingers already bend toward.
    pub fn palm_facing(&self, side: &str) -> Result<Vec3, String> {
        let at = |digit: &str, k: usize| self.bind_position(&format!("{digit}_0{k}_{side}"));
        let unit = |v: Vec3| v.try_normalize().ok_or_else(|| "coincident finger joints".to_owned());
        let along = unit(at("middle", 1)? - self.bind_position(&format!("hand_{side}"))?)?;
        let back = unit((at("index", 1)? - at("pinky", 1)?).cross(along))?;
        let mut bent = 0.;
        for digit in &DIGITS[1..] {
            let first = unit(at(digit, 2)? - at(digit, 1)?)?;
            let second = unit(at(digit, 3)? - at(digit, 2)?)?;
            bent += (second - first).dot(back);
        }
        Ok(if bent.abs() > 1e-4 {
            back * bent.signum()
        } else if side == "l" {
            -back
        } else {
            back
        })
    }
}
