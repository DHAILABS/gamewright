//! Portable game loop with WebGL 2 and native Android OpenGL ES hosts.
//! Load triangle lists once. Each update emits a camera and a list of draws.
#[cfg(target_os = "android")]
#[doc(hidden)]
pub mod android;
use glam::{Mat4, Vec2, Vec3};
use serde::Serialize;

#[derive(Default, Clone, Copy)]
pub struct Input {
    /// Seconds since start or restart and seconds since the last frame.
    pub time: f32,
    pub dt: f32,
    /// Local X and Z, forward is negative Z.
    pub motion: Vec2,
    /// Yaw and pitch deltas in radians.
    pub look: Vec2,
    pub sprint: bool,
    pub action: bool,
    pub restart: bool,
    pub replay: bool,
}

#[derive(Clone, Copy, Serialize, Debug)]
pub enum Surface {
    Matte,
    Stone,
    Metal,
    Glow,
}

#[derive(Clone, Copy, Serialize, Debug)]
pub struct Mesh {
    first: u32,
    count: u32,
    surface: Surface,
}

#[derive(Default)]
pub struct Scene {
    vertices: Vec<f32>,
}
impl Scene {
    /// Position XYZ and linear colour RGB per vertex, in groups of three.
    /// Degenerate faces are omitted, including the poles of turned profiles.
    pub fn mesh(&mut self, triangles: &[[f32; 6]], surface: Surface) -> Result<Mesh, String> {
        let first = self.vertices.len() / 9;
        if !triangles.len().is_multiple_of(3)
            || first + triangles.len() > 3_000_000
            || triangles.iter().flatten().any(|v| !v.is_finite())
        {
            return Err("expected at most one million complete, finite triangles per scene".into());
        }
        for tri in triangles.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|v| Vec3::from_slice(&v));
            let Some(normal) = (b - a).cross(c - a).try_normalize() else {
                continue;
            };
            for v in tri {
                self.vertices.extend_from_slice(v);
                self.vertices.extend_from_slice(normal.as_ref());
            }
        }
        let count = self.vertices.len() / 9 - first;
        if count == 0 {
            return Err("no visible triangles".into());
        }
        Ok(Mesh {
            first: first as u32,
            count: count as u32,
            surface,
        })
    }
}

#[derive(Clone, Copy, Serialize)]
pub struct Light {
    pub at: Vec3,
    pub range: f32,
    pub color: Vec3,
}

#[derive(Serialize)]
pub struct Frame {
    pub eye: Vec3,
    pub forward: Vec3,
    pub fov: f32,
    pub lights: Vec<Light>,
    pub draws: Vec<(Mesh, Mat4)>,
    /// World-space point sources of the drifting motes and short pickup bursts.
    pub motes: Vec<Vec3>,
    pub bursts: Vec<Vec3>,
    /// Optional horizontal reflection plane in world metres.
    pub mirror: Option<f32>,
    pub task: String,
    pub progress: Vec<bool>,
    pub complete: bool,
    /// Game-supplied replay data. The renderer leaves its contents alone.
    pub detail: serde_json::Value,
}
impl Default for Frame {
    fn default() -> Self {
        Self {
            eye: Vec3::ZERO,
            forward: Vec3::NEG_Z,
            fov: 60.0_f32.to_radians(),
            lights: vec![],
            draws: vec![],
            motes: vec![],
            bursts: vec![],
            mirror: None,
            task: String::new(),
            progress: vec![],
            complete: false,
            detail: serde_json::Value::Null,
        }
    }
}
impl Frame {
    pub fn draw(&mut self, mesh: Mesh, transform: Mat4) {
        self.draws.push((mesh, transform));
    }
    fn camera(&self, aspect: f32) -> Result<Mat4, &'static str> {
        if !self.eye.is_finite()
            || !self.forward.is_finite()
            || self.forward.cross(Vec3::Y).length_squared() < 1e-8
            || !(0.05..3.1).contains(&self.fov)
            || !aspect.is_finite()
            || aspect <= 0.
        {
            return Err("invalid browser camera");
        }
        let vp = Mat4::perspective_rh_gl(self.fov, aspect, 0.035, 300.)
            * Mat4::look_to_rh(self.eye, self.forward.normalize(), Vec3::Y);
        if !vp.is_finite() {
            return Err("invalid browser projection");
        }
        Ok(vp)
    }
}

pub trait Game: Sized {
    const TITLE: &'static str;
    const FINISH: &'static str;
    const REPLAY: bool = false;
    fn load(scene: &mut Scene) -> Result<Self, String>;
    /// Replace state on restart, including when beginning or leaving a replay.
    fn update(&mut self, input: Input, frame: &mut Frame);
}

