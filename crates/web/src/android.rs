//! Native Android host. GLSurfaceView owns the current EGL context and thread.
//! Only status changes cross JNI. Meshes, animation, and drawing stay in Rust.
use super::*;
use glow::{Context as Gl, HasContext, PixelUnpackData, UniformLocation};
pub use jni_sys::{JNIEnv, jclass, jstring};
use serde_json::json;
use std::collections::HashMap;

pub struct Session<G: Game> {
    player: Option<Player<G>>,
    renderer: Option<Renderer>,
    time: f32,
    bursts: Vec<(Vec3, f32)>,
    status: String,
}
impl<G: Game> Default for Session<G> {
    fn default() -> Self {
        Self {
            player: None,
            renderer: None,
            time: 0.,
            bursts: vec![],
            status: String::new(),
        }
    }
}

impl<G: Game> Session<G> {
    /// # Safety
    /// Only call from the Java renderer with its current JNI and GL contexts.
    pub unsafe fn draw(
        &mut self,
        env: *mut JNIEnv,
        size: [i32; 2],
        dt: f32,
        axes: [f32; 4],
        flags: i32,
    ) -> jstring {
        let text = match self.render(size, dt, axes, flags) {
            Ok(None) => return std::ptr::null_mut(),
            Ok(Some(text)) => text,
            Err(error) => json!({"error":error}).to_string(),
        };
        let units: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: NewString copies the valid UTF-16 slice before returning.
        unsafe { ((**env).NewString.unwrap())(env, units.as_ptr(), units.len() as i32) }
    }
    fn render(
        &mut self,
        [w, h]: [i32; 2],
        dt: f32,
        [x, z, yaw, pitch]: [f32; 4],
        flags: i32,
    ) -> Result<Option<String>, String> {
        if w <= 0 || h <= 0 {
            return Ok(None);
        }
        if self.player.is_none() {
            self.player = Some(Player::new()?);
        }
        let player = self.player.as_mut().unwrap();
        if self.renderer.is_none() || flags & 16 != 0 {
            // Android can discard the entire EGL context in the background.
            // Its GL names are already dead. Keep the running game and rebuild.
            self.renderer = Some(Renderer::new(&player.scene)?);
            self.status.clear();
        }
        let renderer = self.renderer.as_mut().unwrap();
        let restart = flags & 4 != 0;
        if restart {
            self.time = 0.;
            self.bursts.clear();
            self.status.clear();
        }
        self.time += dt;
        let input = Input {
            time: self.time,
            dt,
            motion: Vec2::new(x, z),
            look: Vec2::new(yaw, pitch),
            sprint: flags & 1 != 0,
            action: flags & 2 != 0,
            restart,
            replay: flags & 8 != 0,
        };
        let (f, vp) = player.advance(input, w as f32 / h as f32)?;
        self.bursts.retain(|(_, start)| self.time - *start < 1.);
        self.bursts.extend(f.bursts.iter().map(|p| (*p, self.time)));
        renderer.draw([w, h], &f, vp, self.time, &self.bursts)?;
        let status = json!({"title":G::TITLE,"finish":G::FINISH,"replay":G::REPLAY,
            "task":f.task,"progress":f.progress,"complete":f.complete})
        .to_string();
        if status == self.status && f.bursts.is_empty() {
            return Ok(None);
        }
        self.status = status;
        Ok(Some(self.status.clone()))
    }
}

struct Program {
    name: glow::Program,
    loc: HashMap<&'static str, UniformLocation>,
}
impl Program {
    fn get(&self, name: &str) -> Option<&UniformLocation> {
        self.loc.get(name)
    }
    fn new(gl: &Gl, vs: &str, fs: &str, uniforms: &'static str) -> Result<Self, String> {
        // SAFETY: The context is current throughout the callback. The shader
        // strings are the same GLSL ES sources used by the WebGL 2 host.
        unsafe {
            let name = gl.create_program()?;
            for (kind, src) in [(glow::VERTEX_SHADER, vs), (glow::FRAGMENT_SHADER, fs)] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, src);
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    return Err(gl.get_shader_info_log(shader));
                }
                gl.attach_shader(name, shader);
                gl.delete_shader(shader);
            }
            gl.link_program(name);
            if !gl.get_program_link_status(name) {
                return Err(gl.get_program_info_log(name));
            }
            let mut loc = HashMap::new();
            for key in uniforms.split_whitespace() {
                let id = gl
                    .get_uniform_location(name, key)
                    .ok_or_else(|| format!("Missing uniform {key}"))?;
                loc.insert(key, id);
            }
            Ok(Self { name, loc })
        }
    }
}

