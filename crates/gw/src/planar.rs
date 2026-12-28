use gw_physics::{
    Contacts, HZ, Layers,
    planar::{Action, Body, Hinge, Shape, World},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    version: u32,
    gravity: [f32; 2],
    map: Option<String>,
    bodies: Vec<Body>,
    #[serde(default)]
    hinges: Vec<Hinge>,
    #[serde(default)]
    inputs: Vec<Input>,
    #[serde(default)]
    probes: Vec<Probe>,
    checkpoints: Vec<u64>,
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
    start: [f32; 2],
    delta: [f32; 2],
    radius: f32,
    #[serde(default)]
    layers: Layers,
}

fn simulate(case: &Case, tiles: &[Body]) -> Result<Value, &'static str> {
    let end = *case.checkpoints.last().ok_or("missing checkpoints")?;
    if case.version != 1
        || end > 100000
        || case.checkpoints.windows(2).any(|w| w[0] >= w[1])
        || case.inputs.len() > 100000
        || case.inputs.windows(2).any(|w| w[0].tick > w[1].tick)
        || case.inputs.iter().any(|i| i.tick == 0 || i.tick > end)
    {
        return Err(
            "expected version 1, increasing checkpoints and ordered inputs within ticks 1..100000",
        );
    }
    if case.bodies.is_empty()
        || case.bodies.len() > 512
        || case.hinges.len() > 512
        || tiles.len() > 4096
        || case
            .checkpoints
            .len()
            .saturating_mul(case.bodies.len() + case.probes.len())
            > 100000
        || case.probes.iter().any(|p| {
            p.radius <= 0.
                || !p.radius.is_finite()
                || p.delta == [0.; 2]
                || !p.delta.iter().chain(&p.start).all(|v| v.is_finite())
        })
    {
        return Err("invalid planar probe or scene budget");
    }
    let mut world = World::new(case.gravity)?;
    for body in tiles.iter().chain(&case.bodies) {
        world.insert(body)?;
    }
    for hinge in &case.hinges {
        world.hinge(hinge)?;
    }
    let mut inputs = case.inputs.iter().peekable();
    let mut contacts = Contacts::default();
    let mut events = vec![];
    let mut samples = vec![];
    for &tick in &case.checkpoints {
        while world.tick() < tick {
            while inputs.peek().is_some_and(|i| i.tick == world.tick() + 1) {
                world.apply(&inputs.next().unwrap().action)?;
            }
            world.step();
            events.extend(contacts.sample_planar(&world));
            if events.len() > 100000 {
                return Err("too many planar contacts");
            }
        }
        let states: BTreeMap<_, _> = case
            .bodies
            .iter()
            .filter_map(|b| world.state(&b.id).map(|s| (&b.id, s)))
            .collect();
        if states.values().any(|s| {
            !s.angle_deg.is_finite()
                || !s.angular_speed_deg.is_finite()
                || !s.position.iter().chain(&s.velocity).all(|v| v.is_finite())
        }) {
            return Err("nonfinite planar state");
        }
        let hits = case
            .probes
            .iter()
            .map(|p| world.sweep(p.start, p.delta, p.radius, p.layers))
            .collect::<Vec<_>>();
        samples.push(json!({"tick":tick,"states":states,"pairs":world.pairs(),"hits":hits}));
    }
    Ok(
        json!({"version":1,"hz":HZ,"checkpoints":samples,"contacts":events,"tile_boxes":tiles.len()}),
    )
}

pub fn command(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let [op, path] = args else {
        return Err("usage: gw physics2d run|verify|trace FILE.json".into());
    };
    if !matches!(op.as_str(), "run" | "verify" | "trace") {
        return Err("expected physics2d run, verify or trace".into());
    }
    let path = Path::new(path);
    let mut case: Case = serde_json::from_slice(&std::fs::read(path)?)?;
    let tiles: Vec<_> = if let Some(source) = &case.map {
        let text = std::fs::read_to_string(path.parent().unwrap_or(Path::new(".")).join(source))?;
        let map = gw_tiles::Map::parse(&text, |_, c| Some(c == '#'))
            .map_err(|e| format!("tile map: {e:?}"))?;
        map.collision(|b| *b)
            .boxes()
            .take(4097)
            .enumerate()
            .map(|(i, (at, size))| Body::fixed(format!("tile/{i}"), Shape::Box { size }, at))
            .collect()
    } else {
        vec![]
    };
    if op == "trace" {
        let end = *case.checkpoints.last().ok_or("missing checkpoints")?;
        if end > 100000 || case.checkpoints.windows(2).any(|p| p[0] >= p[1]) {
            return Err("invalid trace range".into());
        }
        case.checkpoints = (0..=end).collect();
    }
    let mut report = simulate(&case, &tiles)?;
    if op == "trace" {
        report["bodies"] = json!(case.bodies);
        report["tiles"] = json!(tiles);
        report["inputs"] = json!(
            case.inputs
                .iter()
                .map(|i| json!({"tick":i.tick,"action":i.action}))
                .collect::<Vec<_>>()
        );
        println!("{}", serde_json::to_string(&report)?);
        return Ok(());
    }
    if op == "verify" && report != simulate(&case, &tiles)? {
        return Err("planar replay mismatch".into());
    }
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