/// Native tests can step the same game without a browser.
pub struct Player<G: Game> {
    pub game: G,
    scene: Scene,
    packet: Vec<u8>,
}
impl<G: Game> Player<G> {
    pub fn new() -> Result<Self, String> {
        let mut scene = Scene::default();
        let game = G::load(&mut scene)?;
        let packet = serde_json::to_vec(&serde_json::json!({
            "version": 1, "title": G::TITLE, "finish": G::FINISH, "replay": G::REPLAY
        }))
        .map_err(|e| e.to_string())?;
        Ok(Self {
            game,
            scene,
            packet,
        })
    }
    pub fn tick(&mut self, input: Input, aspect: f32) -> Result<Frame, String> {
        let (frame, vp) = self.advance(input, aspect)?;
        self.packet.clear();
        serde_json::to_writer(&mut self.packet, &(&frame, vp)).map_err(|e| e.to_string())?;
        Ok(frame)
    }
    fn advance(&mut self, input: Input, aspect: f32) -> Result<(Frame, Mat4), String> {
        if !aspect.is_finite()
            || aspect <= 0.
            || !input.time.is_finite()
            || input.time < 0.
            || !input.dt.is_finite()
            || !(0.0..=1.).contains(&input.dt)
            || !input.motion.is_finite()
            || !input.look.is_finite()
        {
            return Err("invalid browser input".into());
        }
        let mut frame = Frame::default();
        self.game.update(input, &mut frame);
        let vp = frame.camera(aspect)?;
        if frame.lights.len() > 32
            || frame.draws.len() > 4096
            || frame.motes.len() + frame.bursts.len() > 1024
            || frame.draws.iter().any(|(mesh, m)| {
                let det = m.determinant();
                !m.is_finite()
                    || !det.is_finite()
                    || det.abs() < 1e-14
                    || (mesh.first as usize + mesh.count as usize) > self.scene.vertices.len() / 9
            })
            || frame.lights.iter().any(|l| {
                !l.at.is_finite()
                    || !l.color.is_finite()
                    || !(0.0..=10000.).contains(&l.range)
                    || l.range == 0.
            })
            || frame.mirror.is_some_and(|y| !y.is_finite())
            || frame
                .motes
                .iter()
                .chain(&frame.bursts)
                .any(|v| !v.is_finite())
        {
            return Err("invalid transform, light or effect, or scene limits exceeded".into());
        }
        Ok((frame, vp))
    }
}

/// Host reads the returned spans immediately, before the next mutating call.
/// No allocation or pointer is supplied by JavaScript.
#[doc(hidden)]
pub struct Bridge<G: Game> {
    player: Option<Player<G>>,
    error: String,
}
impl<G: Game> Default for Bridge<G> {
    fn default() -> Self {
        Self {
            player: None,
            error: String::new(),
        }
    }
}
#[doc(hidden)]
impl<G: Game> Bridge<G> {
    pub fn init(&mut self) -> u32 {
        self.error.clear();
        match Player::new() {
            Ok(game) => {
                self.player = Some(game);
                1
            }
            Err(e) => {
                self.player = None;
                self.error = e;
                0
            }
        }
    }
    pub fn data(&self) -> &[u8] {
        if self.error.is_empty()
            && let Some(p) = &self.player
        {
            &p.packet
        } else {
            self.error.as_bytes()
        }
    }
    pub fn mesh(&self) -> &[f32] {
        self.player.as_ref().map_or(&[], |p| &p.scene.vertices)
    }
    pub fn step(&mut self, time: f32, dt: f32, aspect: f32, axes: [f32; 4], flags: u32) -> u32 {
        let Some(player) = &mut self.player else {
            return 0;
        };
        self.error.clear();
        let [x, z, yaw, pitch] = axes;
        let input = Input {
            time,
            dt,
            motion: Vec2::new(x, z),
            look: Vec2::new(yaw, pitch),
            sprint: flags & 1 != 0,
            action: flags & 2 != 0,
            restart: flags & 4 != 0,
            replay: flags & 8 != 0,
        };
        if let Err(e) = player.tick(input, aspect) {
            self.error = e;
            0
        } else {
            1
        }
    }
}

