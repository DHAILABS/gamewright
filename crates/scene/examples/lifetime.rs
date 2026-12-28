//! A long ownership chain should never depend on the machine stack.
use gw_scene::{
    graph::{Node, Scene, Transform},
    world::World,
};
use std::{collections::BTreeMap, time::Instant};

fn main() -> Result<(), String> {
    let start = Instant::now();
    let mut world = World::new(Scene {
        version: 1,
        prefabs: BTreeMap::from([(
            "lamp".into(),
            vec![Node {
                id: "light".into(),
                component: Some(1u32),
                local: Transform::default(),
                children: vec![],
            }],
        )]),
        instances: vec![],
    })?;
    let root = world.spawn_at("lamp_0", "lamp", Transform::default())?;
    let mut owner = root;
    for i in 1..10_000 {
        let child = world.duplicate(root, &format!("lamp_{i}"))?;
        world.set_owner(child, Some(owner))?;
        owner = child;
    }
    assert!(world.set_owner(root, Some(owner)).is_err());
    let spawn = start.elapsed();
    let now = Instant::now();
    world.queue_free(root);
    world.restore(world.snapshot())?;
    let restored = now.elapsed();
    let last = world.id(world.handle("lamp_9999").unwrap()).unwrap();
    let now = Instant::now();
    let removed = world.flush_free();
    assert_eq!(removed.len(), 10_000);
    assert_eq!(removed[0], last);
    assert_eq!(world.iter().count(), 0);
    println!(
        "10,000 lamps   spawn {spawn:?}   snapshot and restore {restored:?}   flush {:?}",
        now.elapsed()
    );
    Ok(())
}
