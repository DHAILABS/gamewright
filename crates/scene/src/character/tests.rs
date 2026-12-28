use super::*;
use social::*;

#[test]
fn planted_soles_ride_a_turntable_and_bad_samples_are_atomic() {
    let mut walk = Stepper::default();
    let mut prior = None;
    for i in 0..121 {
        let t = i as f32 / 60.;
        let support = Root {
            at: Vec3::Z * t,
            yaw: t * 1.2,
        };
        let root = Root {
            at: support.world(Vec3::X),
            yaw: support.yaw,
        };
        let pair = walk
            .step(root, (8, support), 0.9, 1. / 60., |_| Some(0.))
            .unwrap();
        let local = pair.feet.map(|f| support.local(f.at));
        assert_eq!(pair.grounded, [true, true]);
        if let Some(prev) = prior {
            assert!(local[0].distance(prev) < 1e-5);
        }
        prior = Some(local[0]);
        let before = walk.prior.unwrap().at;
        let broken = Root {
            at: root.at + Vec3::Z * 0.01,
            ..root
        };
        assert!(
            walk.step(broken, (8, support), 0.9, 1. / 60., |_| None)
                .is_none()
        );
        assert_eq!(walk.prior.unwrap().at, before);
    }
}
#[test]
fn gait_changes_support_without_dragging_the_previous_lock() {
    let mut step = Stepper::default();
    step.step(
        Root::default(),
        (1, Root::default()),
        0.87,
        1. / 60.,
        |_| Some(0.),
    )
    .unwrap();
    let shifted = Root {
        at: Vec3::X * 0.29,
        yaw: 0.,
    };
    let stride = step
        .step(shifted, (2, Root::default()), 0.87, 1. / 60., |_| Some(0.))
        .unwrap();
    assert!((stride.feet[0].at.x - 0.29 - 0.87 * 0.146).abs() < 1e-5);
}
#[test]
fn unreachable_goal_preserves_length_and_two_hand_grip() {
    for x in [-1., 1.] {
        let elbow = Vec3::new(x * 0.09, -0.35, 0.);
        let target = Vec3::new(0.14 * x, -0.08, 0.37);
        let chain = [Vec3::ZERO, elbow, elbow - Vec3::Y * 0.31];
        let grasp = reach(chain, Vec3::ZERO, target, -Vec3::Y).unwrap();
        assert!(grasp.residual < 1e-5);
        let far = reach(chain, Vec3::ZERO, target * 10., -Vec3::Y).unwrap();
        assert!(far.residual > 2. && (far.tip.distance(far.joint) - 0.31).abs() < 1e-5);
    }
}
#[test]
fn shapes_reject_corrupt_clips_without_touching_last_good_face() {
    let mut out = [Vec3::ZERO; 1];
    assert!(blend_shapes(&[Vec3::X, Vec3::Y], &[0.4, 0.1], &mut out));
    assert!(!blend_shapes(&[Vec3::NAN], &[1.], &mut out));
    assert_eq!(out[0], Vec3::new(0.4, 0.1, 0.));
    assert!(
        articulate(&[0; 8000], 8000)
            .unwrap()
            .iter()
            .all(|m| m.seal == 1. && m.jaw == 0.)
    );
}
#[test]
fn teleport_resets_full_drape_without_flinging_a_pin() {
    let mut d = Drape::default();
    for i in [0., 20., -40.] {
        let anchor = Vec3::X * i;
        assert!(d.advance(&[anchor, anchor - Vec3::Y], 1, 0.1, Vec3::ZERO, &[]));
        assert_eq!(d.points[0], anchor);
        assert!(d.points[1].distance(anchor - Vec3::Y) < 0.001);
    }
}
#[test]
fn handoff_fails_closed_on_cancellation_timeout_and_wrong_actor() {
    let mut p = Prop::default();
    assert!(p.pickup(4, Vec3::ZERO));
    assert!(p.offer(4, 6, 20));
    assert!(!p.take(1, Vec3::ZERO, 10));
    assert!(!p.take(6, Vec3::ZERO, 21));
    p.cancel(6);
    assert!(!p.take(6, Vec3::ZERO, 12));
    assert_eq!(p.owner(), Some(4));
    assert!(p.release(4, Vec3::Y));
    assert!(p.pending().is_none() && p.owner().is_none());
}
#[test]
fn interrupted_line_discards_a_late_choice() {
    let lines = [Line {
        speaker: 0,
        voice: 1,
        duration: 1,
        next: [None, Some(0)],
    }];
    let mut c = Conversation::default();
    c.start(&lines, 0);
    let old = c.generation;
    c.stop();
    c.start(&lines, 0);
    assert_eq!(c.advance(&lines, Some((old, true))), Some(Change::Waiting));
    assert_eq!(
        c.advance(&lines, Some((c.generation, false))),
        Some(Change::Ended)
    );
}
#[test]
fn two_residents_compete_interrupt_and_reclaim() {
    let mut j = Jobs::default();
    for i in [2, 1] {
        j.residents.insert(i, Mind::new(Task::Work(1)));
    }
    j.step(0, |_, _| true);
    assert_eq!(j.holder(1), Some(1));
    let first = j.residents.get_mut(&1).unwrap();
    assert!(first.hear(Vec3::ZERO, Vec3::X, 1, 1, 10.));
    assert!(!first.hear(Vec3::ZERO, Vec3::X, 1, 20, 10.));
    j.step(1, |_, _| true);
    assert_eq!(j.holder(1), Some(2));
    j.step(154, |who, _| who != 2);
    assert_eq!(j.holder(1), Some(1));
}

#[test]
fn speech_releases_to_neutral_even_for_a_truncated_stop() {
    assert!(articulate(&[], 48000).is_none());
    assert!(articulate(&[0], 1).is_none());
    let stop = articulate(&[0], 192000).unwrap();
    assert_eq!(stop[0].seal, 1.);
    assert_eq!(stop.len(), 1);
    let mut interrupted = vec![1600; 480];
    interrupted.extend([0; 1440]);
    let released = articulate(&interrupted, 48000).unwrap();
    assert_eq!(released[released.len() - 2].seal, 1.);
    assert_eq!(released.last().unwrap().seal, 0.);
    let samples: Vec<_> = (0..4800)
        .map(|i| (11000. * (i as f32 * 0.05).sin()) as i16)
        .collect();
    let speech = articulate(&samples, 48000).unwrap();
    assert!(speech.iter().any(|m| m.jaw > 0.4));
    assert_eq!(speech.last().unwrap().jaw, 0.);
}