/// Export one game per standalone module. The seven symbols belong to the
/// Gamewright web ABI. There are no host imports or foreign memory writes.
#[macro_export]
macro_rules! export {
    ($game:ty) => {
        #[cfg(target_os = "android")]
        mod gamewright_native {
            use super::*;
            use $crate::android::{JNIEnv, Session, jclass, jstring};
            std::thread_local! {
                static SESSION: std::cell::RefCell<Session<$game>> = Default::default();
            }

            // SAFETY: The cdylib exports a single entry point for the Java GL thread.
            #[unsafe(no_mangle)]
            pub unsafe extern "system" fn Java_dev_gamewright_Player_draw(
                env: *mut JNIEnv,
                _: jclass,
                width: i32,
                height: i32,
                dt: f32,
                x: f32,
                z: f32,
                yaw: f32,
                pitch: f32,
                flags: i32,
            ) -> jstring {
                SESSION.with_borrow_mut(|s| unsafe {
                    s.draw(env, [width, height], dt, [x, z, yaw, pitch], flags)
                })
            }
        }
        #[cfg(target_arch = "wasm32")]
        mod gamewright_exports {
            use super::*;
            std::thread_local! {
                static GAME: std::cell::RefCell<$crate::Bridge<$game>> = Default::default();
            }
            // SAFETY: a single expansion owns all the gw_* names in this cdylib.
            #[unsafe(no_mangle)]
            pub extern "C" fn gw_version() -> u32 {
                1
            }
            #[unsafe(no_mangle)]
            pub extern "C" fn gw_init() -> u32 {
                GAME.with_borrow_mut(|b| b.init())
            }
            #[unsafe(no_mangle)]
            pub extern "C" fn gw_ptr() -> usize {
                GAME.with_borrow(|b| b.data().as_ptr() as usize)
            }
            #[unsafe(no_mangle)]
            pub extern "C" fn gw_len() -> usize {
                GAME.with_borrow(|b| b.data().len())
            }
            #[unsafe(no_mangle)]
            pub extern "C" fn gw_vertices() -> usize {
                GAME.with_borrow(|b| b.mesh().as_ptr() as usize)
            }
            #[unsafe(no_mangle)]
            pub extern "C" fn gw_floats() -> usize {
                GAME.with_borrow(|b| b.mesh().len())
            }
            #[unsafe(no_mangle)]
            pub extern "C" fn gw_step(
                t: f32,
                dt: f32,
                aspect: f32,
                x: f32,
                z: f32,
                yaw: f32,
                pitch: f32,
                flags: u32,
            ) -> u32 {
                GAME.with_borrow_mut(|b| b.step(t, dt, aspect, [x, z, yaw, pitch], flags))
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    const TRI: [[f32; 6]; 3] = [
        [0., 0., 0., 1., 0., 0.],
        [1., 0., 0., 0., 1., 0.],
        [0., 1., 0., 0., 0., 1.],
    ];

    #[test]
    fn upload_skips_degenerate_faces_and_rejects_invalid_meshes() {
        let mut s = Scene::default();
        assert!(s.mesh(&TRI[..2], Surface::Stone).is_err());
        assert!(s.mesh(&[TRI[0]; 3], Surface::Stone).is_err());
        let mut bad = TRI;
        bad[1][4] = f32::NAN;
        assert!(s.mesh(&bad, Surface::Stone).is_err());
        let m = s
            .mesh(&[TRI, [TRI[0]; 3]].concat(), Surface::Stone)
            .unwrap();
        assert_eq!((m.first, m.count), (0, 3));
        assert_eq!(&s.vertices[6..9], &[0., 0., 1.]);
        assert_eq!(s.mesh(&TRI, Surface::Glow).unwrap().first, 3);
    }

    struct Probe(Mesh);
    impl Game for Probe {
        const TITLE: &'static str = "Probe";
        const FINISH: &'static str = "Complete";
        fn load(scene: &mut Scene) -> Result<Self, String> {
            scene.mesh(&TRI, Surface::Metal).map(Self)
        }
        fn update(&mut self, i: Input, f: &mut Frame) {
            f.draw(self.0, if i.action { Mat4::ZERO } else { Mat4::IDENTITY });
            if i.sprint {
                f.forward = Vec3::Y;
            }
            if i.motion.x > 0. {
                f.lights = vec![
                    Light {
                        at: Vec3::Y,
                        range: 1.,
                        color: Vec3::ONE
                    };
                    33
                ];
            }
            f.complete = i.restart && i.replay;
        }
    }
    #[test]
    fn bridge_errors_are_readable_and_recoverable() {
        let mut game = Bridge::<Probe>::default();
        assert_eq!(game.init(), 1);
        assert_eq!(game.mesh().len(), 27);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(game.data()).unwrap()["title"],
            "Probe"
        );
        for (dt, aspect, x, flags) in [
            (1.1, 1., 0., 0),
            (0., 0., 0., 0),
            (0., 1., f32::NAN, 0),
            (0., 1., 0., 1),
            (0., 1., 0., 2),
            (0., 1., 1., 0),
        ] {
            assert_eq!(game.step(0., dt, aspect, [x, 0., 0., 0.], flags), 0);
            assert!(
                std::str::from_utf8(game.data())
                    .unwrap()
                    .starts_with("invalid")
            );
        }
        assert_eq!(game.step(0., 0., 1., [0.; 4], 12), 1);
        let pair: serde_json::Value = serde_json::from_slice(game.data()).unwrap();
        assert_eq!(pair[0]["complete"], true);
        assert_eq!(pair[1].as_array().unwrap().len(), 16);
    }
}
