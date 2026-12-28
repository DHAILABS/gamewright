//! Opt-in gameplay recording. Captures the actions and fixed-step inputs a
//! game receives, independent of render rate. Scope this to gameplay only.
use super::*;
use anyhow::ensure;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path};
const LIMIT: usize = 100_000;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tape {
    version: u32,
    title: String,
    hz: u32,
    initial: Value,
    entries: Vec<Entry>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    input: Event,
    expected: Value,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Event {
    Action(Action),
    Tick {
        held: Vec<KeyCode>,
        stick: Vec2,
        pointer: Option<Vec2>,
    },
}
struct Recording<'a, G, F> {
    game: G,
    observe: F,
    tape: &'a mut Tape,
}
impl<G: Game, F: Fn(&G) -> Value> Recording<'_, G, F> {
    fn save(&mut self, input: Event) {
        if self.tape.entries.len() <= LIMIT {
            self.tape.entries.push(Entry {
                input,
                expected: (self.observe)(&self.game),
            });
        }
    }
}
impl<G: Game, F: Fn(&G) -> Value> Game for Recording<'_, G, F> {
    fn images(&self) -> Vec<RgbaImage> {
        self.game.images()
    }
    fn draw(&self, ui: &mut Overlay) {
        self.game.draw(ui)
    }
    fn action(&mut self, a: Action) {
        self.game.action(a);
        self.save(Event::Action(a));
    }
    fn step(&mut self, i: &Input) {
        self.game.step(i);
        let mut held: Vec<_> = i.held.iter().copied().collect();
        held.sort_unstable();
        self.save(Event::Tick {
            held,
            stick: i.stick,
            pointer: i.pointer,
        });
    }
}

pub fn record<G: Game>(
    title: &str,
    hz: u32,
    game: G,
    observe: impl Fn(&G) -> Value,
    path: &Path,
) -> Result<()> {
    let mut file = fs::File::create_new(path)?;
    let mut tape = Tape::empty(title, hz, observe(&game));
    super::run(
        title,
        hz,
        Recording {
            game,
            observe,
            tape: &mut tape,
        },
    )?;
    let truncated = tape.entries.len() > LIMIT;
    tape.entries.truncate(LIMIT);
    let mut output = std::io::BufWriter::new(&mut file);
    serde_json::to_writer(&mut output, &tape)?;
    output.flush()?;
    ensure!(!truncated, "only the first {LIMIT} inputs were saved");
    Ok(())
}
impl Tape {
    fn empty(title: &str, hz: u32, initial: Value) -> Self {
        Self {
            version: 1,
            title: title.to_owned(),
            hz,
            initial,
            entries: vec![],
        }
    }
    pub fn load(path: &Path) -> Result<Self> {
        let f = fs::File::open(path)?;
        ensure!(
            f.metadata()?.len() <= 64 * 1024 * 1024,
            "recording exceeds 64 MiB"
        );
        Ok(serde_json::from_reader(std::io::BufReader::new(f))?)
    }
    /// Check every observation in delivery order. Stop at the first
    /// divergence and optionally capture the scene at exactly that point.
    pub fn verify<G: Game>(
        &self,
        title: &str,
        hz: u32,
        mut game: G,
        observe: impl Fn(&G) -> Value,
        image: Option<&Path>,
    ) -> Result<Value> {
        ensure!(
            self.version == 1
                && self.title == title
                && self.hz == hz
                && hz > 0
                && self.entries.len() <= LIMIT,
            "incompatible recording"
        );
        let mut tick = 0;
        let mut actual = observe(&game);
        let mut mismatch = (actual != self.initial)
            .then(|| json!({"index":null,"expected":self.initial,"input":null}));
        let mut consumed = 0;
        for (index, e) in self.entries.iter().enumerate() {
            if mismatch.is_some() {
                break;
            }
            match &e.input {
                Event::Action(a) => game.action(*a),
                Event::Tick {
                    held,
                    stick,
                    pointer,
                } => {
                    ensure!(
                        held.len() <= 512
                            && stick.is_finite()
                            && pointer.is_none_or(Vec2::is_finite),
                        "bad tick at {index}"
                    );
                    game.step(&Input {
                        held: held.iter().copied().collect(),
                        stick: *stick,
                        pointer: *pointer,
                    });
                    tick += 1;
                }
            }
            consumed += 1;
            actual = observe(&game);
            if actual != e.expected {
                mismatch = Some(json!({"index":index,"expected":e.expected,"input":e.input}));
            }
        }
        if let Some(file) = image {
            let mut r = crate::renderer::Renderer::headless()?;
            r.resize_frame(2016, 1260);
            let mut canvas = Canvas::new(&r, &game.images(), true)?;
            canvas.draw(&r, None, |ui| super::draw_board(ui, |ui| game.draw(ui)));
            r.readback()?.save(file)?;
        }
        Ok(
            json!({"version":1,"passed":mismatch.is_none(),"mismatch":mismatch,"tick":tick,"state":actual,"consumed":consumed,"total":self.entries.len()}),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Demo(i32);
    impl Game for Demo {
        fn images(&self) -> Vec<RgbaImage> {
            vec![]
        }
        fn action(&mut self, a: Action) {
            self.0 += match a {
                Action::Key(KeyCode::KeyR) => 1,
                Action::Button(Command::Accept) => 2,
                Action::Click(_, p) => p.x as i32,
                _ => 0,
            };
        }
        fn draw(&self, _: &mut Overlay) {
            unreachable!()
        }
        fn step(&mut self, i: &Input) {
            self.0 += i32::from(i.held(KeyCode::KeyW))
                + i.pointer.unwrap().y as i32
                + (i.stick.x * 10.) as i32;
        }
    }
    #[test]
    fn live_inputs_and_first_difference() -> Result<()> {
        let observe = |game: &Demo| json!(game.0);
        let mut tape = Tape::empty("demo", 60, json!(0));
        {
            let mut r = Recording {
                game: Demo::default(),
                observe,
                tape: &mut tape,
            };
            r.action(Action::Key(KeyCode::KeyR));
            r.action(Action::Click(MouseButton::Left, vec2(5., 4.)));
            r.action(Action::Button(Command::Accept));
            r.step(&Input {
                held: HashSet::from([KeyCode::KeyW]),
                pointer: Some(vec2(2., 4.)),
                stick: vec2(0.3, 0.),
            });
        }
        let mut tape: Tape = serde_json::from_slice(&serde_json::to_vec(&tape)?)?;
        let check = |t: &Tape| t.verify("demo", 60, Demo::default(), observe, None);
        let ok = check(&tape)?;
        assert_eq!(ok["passed"], true);
        assert_eq!(ok["state"], 16);
        assert!(
            tape.verify("demo", 30, Demo::default(), observe, None)
                .is_err()
        );
        tape.entries[1].expected = json!(7);
        let diff = check(&tape)?;
        assert_eq!(diff["mismatch"]["index"], 1);
        assert_eq!(diff["tick"], 0);
        assert_eq!(diff["state"], 6);
        assert_eq!(diff["consumed"], 2);
        Ok(())
    }
}
