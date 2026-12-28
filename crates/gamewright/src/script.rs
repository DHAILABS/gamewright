//! A bounded, inspectable instruction set for quest, inventory and dialogue logic.
//! No filesystem, network or native calls are available to scripts.
mod sources;
use serde::{Deserialize, Serialize};
pub use sources::{Watcher, from_files};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Deserialize, Serialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Module {
    pub name: String,
    pub version: u32,
    pub requires: BTreeMap<String, u32>,
    pub events: BTreeMap<String, Vec<Op>>,
}
#[derive(Clone, Deserialize, Serialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Add(String, i32),
    Set(String, i32),
    Require(String, i32),
    IfBelow(String, i32, usize),
    Emit(String),
    Return,
}
pub type State = BTreeMap<String, i32>;
pub struct Program(BTreeMap<String, Vec<Op>>);
pub struct Frame<'a> {
    code: &'a [Op],
    pub pc: usize,
    pub state: State,
    pub output: Vec<String>,
    remaining: usize,
}
#[derive(Debug, PartialEq)]
pub enum Status {
    Break,
    Running,
    Done,
}
impl Program {
    pub fn link(modules: Vec<Module>) -> Result<Self, String> {
        let mut versions = BTreeMap::new();
        let mut code = BTreeMap::new();
        for m in &modules {
            if m.name.is_empty()
                || m.version == 0
                || versions.insert(m.name.clone(), m.version).is_some()
            {
                return Err(format!("invalid module {}", m.name));
            }
        }
        let mut done = BTreeSet::new();
        while done.len() < modules.len() {
            let prior = done.len();
            for m in &modules {
                if !done.contains(&m.name)
                    && m.requires
                        .iter()
                        .all(|(k, v)| versions.get(k) == Some(v) && done.contains(k))
                {
                    done.insert(m.name.clone());
                }
            }
            if prior == done.len() {
                let mut reasons = Vec::new();
                for module in &modules {
                    for (name, version) in &module.requires {
                        if versions.get(name) != Some(version) || !done.contains(name) {
                            reasons.push(format!(
                                "{} requires {name}@{version}, found {:?}",
                                module.name,
                                versions.get(name)
                            ));
                        }
                    }
                }
                return Err(format!(
                    "missing, incompatible or cyclic module dependency: {}",
                    reasons.join(", ")
                ));
            }
        }
        for m in modules {
            for (name, ops) in m.events {
                if ops.len() > 4096
                    || ops
                        .iter()
                        .any(|x| matches!(x,Op::IfBelow(_,_,j) if *j>=ops.len()))
                    || !matches!(ops.last(), Some(Op::Return))
                {
                    return Err(format!("invalid event {name}"));
                }
                if code.insert(name.clone(), ops).is_some() {
                    return Err(format!("duplicate event {name}"));
                }
            }
        }
        Ok(Self(code))
    }
    pub fn start(&self, event: &str, state: &State) -> Result<Frame<'_>, String> {
        let code = self
            .0
            .get(event)
            .ok_or_else(|| format!("unknown event {event}"))?;
        Ok(Frame {
            code,
            pc: 0,
            state: state.clone(),
            output: vec![],
            remaining: 4096,
        })
    }
    /// Commit state only after a successful return.
    pub fn fire(&self, event: &str, state: &mut State) -> Result<Vec<String>, String> {
        let mut f = self.start(event, state)?;
        f.run_until(None)?;
        *state = f.state;
        Ok(f.output)
    }
}
impl Frame<'_> {
    pub fn instruction(&self) -> Option<&Op> {
        self.code.get(self.pc)
    }
    pub fn remaining(&self) -> usize {
        self.remaining
    }
    pub fn step(&mut self) -> Result<Status, String> {
        if self.remaining == 0 {
            return Err("instruction limit exceeded".into());
        }
        self.remaining -= 1;
        let Some(op) = self.code.get(self.pc) else {
            return Err("past end of code".into());
        };
        let get = |k: &String| self.state.get(k).copied().unwrap_or_default();
        let mut next = self.pc + 1;
        match op {
            Op::Add(k, v) => {
                let value = get(k).checked_add(*v).ok_or("integer overflow")?;
                self.state.insert(k.clone(), value);
            }
            Op::Set(k, v) => {
                self.state.insert(k.clone(), *v);
            }
            Op::Require(k, v) if get(k) < *v => {
                return Err(format!("instruction {} requires {v} {k}", self.pc));
            }
            Op::IfBelow(k, v, j) if get(k) < *v => next = *j,
            Op::Emit(s) => {
                if self.output.len() >= 128 {
                    return Err("event limit exceeded".into());
                }
                self.output.push(s.clone())
            }
            Op::Return => return Ok(Status::Done),
            _ => {}
        }
        self.pc = next;
        Ok(Status::Running)
    }
    pub fn run_until(&mut self, breakpoint: Option<usize>) -> Result<Status, String> {
        loop {
            if breakpoint == Some(self.pc) {
                return Ok(Status::Break);
            }
            if self.step()? == Status::Done {
                return Ok(Status::Done);
            }
        }
    }
}
#[test]
fn rollback_breakpoints_and_loops() {
    let script = Module {
        name: "shop".into(),
        version: 1,
        requires: BTreeMap::new(),
        events: BTreeMap::from([
            (
                "buy".into(),
                vec![
                    Op::Add("fruit".into(), 1),
                    Op::Require("gold".into(), 3),
                    Op::Return,
                ],
            ),
            (
                "forever".into(),
                vec![Op::IfBelow("gold".into(), 1, 0), Op::Return],
            ),
        ]),
    };
    let mut invalid = script.clone();
    invalid.requires.insert("shop".into(), 1);
    assert!(Program::link(vec![invalid]).is_err());
    let p = Program::link(vec![script]).unwrap();
    let mut state = State::new();
    let mut f = p.start("buy", &state).unwrap();
    assert_eq!(f.run_until(Some(1)), Ok(Status::Break));
    assert_eq!(f.state["fruit"], 1);
    assert!(p.fire("buy", &mut state).is_err());
    assert!(p.fire("forever", &mut state).is_err());
    assert!(state.is_empty())
}
