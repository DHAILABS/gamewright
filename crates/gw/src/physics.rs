use gw_physics::{
    Action, Body, Character, CharacterFrame, Contacts, HZ, Hinge, Joint, Layers, Walker, World,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    version: u32,
    bodies: Vec<Body>,
    checkpoints: Vec<u64>,
    #[serde(default)]
    probes: Vec<Probe>,
    #[serde(default)]
    hinges: Vec<Hinge>,
    #[serde(default)]
    joints: Vec<Joint>,
    #[serde(default)]
    inputs: Vec<Input>,
    #[serde(default)]
    characters: BTreeMap<String, Track>,
    #[serde(default)]
    protect_passengers: std::collections::BTreeSet<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Track {
    walker: Walker,
    feet: [f32; 3],
    #[serde(default)]
    controls: Vec<Control>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Control {
    tick: u64,
    velocity: [f32; 2],
    #[serde(default)]
    jump: f32,
}
struct Playback<'a> {
    actor: Character,
    velocity: [f32; 2],
    controls: &'a [Control],
    frame: CharacterFrame,
}
impl<'a> Playback<'a> {
    fn new(world: &mut World, track: &'a Track, end: u64) -> Result<Self, &'static str> {
        if track.controls.len() > 100_000
            || track.controls.windows(2).any(|ab| ab[0].tick >= ab[1].tick)
            || track.controls.iter().any(|c| {
                c.tick == 0
                    || c.tick > end
                    || !c.jump.is_finite()
                    || c.jump < 0.
                    || !c.velocity.iter().all(|v| v.is_finite())
            })
        {
            return Err("invalid character controls or tick order");
        }
        let (actor, frame) = Character::spawn(world, track.walker, track.feet)?;
        Ok(Self {
            actor,
            velocity: [0.; 2],
            controls: &track.controls,
            frame,
        })
    }
    fn step(&mut self, world: &mut World) -> Result<(), &'static str> {
        let mut jump = 0.;
        if let Some((key, rest)) = self.controls.split_first()
            && key.tick == world.tick()
        {
            self.velocity = key.velocity;
            jump = key.jump;
            self.controls = rest;
        }
        self.frame = self.actor.advance(world, self.velocity, jump)?;
        Ok(())
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    tick: u64,
    action: Action,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Probe {
    start: [f32; 3],
    delta: [f32; 3],
    radius: f32,
    #[serde(default)]
    layers: Layers,
}

fn simulate(case: &Case) -> Result<Value, &'static str> {
    let end = *case.checkpoints.last().ok_or("missing checkpoints")?;
    if case.version != 1 || end > 100_000 || case.checkpoints.windows(2).any(|w| w[0] >= w[1]) {
        return Err("expected version 1 with increasing checkpoints through tick 100000");
    }
    if case.bodies.is_empty()
        || case.bodies.len() > 512
        || case.probes.len() > 128
        || case.characters.len() > 32
        || case.characters.len() as u64 * end > 500_000
        || case
            .checkpoints
            .len()
            .saturating_mul(case.bodies.len() + case.probes.len() + case.characters.len())
            > 100_000
    {
        return Err(
            "expected 1..512 bodies, up to 128 probes, 32 characters, 500000 character ticks and 100000 samples",
        );
    }
    if case.probes.iter().any(|p| {
        p.radius <= 0.
            || !p.radius.is_finite()
            || p.delta == [0.; 3]
            || !p.start.iter().chain(&p.delta).all(|c| c.is_finite())
    }) {
        return Err("invalid sphere sweep");
    }
    if case.inputs.len() > 100_000
        || case.inputs.iter().any(|i| i.tick == 0 || i.tick > end)
        || !case.inputs.is_sorted_by_key(|i| i.tick)
    {
        return Err("expected ordered actions from tick 1 through final checkpoint");
    }
    let mut inputs = case.inputs.iter().peekable();
    let mut world = World::default();
    for body in &case.bodies {
        world.insert(body)?;
    }
    if case.hinges.len() + case.joints.len() > 512 {
        return Err("too many joints");
    }
    for hinge in &case.hinges {
        world.hinge(hinge)?;
    }
    for joint in &case.joints {
        world.joint(joint)?;
    }
    if case.protect_passengers.len() > 32
        || case.protect_passengers.iter().any(|id| {
            !case
                .bodies
                .iter()
                .any(|b| b.id == *id && b.mode == gw_physics::Mode::Platform)
        })
    {
        return Err("expected up to 32 named platforms for passenger checks");
    }
    let mut holds = Vec::new();
    let mut actors = BTreeMap::new();
    for (name, track) in &case.characters {
        if name.is_empty() || case.bodies.iter().any(|b| b.id == *name) {
            return Err("character names must be nonempty and distinct from bodies");
        }
        actors.insert(name, Playback::new(&mut world, track, end)?);
    }
    let mut samples = vec![];
    let mut contacts = Contacts::default();
    let mut events = contacts.sample(&mut world);
    for &tick in &case.checkpoints {
        while world.tick() < tick {
            while inputs.peek().is_some_and(|i| i.tick == world.tick() + 1) {
                world.apply(&inputs.next().unwrap().action)?;
            }
            for id in &case.protect_passengers {
                if let Some(blocked) = world.protect_passengers(
                    id,
                    actors.iter().map(|(name, p)| (name.as_str(), &p.actor)),
                )? {
                    holds.push(json!({"tick":world.tick()+1,"platform":id,"blocked":blocked}));
                }
            }
            world.step();
            for playback in actors.values_mut() {
                playback.step(&mut world)?;
            }
            events.extend(contacts.sample(&mut world));
            if events.len() > 100_000 {
                return Err("too many contact transitions");
            }
        }
        let hits: Vec<_> = case
            .probes
            .iter()
            .map(|p| world.sweep_in(p.start, p.delta, p.radius, p.layers))
            .collect();
        let pairs = world.pairs();
        let states = world.states();
        if states.values().any(|s| {
            !s.position
                .iter()
                .chain(&s.velocity)
                .chain(&s.rotation_xyzw)
                .all(|v| v.is_finite())
        }) {
            return Err("physics produced a non-finite state");
        }
        let mut sample = json!({"tick":tick,"states":states,"pairs":pairs,"hits":hits});
        if !actors.is_empty() {
            let frames: BTreeMap<_, _> = actors.iter().map(|(id, p)| (id, &p.frame)).collect();
            sample["characters"] = json!(frames);
        }
        samples.push(sample);
    }
    let mut report = json!({"version":1,"hz":HZ,"checkpoints":samples,"contacts":events});
    if !case.protect_passengers.is_empty() {
        report["holds"] = json!(holds);
    }
    Ok(report)
}

pub fn command(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let [op, path] = args else {
        return Err("usage: gw physics run|verify FILE.json".into());
    };
    if !matches!(op.as_str(), "run" | "verify") {
        return Err("expected physics run or verify".into());
    }
    let case: Case = serde_json::from_slice(&std::fs::read(path)?)?;
    let report = simulate(&case)?;
    if op == "verify" && report != simulate(&case)? {
        return Err("physics replay mismatch".into());
    }
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