struct Renderer {
    gl: Gl,
    mesh: Program,
    dust: Program,
    fbo: glow::Framebuffer,
    mirror: glow::Texture,
    depth: glow::Renderbuffer,
    size: [i32; 2],
    // The loaded functions must stay valid for the life of the context.
    _library: libloading::Library,
}

impl Renderer {
    fn new(scene: &Scene) -> Result<Self, String> {
        // SAFETY: GLSurfaceView created a current GLES 3 context. Load only
        // system GLES entry points and retain the handle until GL is dropped.
        unsafe {
            let lib = libloading::Library::new("libGLESv3.so").map_err(|e| e.to_string())?;
            let gl = Gl::from_loader_function(|name| {
                lib.get::<*const std::ffi::c_void>(name.as_bytes())
                    .map(|symbol| *symbol)
                    .unwrap_or(std::ptr::null())
            });
            let mesh = Program::new(
                &gl,
                include_str!("../shaders/mesh.vert"),
                include_str!("../shaders/mesh.frag"),
                "vp model floorY size eye count energy lights polished reflecting material grain reflection",
            )?;
            let dust = Program::new(
                &gl,
                include_str!("../shaders/point.vert"),
                include_str!("../shaders/point.frag"),
                "vp center scale age tint kind",
            )?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(gl.create_buffer()?));
            let data = std::slice::from_raw_parts(
                scene.vertices.as_ptr().cast(),
                std::mem::size_of_val(&scene.vertices[..]),
            );
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, data, glow::STATIC_DRAW);
            for index in 0..3 {
                gl.enable_vertex_attrib_array(index);
                gl.vertex_attrib_pointer_f32(index, 3, glow::FLOAT, false, 36, index as i32 * 12);
            }
            gl.use_program(Some(mesh.name));
            gl.uniform_1_i32(mesh.get("grain"), 1);
            gl.uniform_1_i32(mesh.get("reflection"), 0);
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(gl.create_texture()?));
            let mut seed = 42931u32;
            let noise: Vec<u8> = (0..65536)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed >> 24) as u8
                })
                .collect();
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::R8 as i32,
                256,
                256,
                0,
                glow::RED,
                glow::UNSIGNED_BYTE,
                PixelUnpackData::Slice(Some(&noise)),
            );
            gl.generate_mipmap(glow::TEXTURE_2D);
            gl.active_texture(glow::TEXTURE0);
            let mirror = gl.create_texture()?;
            let depth = gl.create_renderbuffer()?;
            let fbo = gl.create_framebuffer()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(mirror));
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            for axis in [glow::TEXTURE_WRAP_S, glow::TEXTURE_WRAP_T] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, axis, glow::CLAMP_TO_EDGE as i32);
            }
            gl.enable(glow::DEPTH_TEST);
            gl.blend_func(glow::ONE, glow::ONE);
            gl.clear_color(0.65, 0.82, 0.91, 1.);
            Ok(Self {
                gl,
                mesh,
                dust,
                fbo,
                depth,
                mirror,
                size: [0, 0],
                _library: lib,
            })
        }
    }

    fn draw(
        &mut self,
        [w, h]: [i32; 2],
        f: &Frame,
        vp: Mat4,
        t: f32,
        bursts: &[(Vec3, f32)],
    ) -> Result<(), String> {
        let gl = &self.gl;
        let mesh = &self.mesh;
        let (mw, mh) = ((w + 1) / 2, (h + 1) / 2);
        // SAFETY: All objects belong to the current context. The camera, light
        // count and vertex ranges were validated by Player::advance.
        unsafe {
            if f.mirror.is_some() && self.size != [w, h] {
                gl.bind_texture(glow::TEXTURE_2D, Some(self.mirror));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    mw,
                    mh,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    PixelUnpackData::Slice(None),
                );
                gl.bind_renderbuffer(glow::RENDERBUFFER, Some(self.depth));
                gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT16, mw, mh);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(self.mirror),
                    0,
                );
                gl.framebuffer_renderbuffer(
                    glow::FRAMEBUFFER,
                    glow::DEPTH_ATTACHMENT,
                    glow::RENDERBUFFER,
                    Some(self.depth),
                );
                if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                    return Err("Reflection buffer unavailable".into());
                }
                self.size = [w, h];
            }
            gl.use_program(Some(mesh.name));
            gl.uniform_matrix_4_f32_slice(mesh.get("vp"), false, &vp.to_cols_array());
            gl.uniform_1_f32(mesh.get("floorY"), f.mirror.unwrap_or_default());
            gl.uniform_1_i32(mesh.get("polished"), i32::from(f.mirror.is_some()));
            let mut lights = [0.; 128];
            let mut energy = [0.; 96];
            for (i, l) in f.lights.iter().enumerate() {
                lights[i * 4..i * 4 + 4].copy_from_slice(&l.at.extend(l.range).to_array());
                energy[i * 3..i * 3 + 3].copy_from_slice(&l.color.to_array());
            }
            gl.uniform_1_i32(mesh.get("count"), f.lights.len() as i32);
            gl.uniform_4_f32_slice(mesh.get("lights"), &lights);
            gl.uniform_3_f32_slice(mesh.get("energy"), &energy);
            for reflect in [true, false] {
                let mut eye = f.eye;
                let (width, height) = if reflect {
                    let Some(y) = f.mirror else { continue };
                    eye.y = 2. * y - eye.y;
                    (mw, mh)
                } else {
                    (w, h)
                };
                gl.bind_texture(glow::TEXTURE_2D, (!reflect).then_some(self.mirror));
                gl.bind_framebuffer(glow::FRAMEBUFFER, reflect.then_some(self.fbo));
                gl.viewport(0, 0, width, height);
                gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
                gl.uniform_2_f32(mesh.get("size"), width as f32, height as f32);
                gl.uniform_1_i32(mesh.get("reflecting"), i32::from(reflect));
                gl.uniform_3_f32_slice(mesh.get("eye"), &eye.to_array());
                for (m, transform) in &f.draws {
                    let material = match m.surface {
                        Surface::Matte => 0,
                        Surface::Stone => 1,
                        Surface::Metal => 2,
                        Surface::Glow => 3,
                    };
                    gl.uniform_matrix_4_f32_slice(
                        mesh.get("model"),
                        false,
                        &transform.to_cols_array(),
                    );
                    gl.uniform_1_i32(mesh.get("material"), material);
                    gl.draw_arrays(glow::TRIANGLES, m.first as i32, m.count as i32);
                }
            }
            let dust = &self.dust;
            gl.use_program(Some(dust.name));
            gl.enable(glow::BLEND);
            gl.depth_mask(false);
            gl.uniform_matrix_4_f32_slice(dust.get("vp"), false, &vp.to_cols_array());
            gl.uniform_1_f32(dust.get("scale"), h as f32 / (2. * (f.fov / 2.).tan()));
            let points = |p: Vec3, kind, age, color: Vec3, count| {
                gl.uniform_3_f32_slice(dust.get("center"), &p.to_array());
                gl.uniform_1_f32(dust.get("age"), age);
                gl.uniform_3_f32_slice(dust.get("tint"), &color.to_array());
                gl.uniform_1_i32(dust.get("kind"), kind);
                gl.draw_arrays(glow::POINTS, 0, count);
            };
            for l in &f.lights {
                points(l.at, 2, 0., l.color * 0.074, 1);
            }
            for p in &f.motes {
                points(*p, 0, t, Vec3::new(0.49, 1., 1.), 88);
            }
            for (p, start) in bursts {
                points(*p, 1, t - *start, Vec3::new(1., 0.85, 0.42), 112);
            }
            gl.depth_mask(true);
            gl.disable(glow::BLEND);
            let error = gl.get_error();
            if error != glow::NO_ERROR {
                return Err(format!("GLES error {error:#x}"));
            }
        }
        Ok(())
    }
}
