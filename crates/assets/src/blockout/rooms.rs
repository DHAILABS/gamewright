//! Axis-aligned room and join boxes computed from a plan's top-level `place`
//! steps, shared by reachability checks, tours, notes and editors.
use super::{Collider, Plan, Step};
use std::collections::BTreeMap;

/// One top-level placed part of a plan, measured as built alone.
#[derive(Debug, Clone, PartialEq)]
pub struct RoomBox {
    /// Part id from the top-level `place` step.
    pub id: String,
    /// True when the part carries a `room` marker; false for joins.
    pub room: bool,
    /// Footprint `[x, z]` minimum in world metres (from boxes below wall tops).
    pub min: [f32; 2],
    /// Footprint `[x, z]` maximum in world metres (from boxes below wall tops).
    pub max: [f32; 2],
    /// Lowest Y of the part's boxes in world metres.
    pub low: f32,
    /// Highest Y of the part's boxes in world metres.
    pub high: f32,
    /// Whether the part has solid boxes below its wall tops (`high - 0.75`).
    /// False for floor-only doorway slabs that carry no walls of their own.
    pub has_walls: bool,
    /// Positions of every marker placed by this part, in world metres.
    pub markers: Vec<[f32; 3]>,
    /// Position of the part's `room` marker, if any, in world metres.
    pub room_marker: Option<[f32; 3]>,
    /// Top rectangles `[x0, z0, x1, z1, y]` in world metres of the part's own
    /// solid boxes as built alone.
    pub tops: Vec<[f32; 5]>,
    /// The part's own solid boxes as built alone, in world metres.
    pub solids: Vec<Collider>,
}

impl RoomBox {
    /// Whether `p` (`[x, y, z]` in world metres) lies inside this part's
    /// footprint and vertical span (below wall tops when the part has walls).
    pub fn holds_point(&self, p: [f32; 3]) -> bool {
        let top = if self.has_walls {
            self.high - 0.75
        } else {
            self.high + 2.5
        };
        p[0] >= self.min[0]
            && p[0] <= self.max[0]
            && p[2] >= self.min[1]
            && p[2] <= self.max[1]
            && p[1] >= self.low - 0.6
            && p[1] < top
    }

    /// Whether `feet` (`[x, y, z]` in world metres) stands on one of this
    /// part's own solid tops: within 0.35 m above (or 0.05 m below) a top and
    /// inside its rectangle, with the point 0.1 m above `feet` not inside any
    /// of this part's own boxes.
    pub fn stands_on(&self, feet: [f32; 3]) -> bool {
        let on_top = self.tops.iter().any(|t| {
            feet[0] >= t[0]
                && feet[0] <= t[2]
                && feet[2] >= t[1]
                && feet[2] <= t[3]
                && feet[1] >= t[4] - 0.05
                && feet[1] <= t[4] + 0.35
        });
        if !on_top {
            return false;
        }
        let probe = [feet[0], feet[1] + 0.1, feet[2]];
        !self.solids.iter().any(|b| {
            probe[0] > b.min[0]
                && probe[0] < b.max[0]
                && probe[1] > b.min[1]
                && probe[1] < b.max[1]
                && probe[2] > b.min[2]
                && probe[2] < b.max[2]
        })
    }

    /// Footprint area in square metres.
    pub fn area(&self) -> f32 {
        ((self.max[0] - self.min[0]).max(0.)) * ((self.max[1] - self.min[1]).max(0.))
    }

    /// Bounding volume in cubic metres, used to prefer smaller boxes on ties.
    pub fn volume(&self) -> f32 {
        self.area() * (self.high - self.low).max(0.01)
    }

    /// Centre of the part's 3D box in world metres.
    pub fn centre(&self) -> [f32; 3] {
        [
            (self.min[0] + self.max[0]) * 0.5,
            (self.low + self.high) * 0.5,
            (self.min[1] + self.max[1]) * 0.5,
        ]
    }
}

/// Build one `RoomBox` for each top-level `place` step in `plan` that produces
/// at least one solid box.
pub fn rooms(plan: &Plan) -> Vec<RoomBox> {
    if plan.validate_common(false).is_err() {
        return vec![];
    }
    let slots: BTreeMap<&str, u16> = plan
        .palette
        .keys()
        .enumerate()
        .map(|(i, k)| (k.as_str(), i as u16))
        .collect();
    let mut found = vec![];
    for step in &plan.steps {
        let Step::Place { part, .. } = step else {
            continue;
        };
        let Ok((solids, markers)) = plan.build_step_solids(step, &slots) else {
            continue;
        };
        if solids.is_empty() {
            continue;
        }
        let high = solids.iter().map(|b| b.max[1]).fold(f32::MIN, f32::max);
        let low = solids.iter().map(|b| b.min[1]).fold(f32::MAX, f32::min);
        let floor: Vec<_> = solids.iter().filter(|b| b.max[1] < high - 0.75).collect();
        let has_walls = !floor.is_empty();
        let footprint: Vec<_> = if has_walls {
            floor
        } else {
            solids.iter().collect()
        };
        let min = footprint.iter().fold([f32::MAX; 2], |a, b| {
            [a[0].min(b.min[0]), a[1].min(b.min[2])]
        });
        let max = footprint.iter().fold([f32::MIN; 2], |a, b| {
            [a[0].max(b.max[0]), a[1].max(b.max[2])]
        });
        let room_marker = markers
            .iter()
            .find(|m| m.kind == "room")
            .map(|m| m.position);
        let tops = solids
            .iter()
            .map(|b| [b.min[0], b.min[2], b.max[0], b.max[2], b.max[1]])
            .collect();
        found.push(RoomBox {
            id: part.clone(),
            room: room_marker.is_some(),
            min,
            max,
            low,
            high,
            has_walls,
            markers: markers.iter().map(|m| m.position).collect(),
            room_marker,
            tops,
            solids,
        });
    }
    found
}

