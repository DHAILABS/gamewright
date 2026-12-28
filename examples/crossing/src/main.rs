//! Independent, renderer-free consumer of the character controls.
//! The moving deck is both a coordinate system and a contact surface.
use glam::{Vec3, vec3};
use gw_scene::{
    character::{
        Capsule, Drape, Root, articulate,
        performer::{Intent, Performer, Rig},
        social::{Conversation, Jobs, Line, Mind, Prop, Task},
    },
    direction::dialogue,
};
use serde_json::{Value, json};
use std::{error::Error, fs, path::PathBuf};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const DT: f32 = 1. / 60.;

fn tower() -> Result<Rig> {
    let doc: Value = serde_json::from_slice(&fs::read("captures/tower/production.json")?)?;
    let actor = &doc["characters"]["tower/wizard"];
    // The tower's humanoid mapping drops the skin's identity root.
    let mut pivots = vec![Vec3::ZERO];
    let mut parents = vec![0];
    for i in 0..55 {
        let parent = if i == 0 {
            0
        } else {
            actor["parents"][i].as_u64().ok_or("bad parent")? as usize + 1
        };
        let local: Vec3 = serde_json::from_value(actor["rest"][i]["offset"].clone())?;
        let origin = *pivots.get(parent).ok_or("hierarchy must be topological")?;
        pivots.push(origin + local);
        parents.push(parent);
    }
    let rig = Rig {
        pivots,
        parents,
        targets: vec![],
        count: 0,
        height: 3.02,
    };
    if !rig.valid() {
        return Err("invalid deckhand rig".into());
    }
    Ok(rig)
}

