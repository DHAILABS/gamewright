use crate::game::*;
use glam::{Vec2, Vec3, uvec2, vec2, vec3};
use gw_physics::planar::{Body, Shape, World};
use gw_tiles::lamps::*;
use world_viewer::locale::Catalogue;
use world_viewer::{font::BODY, overlay::Overlay};
pub struct Menu {
    board: Option<World>,
    locale: Catalogue,
    pub editor: Option<world_viewer::widgets::field::TextField>,
    pub clipboard: String,
    pub open: bool,
    pub norsk: bool,
    pub notice: Option<(u32, String)>,
    tiles: Layers,
    ball: Ball,
}
impl Menu {
    pub fn new() -> anyhow::Result<Self> {
        let mut tiles = Layers::new(uvec2(15, 8), 3).unwrap();
        for y in 0..8 {
            for x in 0..15 {
                tiles.put(
                    0,
                    uvec2(x, y),
                    Tile {
                        id: 1,
                        ..Default::default()
                    },
                );
                if ((x == 5 || x == 10) && y != 4 && y != 5)
                    || y == 0
                    || y == 7
                    || x == 0
                    || x == 14
                {
                    tiles.put(
                        1,
                        uvec2(x, y),
                        Tile {
                            id: 2,
                            solid: true,
                            opaque: true,
                        },
                    );
                }
            }
        }
        let board = if crate::SIEGE {
            let mut world = World::new([0.; 2]).map_err(anyhow::Error::msg)?;
            for y in 0..8 {
                for x in 0..15 {
                    if tiles.top(uvec2(x, y)) == Some(2) {
                        let mut b = Body::fixed(
                            format!("wall{x}-{y}"),
                            Shape::Box { size: [1.; 2] },
                            [x as f32 + 0.5, y as f32 + 0.5],
                        );
                        b.restitution = 1.;
                        b.friction = 0.;
                        world.insert(&b).map_err(anyhow::Error::msg)?;
                    }
                }
            }
            let mut b = Body::fixed("light", Shape::Disk { radius: 0.27 }, [3., 3.]);
            b.mode = gw_physics::Mode::Dynamic;
            b.velocity = [3., 1.6];
            b.restitution = 1.;
            b.friction = 0.;
            b.continuous = true;
            world.insert(&b).map_err(anyhow::Error::msg)?;
            Some(world)
        } else {
            None
        };
        let locale = Catalogue::from_csv("en", include_str!("../ui/kingdom.csv"))?;
        if crate::SIEGE {
            let en = locale.select("en");
            for (i, stop) in ROUTE.iter().enumerate() {
                anyhow::ensure!(
                    en.text(&format!("objective.{i}")) == stop.3,
                    "stale objective {i}"
                );
            }
            anyhow::ensure!(locale.missing("nb").is_empty(), "incomplete translation");
        }
        Ok(Self {
            locale,
            board,
            editor: None,
            clipboard: String::new(),
            open: false,
            norsk: false,
            notice: None,
            tiles,
            ball: Ball {
                at: vec2(3., 3.),
                velocity: vec2(3., 1.6),
                radius: 0.27,
            },
        })
    }
    pub fn tick(&mut self) {
        if let Some(w) = &mut self.board {
            if self.open {
                w.step();
                w.step();
                self.ball.at = w.state("light").unwrap().position.into();
            }
        } else {
            self.tiles.step(&mut self.ball, 1. / HZ, 1.);
        }
    }
    pub fn draw(&self, o: &mut Overlay, g: &Game, heading: f32) {
        let size = o.layout().size;
        let panel = [0.018, 0.03, 0.054];
        let ivory = [0.99, 0.965, 0.86];
        let gold = [1., 0.76, 0.29];
        let teal = [0.37, 0.94, 0.84];
        let h = o.text_height(&BODY);
        let time = (((7. + g.tick as f32 / 1500.) % 24.) * 60.) as usize;
        let top = if self.norsk {
            "KLOKKENE I DALEN"
        } else {
            if crate::SIEGE {
                "THE SHATTERED KINGDOM"
            } else {
                "THE LIVING KINGDOM"
            }
        };
        let language = self.locale.select(if self.norsk { "nb-NO" } else { "en" });
        let row = if let Some(n) = g.next() {
            let key = format!("objective.{}", g.stage);
            let objective = if crate::SIEGE {
                language.text(&key)
            } else {
                n.3
            };
            format!("{objective}    {:.0} m", n.pos().distance(g.pos))
        } else {
            let end = if self.norsk {
                "Alle fire klokkene ringer"
            } else {
                "All four bells are singing"
            };
            if g.keeper.is_empty() {
                end.into()
            } else {
                format!("{end}   /   {}", g.keeper)
            }
        };
        let label = format!("{top}     /     {:02}:{:02}", time / 60, time % 60);
        let w = o.text_width(&BODY, &row).max(o.text_width(&BODY, &label)) + 46.;
        o.rect(vec2(30., 24.), vec2(w, h * 2. + 44.), panel, 0.89);
        o.rect(vec2(30., 24.), vec2(5., h * 2. + 44.), gold, 1.);
        o.text(vec2(52., 58.), &label, gold);
        o.text(vec2(52., 63. + h), &row, ivory);
        let coins = g.count("coins");
        let inventory = format!(
            "{} / 4   {}       {}   {}",
            g.count("bells"),
            language.cardinal("bell", 4),
            coins,
            language.cardinal("money", coins as i64)
        );
        let w = o.text_width(&BODY, &inventory) + 52.;
        o.rect(vec2(size.x - w - 30., 24.), vec2(w, h + 32.), panel, 0.88);
        o.text(vec2(size.x - w - 5., 63.), &inventory, ivory);
        if let Some(stop) = g.next() {
            let delta = Vec2::from_angle(heading)
                .rotate(stop.pos() - g.pos)
                .normalize_or_zero()
                * vec2(1., -1.);
            let c = vec2(size.x - 88., 160.);
            o.diamond(c, 47., panel);
            o.line(c, c + delta * 31., 5., teal, 1.);
            o.diamond(c + delta * 31., 8., gold)
        }
        let prompt;
        let line = if g.aid > 0 {
            "Linked light    /    Shared haste"
        } else if let Some((_, s)) = self
            .notice
            .as_ref()
            .filter(|(t, _)| g.tick.saturating_sub(*t) < 54)
        {
            s.as_str()
        } else if g.timer > 0 || g.next().is_none() {
            g.line.as_str()
        } else if let Some(n) = g
            .next()
            .filter(|n| n.pos().distance(g.pos) < 2.4 && n.key() != 0)
        {
            let (key, id) = match n.key() {
                1 if n.2 == "buy" => ("E", "buy"),
                1 => ("E", "speak"),
                2 if n.2 == "quench" => ("1", "rain"),
                3 if n.2 == "restore" => ("2", "ward"),
                2 => ("1", "ice"),
                _ => ("2", "light"),
            };
            prompt = format!("{key}     {}", language.text(id));
            prompt.as_str()
        } else if self.norsk {
            "WASD   Gå    Piler   Se    I   Veske    F5   Lagre    F9   Last"
        } else {
            "WASD   Travel     Arrows   Look     I   Satchel     F5   Save     F9   Load"
        };
        let line = language.text(line);
        let w = o.text_width(&BODY, line) + 56.;
        let x = (size.x - w) * 0.5;
        o.rect(vec2(x, size.y - h - 66.), vec2(w, h + 32.), panel, 0.87);
        o.text(vec2(x + 28., size.y - h - 25.), line, ivory);
        o.rect(
            vec2(0., size.y - 7.),
            vec2(size.x * g.stage as f32 / ROUTE.len() as f32, 7.),
            gold,
            1.,
        );
        if self.open || g.timer > 0 && g.stage > 0 && ROUTE[g.stage - 1].2 == "buy" {
            let origin = vec2(size.x - 504., 238.);
            o.rect(origin, vec2(464., 433.), panel, 0.94);
            o.text(
                origin + vec2(26., 51.),
                if self.norsk {
                    "REISEVESKE"
                } else {
                    "COURIER'S SATCHEL"
                },
                gold,
            );
            o.text(
                origin + vec2(26., 101.),
                &format!(
                    "{}  {}       {}  {}       {}  {}",
                    if self.norsk { "Olje" } else { "Oil" },
                    g.count("oil"),
                    if self.norsk { "Segl" } else { "Seals" },
                    g.count("gates"),
                    if self.norsk { "Klokker" } else { "Bells" },
                    g.count("bells")
                ),
                ivory,
            );
            let base = origin + vec2(32., 143.);
            let lamps = [
                Lamp {
                    at: self.ball.at,
                    color: vec3(1.2, 0.83, 0.32),
                    radius: 8.,
                },
                Lamp {
                    at: vec2(12., 3.),
                    color: vec3(0.06, 0.69, 0.77),
                    radius: 5.,
                },
            ];
            for y in 0..8 {
                for x in 0..15 {
                    let c = uvec2(x, y);
                    let p = c.as_vec2();
                    let color = if self.tiles.top(c) == Some(2) {
                        vec3(0.32, 0.19, 0.09)
                    } else if crate::SIEGE {
                        let n = vec3((p.x * 1.6).cos() * 0.26, (p.y * 1.3).sin() * 0.19, 1.);
                        self.tiles.shade(
                            p + Vec2::splat(0.5),
                            n,
                            2.7,
                            &lamps,
                            vec3(0., 0., 1.),
                            vec3(0.02, 0.026, 0.04),
                            Vec3::splat(0.024),
                        )
                    } else {
                        self.tiles
                            .light(p + Vec2::splat(0.5), &lamps, Vec3::splat(0.044))
                    };
                    o.rect(
                        base + p * 26.,
                        Vec2::splat(25.),
                        color.min(Vec3::ONE).to_array(),
                        1.,
                    )
                }
            }
            o.diamond(base + self.ball.at * 26., 8., ivory);
            o.text(
                origin + vec2(26., 376.),
                if crate::SIEGE {
                    if self.norsk {
                        "I   Lukk      L   Språk      F2   Navn"
                    } else {
                        "I   Close      L   EN / NO      F2   Name"
                    }
                } else {
                    "I    Close        L    EN / NO"
                },
                teal,
            )
        }

        if let Some(editor) = &self.editor {
            let at = (size - vec2(530., 185.)) * 0.5;
            o.rect(at, vec2(530., 185.), panel, 0.98);
            o.text(
                at + vec2(28., 43.),
                if self.norsk {
                    "DALENS VOKTER"
                } else {
                    "KEEPER OF THE VALLEY"
                },
                gold,
            );
            editor.draw(
                o,
                world_viewer::widgets::Rect {
                    at: at + vec2(28., 62.),
                    size: vec2(474., 52.),
                },
                true,
            );
            o.text(
                at + vec2(28., 154.),
                if self.norsk {
                    "Enter    Bekreft        Esc    Avbryt"
                } else {
                    "Enter    Confirm        Esc    Cancel"
                },
                teal,
            );
        }
    }
}
#[test]
fn lamp_bounces_in_the_satchel() {
    let mut menu = Menu::new().unwrap();
    menu.open = true;
    let mut bounced = false;
    let mut last = menu.ball.at.x;
    for _ in 0..120 {
        menu.tick();
        assert!((1.2..13.8).contains(&menu.ball.at.x));
        bounced |= menu.ball.at.x < last;
        last = menu.ball.at.x;
    }
    assert!(bounced);
}
