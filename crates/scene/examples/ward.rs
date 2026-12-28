//! A timed protective ward triggered through a parent state.
use gw_scene::gameplay::abilities::*;
use std::time::Duration;
fn main() -> Result<(), &'static str> {
    let mut actor = Actor::new("travel/walking", 10)?;
    actor.on("travel", "ward", "travel/guarded")?;
    actor.on("travel", "rest", "camp/sitting")?;
    actor.on("travel/guarded", "rest", "camp/recovering")?;
    actor.teach(
        "ward",
        Ability {
            cost: 3,
            cooldown: Duration::from_secs(1),
            blocked_by: vec![],
            apply: vec![Status {
                name: "shield".into(),
                duration: Duration::from_secs(4),
                max_stacks: 2,
            }],
        },
    )?;
    actor.teach(
        "blink",
        Ability {
            cost: 1,
            cooldown: Duration::ZERO,
            blocked_by: vec!["shield".into()],
            apply: vec![],
        },
    )?;
    let mut log = vec![];
    let ward = Command::Cast("ward".into());
    actor.apply(&ward, |c| log.push(c));
    assert_eq!(actor.state(), "travel/guarded");
    actor.apply(&ward, |c| log.push(c));
    actor.apply(&Command::Cast("blink".into()), |c| log.push(c));
    assert_eq!(actor.resource(), 7);
    for _ in 0..2 {
        actor.advance(Duration::from_secs(1), |c| log.push(c));
        actor.apply(&ward, |c| log.push(c));
    }
    assert_eq!(actor.stacks("shield"), 2);
    actor.apply(&Command::Signal("rest".into()), |c| log.push(c));
    assert_eq!(actor.state(), "camp/recovering");
    actor.advance(Duration::from_secs(4), |c| log.push(c));
    assert_eq!(actor.stacks("shield"), 0);
    assert_eq!(log.last(), Some(&Change::Expired("shield".into())));
    println!("{log:?}");
    Ok(())
}
#[test]
fn parent_transition_stack_limit_cost_and_expiry() {
    main().unwrap()
}