fn main() -> Result<()> {
    let dest = PathBuf::from("captures/crossing");
    fs::create_dir_all(&dest)?;
    let rig = tower()?;
    let mut crew = [Performer::default(), Performer::default()];
    let mut watch = Jobs::default();
    watch.residents.insert(1, Mind::new(Task::Work(7)));
    watch.residents.insert(2, Mind::new(Task::Work(7)));
    let mut lamp = Prop::default();
    let mut cable = Drape::default();
    let mut radio = Conversation::default();
    let calls = [
        Line {
            speaker: 1,
            voice: 0,
            duration: 70,
            next: [Some(1), Some(2)],
        },
        Line {
            speaker: 2,
            voice: 1,
            duration: 64,
            next: [None, None],
        },
        Line {
            speaker: 2,
            voice: 2,
            duration: 44,
            next: [None, None],
        },
    ];
    // A radio test tone with a speech-like envelope, independent of the inn's voices.
    let audio: Vec<_> = (0..24000)
        .map(|i| {
            let t = i as f32 / 16000.;
            ((t * 2920.).sin() * (t * 14.).sin().max(0.) * 15300.) as i16
        })
        .collect();
    let track = articulate(&audio, 16000).unwrap();
    let mut frames = vec![];
    let mut worst = 0f32;
    let mut first_hand = None;
    let mut transfers = 0;
    let mut claimed_ticks = 0;
    let mut feet = [[None; 2]; 2];
    let mut slip = 0f32;
    let mut calls_heard = 0;
    for tick in 0..720u64 {
        let t = tick as f32 * DT;
        let deck = Root {
            at: vec3((t * 0.78).sin(), 0.19 * (t * 1.65).sin(), t * 1.14),
            yaw: 0.39 * t,
        };
        let roots = [-1., 1.].map(|side| Root {
            at: deck.world(Vec3::Z * side * 0.84),
            yaw: deck.yaw + if side < 0. { 0. } else { std::f32::consts::PI },
        });
        let phase = tick % 360;
        let giver = if tick < 360 { 0 } else { 1 };
        if phase == 12 {
            radio.start(&calls, 0);
        }
        if phase == 126 {
            for (i, mind) in watch.residents.values_mut().enumerate() {
                assert!(mind.hear(roots[i].at, deck.at, tick, tick, 3.));
            }
        }
        watch.step(tick, |id, _| id == giver as u32 + 1);
        if watch.holder(7).is_some() {
            claimed_ticks += 1;
        }
        if phase == 180 {
            // Restore halfway through an interruption. The deck keeps moving.
            let data = serde_json::to_vec(&(&crew, &watch, &lamp, &cable, &radio))?;
            (crew, watch, lamp, cable, radio) = serde_json::from_slice(&data)?;
        }
        radio.advance(
            &calls,
            (phase == 92).then_some((radio.generation, giver == 1)),
        );
        let who = radio
            .line()
            .map(|id| calls[id as usize].speaker as usize - 1);
        if phase == 92 && who == Some(1) {
            calls_heard += 1;
        }
        let mut people = vec![];
        let mut sockets = [Vec3::ZERO; 2];
        let mut heads = [Vec3::ZERO; 2];
        let goal = deck.world(vec3(0., 2.18, 0.));
        for i in 0..2 {
            let root = roots[i];
            let intent = Intent {
                root,
                support: (3, deck),
                time: t,
                phase: i as f32,
                dt: DT,
                look: Some(if phase < 110 {
                    roots[1 - i].world(rig.pivots[53])
                } else {
                    goal
                }),
                hands: [None, Some(goal)],
                grip: [0., 0.64],
                mouth: if who == Some(i) {
                    track[(radio.elapsed() * 100 / 60) as usize]
                } else {
                    Default::default()
                },
                ..Default::default()
            };
            let pose = crew[i]
                .sample(&rig, intent, |_| Some(deck.at.y))
                .ok_or("pose failed")?;
            sockets[i] = pose.wrists[1];
            worst = worst.max(sockets[i].distance(goal));
            for j in 0..2 {
                assert!(pose.contacts[j]);
                let q = deck.local(pose.soles[j]);
                slip = slip.max(q.distance(*feet[i][j].get_or_insert(q)));
            }
            let points: Vec<_> = pose
                .bones
                .iter()
                .zip(&rig.pivots)
                .map(|(m, &p)| root.world(m.transform_point3(p)))
                .collect();
            heads[i] = points[6];
            people.push(json!([points, pose.mouth.jaw, pose.blink]));
        }
        if tick == 0 {
            first_hand = Some(sockets[0]);
            lamp.at = goal;
            assert!(lamp.pickup(1, sockets[0]));
        }
        let owner = lamp.owner().unwrap();
        assert!(lamp.follow(owner, sockets[owner as usize - 1]));
        if phase == 150 || phase == 218 {
            assert!(lamp.offer(owner, 3 - owner, tick + 55));
        }
        if phase == 183 {
            lamp.cancel(owner);
            assert!(!lamp.take(3 - owner, goal, tick));
        }
        if phase == 244 {
            assert!(lamp.take(3 - owner, sockets[1 - giver], tick));
            transfers += 1;
        }
        let rest = (0..9)
            .map(|i| lamp.at - Vec3::Y * 0.083 * i as f32)
            .collect::<Vec<_>>();
        let body = roots.map(|q| Capsule {
            a: q.world(rig.pivots[1]),
            b: q.world(rig.pivots[4]),
            radius: 0.24,
        });
        assert!(cable.advance(&rest, 1, DT, vec3(4. * (2. * t).sin(), 0., 2.), &body));
        let shot = dialogue(
            heads[who.unwrap_or(giver)],
            heads[1 - who.unwrap_or(giver)],
            0.68,
            44.,
            |_, _| None,
        )
        .ok_or("camera")?;
        if tick % 2 == 0 {
            frames.push(json!([
                deck.at,
                deck.yaw,
                people,
                cable.points,
                lamp.owner(),
                watch.holder(7),
                who,
                shot
            ]));
        }
    }
    assert!(first_hand.unwrap().distance(lamp.at) > 10.);
    assert_eq!((transfers, calls_heard, lamp.owner()), (2, 2, Some(1)));
    assert!(worst < 0.015 && slip < 0.02 && claimed_ticks > 0);
    let summary = json!({"frames":frames.len(),"transfers":transfers,"station_ticks":claimed_ticks,
        "max_grip_mm":1000.*worst,"max_slide_mm":1000.*slip,"answered_calls":calls_heard});
    fs::write(
        dest.join("report.json"),
        serde_json::to_vec_pretty(&summary)?,
    )?;
    let trace = serde_json::to_string(&json!({"parents":rig.parents,"frames":frames}))?;
    let html = include_str!("../view.html")
        .replace("__REPORT__", &summary.to_string())
        .replace("__TRACE__", &trace);
    fs::write(dest.join("trace.json"), trace)?;
    fs::write(dest.join("crossing.html"), html)?;
    println!("{summary}");
    Ok(())
}
