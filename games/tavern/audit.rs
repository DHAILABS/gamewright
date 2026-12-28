//! Exercise the same rig, props, commands and player code without a window.
use super::*;
use gw_scene::character::{
    performer::Intent,
    social::{Prop, Task},
};
use serde_json::{Value, json};
fn report(out: &Path, name: &str, data: Value, trace: &impl serde::Serialize) -> Result<()> {
    fs::write(
        out.join(format!("{name}.trace")),
        serde_json::to_vec(trace)?,
    )?;
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&data)?,
    )?;
    eprintln!("{name} {data}");
    Ok(())
}
fn gait(out: &Path, a: &Assets) -> Result<()> {
    let (mut plants, mut slide, mut long, mut unstable, mut seconds) = (0u32, 0f32, 0, 0, 0f64);
    let mut motion = vec![];
    let mut cloth = vec![];
    for (n, actor) in a.rigs.iter().enumerate() {
        let mut player = Performer::default();
        let mut pins = [None; 2];
        let mut deep = 0.;
        let hz = [30, 60, 90][n % 3];
        for tick in 0..hz * 22 {
            let time = tick as f32 / hz as f32;
            let support = Root {
                at: vec3(
                    0.18 * (time * 0.61).sin(),
                    0.13 * (time * 0.42).cos(),
                    0.15 * time,
                ),
                yaw: time * 0.19,
            };
            let mut v = vec3((time * 0.64).sin() * 0.76, 0., (time * 0.71).sin() * 1.64);
            if time > 17. {
                v.x += 2.;
            }
            let floor = |q: Vec3| 0.09 * q.x + ((q.z + 0.13) / 0.47).floor() * 0.058;
            v.y = floor(v);
            let base = Root {
                at: support.world(v),
                yaw: support.yaw + time * 0.82,
            };
            let intent = Intent {
                time,
                dt: 1. / hz as f32,
                root: base,
                support: (1, support),
                wind: vec3(9. * (time * 1.4).cos(), 0., -5.),
                ..Default::default()
            };
            let pose = player
                .sample(&actor.rig, intent, |p| {
                    Some(floor(support.local(p)) + support.at.y)
                })
                .context("step failed")?;
            if tick == 17 * hz + 1 {
                pins = [None; 2];
            }
            for i in 0..2 {
                let p = support.local(pose.soles[i]);
                if pose.contacts[i] {
                    if let Some(start) = pins[i] {
                        slide = slide.max(p.distance(start) * 1000.);
                    } else {
                        pins[i] = Some(p);
                        plants += 1;
                    }
                } else {
                    pins[i] = None;
                }
            }
            if pose.penetration > 0.010 {
                deep += intent.dt;
            } else {
                deep = 0.;
            }
            if deep > 0.1 {
                long += 1;
            }
            seconds += intent.dt as f64;
            if pose
                .bones
                .iter()
                .any(|m| !m.is_finite() || m.w_axis.truncate().length() > 7.)
            {
                unstable += 1;
            }
            motion.push((n, tick, pose.contacts, pose.soles));
            cloth.push((
                n,
                tick,
                pose.penetration,
                pose.bones[80],
                pose.bones[84],
                pose.bones[85],
            ));
        }
    }
    report(
        out,
        "locomotion",
        json!({"plants":plants,"max_slide_mm":slide}),
        &motion,
    )?;
    report(
        out,
        "secondary",
        json!({"persistent_penetrations":long,"unstable_frames":unstable,"simulated_seconds":seconds}),
        &cloth,
    )
}
fn face(out: &Path, root: &Path, a: &Assets) -> Result<()> {
    let mut records = vec![];
    let mut errors = vec![];
    let mut stops = vec![];
    for i in 40..50 {
        let refs: Vec<(i32, String)> =
            serde_json::from_slice(&fs::read(root.join(format!("ref{i}.json")))?)?;
        let signal = &a.speech[i];
        let mut peaks = vec![];
        for (j, w) in signal.windows(3).enumerate() {
            if w[1].jaw >= 0.16 && w[1].jaw > w[0].jaw && w[1].jaw >= w[2].jaw {
                peaks.push((j as i32 + 1) * 10);
            }
        }
        let mut marks = vec![];
        let mut transitions: Vec<_> = signal
            .iter()
            .enumerate()
            .filter_map(|(j, s)| {
                let seal = s.seal >= 0.5;
                (seal != (j > 0 && signal[j - 1].seal >= 0.5)).then_some((j as i32 * 10, seal))
            })
            .collect();
        let mut consonants = vec![];
        // Two touching bilabials (as in "remember") are one continuous
        // lip contact. There is no release between m and b.
        let mut contacts: Vec<(i32, i32)> = vec![];
        for x in refs.windows(2) {
            if !matches!(x[0].1.as_str(), "p" | "b" | "m") {
                continue;
            }
            if let Some(last) = contacts.last_mut()
                && last.1 == x[0].0
            {
                last.1 = x[1].0;
            } else {
                contacts.push((x[0].0, x[1].0));
            }
        }
        for (on, off) in contacts {
            for (target, closing) in [(on, true), (off, false)] {
                let index = transitions
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, c))| *c == closing)
                    .min_by_key(|(_, (ms, _))| (*ms - target).abs())
                    .context("missing closure or release")?
                    .0;
                let observed = transitions[index].0;
                transitions.drain(..=index);
                stops.push((observed - target).abs());
                consonants.push((target, observed, closing));
            }
        }
        for x in refs.windows(2) {
            if !x[0].1.starts_with(char::from(39)) {
                continue;
            }
            let mid = (x[0].0 + x[1].0) / 2;
            let peak = peaks
                .iter()
                .enumerate()
                .min_by_key(|(_, p)| (**p - mid).abs())
                .context("missing jaw opening")?
                .0;
            let ms = peaks[peak];
            peaks.drain(..=peak);
            let e = (mid - ms).abs();
            marks.push((mid, ms));
            errors.push(e);
        }
        ensure!(!marks.is_empty(), "no stressed vowels in line {i}");
        records.push((i, marks, signal, consonants));
    }
    stops.sort();
    ensure!(!stops.is_empty(), "no consonant reference marks");
    let vowel_count = errors.len();
    errors.extend_from_slice(&stops);
    errors.sort();
    report(
        out,
        "face",
        json!({"p95_sync_ms":errors[(errors.len()*95).div_ceil(100)-1],
        "held_out_lines":records.len(),"vowels":vowel_count,"closures_and_releases":stops.len(),"stop_p95_ms":stops[(stops.len()*95).div_ceil(100)-1],"marks":errors.len(),"worst_ms":errors.last()}),
        &records,
    )
}
fn transfers(out: &Path, a: &Assets) -> Result<()> {
    let mut g = Game::default();
    let (mut failures, mut drift) = (0, 0f32);
    let mut events = vec![];
    let mut actors = vec![Performer::default(); 2];
    for j in 0..36 {
        let initial = g.mug.owner();
        for tick in 0..108 {
            let key = Input {
                serve: tick == 0,
                skip: j % 6 == 0 && tick == 48,
                ..Default::default()
            };
            g.step(a, key)?;
            if let Some(holder) = g.mug.owner() {
                let i = holder as usize;
                let pose = g.solve(a, &mut actors, i, STEP)?;
                let point = pose.wrists[usize::from(i == 0)] + g.socket(a, i);
                drift = drift.max(g.mug.at.distance(point) * 1000.);
                events.push((j, tick, holder, point, g.mug.at));
            }
        }
        if g.mug.pending().is_some()
            || g.serving.is_some()
            || g.mug.owner().is_none()
            || initial.is_some() && ((initial == g.mug.owner()) != (j % 6 == 0))
        {
            failures += 1;
        }
    }
    let mut item = Prop::default();
    ensure!(item.pickup(1, Vec3::ZERO) && !item.pickup(2, Vec3::ZERO));
    ensure!(item.offer(1, 2, 6) && !item.take(2, Vec3::X, 3));
    item.tick(8, STEP, 0.);
    ensure!(!item.take(2, Vec3::ZERO, 8) && item.release(1, Vec3::Y));
    item.tick(9, STEP, 0.);
    ensure!(item.pickup(2, item.at));
    report(
        out,
        "interaction",
        json!({"handoffs":g.deliveries,"max_grip_error_mm":drift,"ownership_errors":failures}),
        &events,
    )
}
fn society(out: &Path, a: &Assets) -> Result<()> {
    let mut g = Game::default();
    g.eye.at.z = 4.84;
    let mut events = vec![];
    let (mut cues, mut collisions, mut interrupt, mut stuck, mut duplicates) = (0, 0, 0, 0, 0);
    for i in 0..16 {
        let mut spoken = vec![];
        for frame in 0..850 {
            let prior = g.talk.generation;
            g.step(
                a,
                Input {
                    talk: frame == 0,
                    direct: g.tick == 0,
                    choice: (frame == 205).then_some(i % 2 == 0),
                    skip: frame == 243 && i % 4 == 3,
                    chair: frame == 10 || frame == 524,
                    drop: frame == 719,
                    ..Default::default()
                },
            )?;
            if prior != g.talk.generation
                && frame < 719
                && let Some(id) = g.talk.line()
            {
                spoken.push(id);
            }
            let eye = g.camera.eye;
            if g.camera_inside(a, eye, None)
                || eye.x.abs() > 7.3
                || eye.y <= 1.1
                || eye.y >= 4.
                || eye.z.abs() > 5.55
                || !eye.is_finite()
            {
                collisions += 1;
            }
            let mut held = std::collections::BTreeSet::new();
            for (&id, m) in &g.jobs.residents {
                if let Task::Work(slot) = m.current {
                    if !held.insert(slot) || g.jobs.holder(slot) != Some(id) {
                        duplicates += 1;
                    }
                }
                if let Task::Seek(_) = m.current
                    && g.tick - m.since > 600
                {
                    stuck += 1;
                }
                if frame == 719 && matches!(m.current, Task::Watch(_)) {
                    interrupt += 1;
                }
            }
            if frame % 4 == 0 {
                events.push((
                    g.tick,
                    g.talk.line(),
                    g.camera,
                    g.jobs.residents[&4].current,
                ));
            }
        }
        let expected = match i % 4 {
            0 | 2 => vec![0, 2, 4, 5, 6],
            1 => vec![0, 1, 3],
            _ => vec![0, 1],
        };
        if spoken != expected {
            cues += 1;
            eprintln!("branch {i} {spoken:?}");
        }
    }
    report(
        out,
        "residents",
        json!({"interruptions":interrupt,"stuck_residents":stuck,"duplicate_claims":duplicates}),
        &events,
    )?;
    report(
        out,
        "direction",
        json!({"branch_runs":16,"cue_errors":cues,"camera_collisions":collisions}),
        &events,
    )
}
fn replay(out: &Path, a: &Assets) -> Result<()> {
    let mut first = Game::default();
    let mut copy = first.clone();
    let mut trace = vec![];
    let mut inputs = vec![];
    let mut restores = 0;
    let mut divergences = 0;
    let mut crossings = 0;
    for k in 0..36000 {
        let t = k % 1800;
        let key = Input {
            forward: match t {
                55..=235 => 1.,
                1090..=1270 => -1.,
                1380..=1490 => 1.,
                1650..=1760 => -1.,
                _ => 0.,
            },
            turn: match t {
                510..=591 => 0.018,
                592..=755 => -0.018,
                756..=837 => 0.018,
                _ => 0.,
            } * if k % 3600 < 1800 { 1. } else { -1. },
            pitch: match t {
                330..=368 => -0.007,
                436..=474 => 0.007,
                _ => 0.,
            },
            talk: t == 80,
            choice: (t == 290).then_some(k % 3600 < 1800),
            serve: t == 653,
            skip: t == 460,
            chair: t == 735 || t == 1530,
            door: t == 0 || t == 300 || t == 1000 || t == 1780,
            drop: t == 910,
            ..Default::default()
        };
        let outside = first.eye.at.z > 6.4;
        first.step(a, key)?;
        if (first.eye.at.z > 6.4) != outside {
            crossings += 1;
        }
        copy.step(a, key)?;
        if [259, 699, 949].contains(&t) {
            ensure!(match t {
                259 => copy.talk.waiting(),
                699 => copy.serving.is_some(),
                _ => copy
                    .jobs
                    .residents
                    .values()
                    .any(|m| matches!(m.current, Task::Watch(_))),
            });
            copy = serde_json::from_slice(&serde_json::to_vec(&copy)?)?;
            restores += 1;
        }
        if first != copy {
            divergences += 1;
        }
        if k % 30 == 0 {
            trace.push((k, first.eye, first.mug, first.talk.line(), first.strikes));
        }
        inputs.push(key);
    }
    fs::write(out.join("player-inputs.json"), serde_json::to_vec(&inputs)?)?;
    report(
        out,
        "tavern",
        json!({"free_play_seconds":first.tick/60,"replay_divergences":divergences,"successful_restores":restores,"deliveries":first.deliveries,"crossings":crossings,"compared_ticks":first.tick}),
        &trace,
    )
}
pub fn run(out: &Path, root: &Path, a: &Assets) -> Result<()> {
    gait(out, a)?;
    face(out, root, a)?;
    transfers(out, a)?;
    society(out, a)?;
    replay(out, a)
}