/// The smallest box holding `p`, preferring rooms (`room == true`) before joins.
pub fn rooms_at(rooms: &[RoomBox], p: [f32; 3]) -> Option<&RoomBox> {
    rooms.iter().filter(|r| r.holds_point(p)).min_by(|a, b| {
        b.room
            .cmp(&a.room)
            .then_with(|| a.volume().total_cmp(&b.volume()))
    })
}

/// The part whose own floor `feet` stands on, preferring rooms (`room == true`)
/// over joins and then the smaller footprint area.
pub fn standing_on(rooms: &[RoomBox], feet: [f32; 3]) -> Option<&RoomBox> {
    rooms.iter().filter(|r| r.stands_on(feet)).min_by(|a, b| {
        b.room
            .cmp(&a.room)
            .then_with(|| a.area().total_cmp(&b.area()))
            .then_with(|| a.volume().total_cmp(&b.volume()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rooms_and_rooms_at_prefer_rooms_and_smallest_box() {
        let plan: Plan = serde_json::from_str(
            r#"{
              "version": 1, "unit": 0.5,
              "palette": {"stone": [0.4, 0.4, 0.4]},
              "parts": {
                "R01": [
                  {"op": "add", "min": [0, -1, 0], "max": [20, 0, 20], "paint": "stone"},
                  {"op": "add", "min": [0, 0, 0], "max": [20, 8, 1], "paint": "stone"},
                  {"op": "mark", "kind": "room", "at": [10, 0, 10]}
                ],
                "Alcove": [
                  {"op": "add", "min": [2, -1, 2], "max": [6, 0, 6], "paint": "stone"},
                  {"op": "add", "min": [2, 0, 2], "max": [6, 6, 3], "paint": "stone"},
                  {"op": "mark", "kind": "room", "at": [4, 0, 4]}
                ],
                "J01": [
                  {"op": "add", "min": [18, -1, 8], "max": [24, 0, 12], "paint": "stone"}
                ]
              },
              "steps": [
                {"op": "place", "part": "R01", "at": [0, 0, 0]},
                {"op": "place", "part": "Alcove", "at": [0, 0, 0]},
                {"op": "place", "part": "J01", "at": [0, 0, 0]}
              ]
            }"#,
        )
        .unwrap();
        let boxes = rooms(&plan);
        assert_eq!(boxes.len(), 3);
        // Inside Alcove (which overlaps R01): smaller room wins.
        assert_eq!(rooms_at(&boxes, [2.0, 0.0, 2.0]).unwrap().id, "Alcove");
        // Overlap between R01 (room) and J01 (join): room wins.
        assert_eq!(rooms_at(&boxes, [9.5, 0.0, 5.0]).unwrap().id, "R01");
        // Inside J01 outside R01 (floor-only join): J01 holds both floor and eye.
        assert_eq!(rooms_at(&boxes, [11.0, 0.0, 5.0]).unwrap().id, "J01");
        assert_eq!(rooms_at(&boxes, [11.0, 1.65, 5.0]).unwrap().id, "J01");
        // On top of R01's wall (y = 4.0): not held.
        assert!(rooms_at(&boxes, [5.0, 4.0, 5.0]).is_none());

        // Fast rooms() matches plan.alone(step).build() boxes & markers.
        for (box_, step) in boxes.iter().zip(&plan.steps) {
            let level = plan.alone(step).build().unwrap();
            assert_eq!(box_.solids, level.solids);
            assert_eq!(
                box_.markers,
                level.markers.iter().map(|m| m.position).collect::<Vec<_>>()
            );
        }

        // stands_on checks own top + not inside own wall box.
        let r01 = &boxes[0];
        assert!(r01.stands_on([5.0, 0.0, 5.0]));
        assert!(r01.stands_on([5.0, 0.34, 5.0]));
        assert!(r01.stands_on([5.0, -0.04, 5.0]));
        assert!(!r01.stands_on([5.0, 0.4, 5.0]));
        assert!(!r01.stands_on([5.0, -0.1, 5.0]));
        // Inside R01's north wall (z in 0..0.5, y in 0..4): 0.1 m above feet is inside wall.
        assert!(!r01.stands_on([5.0, 0.0, 0.25]));
        // standing_on prefers rooms over joins and smaller area.
        assert_eq!(standing_on(&boxes, [2.0, 0.0, 2.0]).unwrap().id, "Alcove");
        assert_eq!(standing_on(&boxes, [9.5, 0.0, 5.0]).unwrap().id, "R01");
        assert_eq!(standing_on(&boxes, [11.0, 0.0, 5.0]).unwrap().id, "J01");
    }
}
