//! Drive the same fixed-step game as the live window. JSON Pointers name
//! observations to check after each block. No GPU is needed for logic checks.
use super::*;
use crate::renderer::Renderer;

use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
#[derive(Deserialize)]
#[serde(transparent)]
pub struct Scenario(gw_cases::Scenario);
impl Scenario {
    fn validate(&self) -> Result<()> {
        self.0.validate().map_err(anyhow::Error::msg)
    }
    pub fn run<G: Game>(
        &self,
        mut game: G,
        observe: impl Fn(&G) -> Value,
        directory: Option<&Path>,
    ) -> Result<Value> {
        self.validate()?;
        let mut output = if let Some(dir) = directory {
            let mut r = Renderer::headless()?;
            r.resize_frame(2016, 1260);
            let canvas = Canvas::new(&r, &game.images(), true)?;
            std::fs::create_dir_all(dir)?;
            Some((r, canvas, dir))
        } else {
            None
        };
        let mut input = Input::default();
        let mut tick = 0u32;
        let mut report = vec![];
        let mut failures = vec![];
        for (i, f) in self.0.frames.iter().enumerate() {
            input.stick = Vec2::from_array(f.stick);
            if let Some(p) = f.click {
                let p = Vec2::from_array(p);
                input.pointer = Some(p);
                game.action(Action::Click(MouseButton::Left, p));
            }
            if f.accept {
                game.action(Action::Button(Command::Accept));
            }
            for _ in 0..f.ticks {
                game.step(&input);
            }
            tick += f.ticks;
            let state = observe(&game);
            for (path, expected) in &f.expect {
                if state.pointer(path) != Some(expected) {
                    failures.push(json!({"index":i,"tick":tick,"path":path,"expected":expected,"actual":state.pointer(path),"missing":state.pointer(path).is_none()}));
                }
            }
            let mut row = json!({"index":i,"tick":tick,"state":state});
            if let Some((r, canvas, dir)) = &mut output {
                let name = format!("frame-{i:03}.png");
                canvas.draw(r, None, |ui| super::draw_board(ui, |ui| game.draw(ui)));
                r.readback()?.save(dir.join(&name))?;
                row["image"] = json!(name);
            }
            report.push(row);
        }
        Ok(json!({"version":1,"passed":failures.is_empty(),"frames":report,"failures":failures}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Counter(u32);
    impl Game for Counter {
        fn images(&self) -> Vec<RgbaImage> {
            vec![]
        }
        fn draw(&self, _: &mut Overlay) {
            unreachable!()
        }
        fn action(&mut self, a: Action) {
            match a {
                Action::Click(_, _) => self.0 += 3,
                Action::Button(Command::Accept) => self.0 *= 2,
                _ => (),
            }
        }
        fn step(&mut self, i: &Input) {
            if i.direction().x > 0. {
                self.0 += 1;
            }
        }
    }
    #[test]
    fn actions_precede_steps_and_missing_differs_from_null() {
        let scenario: Scenario = serde_json::from_value(json!({"version":1,"frames":[
            {"click":[4,5],"accept":true,"stick":[1,0],"ticks":4,"expect":{"/n":10}},
            {"ticks":1,"expect":{"/n":10,"/bad":null}}
        ]}))
        .unwrap();
        let report = scenario
            .run(Counter::default(), |c| json!({"n":c.0}), None)
            .unwrap();
        assert_eq!(report["passed"], false);
        assert_eq!(report["failures"].as_array().unwrap().len(), 1);
        assert_eq!(report["failures"][0]["tick"], 5);
        assert_eq!(report["failures"][0]["missing"], true);
    }
    #[test]
    fn reject_unbounded_or_invalid_input() {
        for f in [
            json!({"ticks":1000001}),
            json!({"ticks":1,"click":[0,630]}),
            json!({"ticks":0,"stick":[1,1]}),
            json!({"ticks":100,"expect":{"wrong":true}}),
        ] {
            let s: Scenario = serde_json::from_value(json!({"version":1,"frames":[f]})).unwrap();
            assert!(s.validate().is_err());
        }
    }
}
