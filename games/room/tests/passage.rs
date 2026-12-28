//! Two-way traffic through the authored courtyard entrance.
use glam::Vec2;
use gw_room::{DOOR, Layout};
use gw_scene::navigation::{
    Navigator,
    passage::{Direction::*, Passage, Step},
};

#[test]
fn two_way_courtyard_traffic_waits_for_the_entire_leaf() {
    let layout = Layout::default();
    let door = &layout.partitions[0];
    let [left, right] = door.sides();
    let step = |lane: &mut Passage<u8>, angle: u16| {
        let nav = Navigator {
            obstacles: &[left, right, door.leaf(angle)],
            radius: 0.21,
            spacing: 0.2,
            range: 6.,
            max_expansions: 200,
        };
        lane.advance(true, 0.25, |a, b| nav.clear(a, b, &|_| true))
            .unwrap()
    };
    let mut lane = Passage::new(vec![Vec2::Y, -Vec2::Y], 12).unwrap();
    for i in 0..12 {
        lane.request(i, if i % 2 == 0 { Forward } else { Reverse });
    }
    for angle in [0, 10, 20, 30] {
        assert_eq!(step(&mut lane, angle), Step::Waiting(0));
        assert_eq!(lane.occupied(), None);
    }
    let mut exited = vec![];
    for _ in 0..96 {
        match step(&mut lane, DOOR.limit_deg) {
            Step::Moving(id, _) => assert_eq!(lane.occupied(), Some(id)),
            Step::Exited(id, p) => {
                assert_eq!(p, if id % 2 == 0 { -Vec2::Y } else { Vec2::Y });
                exited.push(id)
            }
            failure => panic!("{failure:?}"),
        }
    }
    assert_eq!(exited, (0..12).collect::<Vec<_>>());
}
