//! Changes that should save time without changing the picture. Each has a
//! switch of its own, so one run can say what each of them is worth.
//!
//! GW_FAST_OFF=name,name leaves out changes that are on by default ("all"
//! leaves out every one). GW_FAST_ON=name,name adds the ones that still have
//! to prove themselves. Both are read once, when the first scene is built.
use std::sync::OnceLock;

/// Name, and whether it is on by default.
const CHANGES: [(&str, bool); 17] = [
    // Light, fill and haze of rule-grown plants at the corners of a blade.
    ("plant-light", true),
    // Plants nearest the eye first, so they hide the ones behind.
    ("plant-order", true),
    // A depth step for plants, so only the blades that are seen are lit. It
    // sends every blade twice, so it is off until a measurement speaks for it.
    ("plant-depth", false),
    // A small program for ground that is plain land under open sky.
    ("open-land", true),
    // Two ground materials meet over a narrower band away from the eye. It
    // changes the picture a little, so it is off until it has been looked at.
    ("ground-blend", false),
    // Many equal models of few triangles go in one draw, not one draw each.
    ("batches", true),
    // Models wholly behind a solid wall are not sent. Off until models bring
    // the boxes for it and a place has been looked at with them.
    ("walls", false),
    // Walk the openings in a packaged block level before placing models.
    ("rooms", true),
    // A smaller program for models whose surface has nothing rare.
    ("lean-models", true),
    // Rigid models share equal corners in place of loose triangles.
    ("corners", true),
    // A lamp past the fine grid of lamps is weighed only where it stands.
    ("lamp-grid", true),
    // Two vectors per ordinary point, and reuse stationary lamps in all three grids.
    ("lamp-points", true),
    // What `lean-models` and `corners` need is made without a wait: the small
    // programs while the game already runs, the corners on other threads while
    // the models before them are uploaded. Without it both are waited for.
    ("background", true),
    // Coarser versions made for models that bring none, chosen by the pixels a
    // triangle covers. They change the picture, so they are off until they have
    // been looked at. Without them a heavy model has one version, below 48 pixels.
    ("versions", false),
    // The simple lighting shows rings and circles on the ground, as flat bands.
    // Without it that lighting has no marks on the ground at all.
    ("flat-rings", true),
    // Things that stand a few times each and never move lie in common buffers by material.
    ("join", true),
    // Plain model surfaces in a closed room are drawn without the code for sun and weather.
    ("closed-room", true),
];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Switches([bool; CHANGES.len()]);

impl Switches {
    fn parse(off: &str, on: &str) -> Self {
        let mut state = CHANGES.map(|(_, default)| default);
        for (list, value, variable) in [(off, false, "GW_FAST_OFF"), (on, true, "GW_FAST_ON")] {
            for name in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if name == "all" {
                    state.fill(value);
                } else if let Some(i) = CHANGES.iter().position(|c| c.0 == name) {
                    state[i] = value;
                } else {
                    eprintln!("{variable} ignoring unknown change {name:?}");
                }
            }
        }
        Self(state)
    }

    fn has(&self, name: &str) -> bool {
        self.0[CHANGES.iter().position(|c| c.0 == name).expect("unknown change")]
    }
}

pub(crate) fn on(name: &str) -> bool {
    static STATE: OnceLock<Switches> = OnceLock::new();
    STATE.get_or_init(|| {
        let read = |name| std::env::var(name).unwrap_or_default();
        Switches::parse(&read("GW_FAST_OFF"), &read("GW_FAST_ON"))
    }).has(name)
}

/// Turns on what is written as a constant in the landscape's source.
pub(crate) fn specialize(mut source: String) -> String {
    if on("ground-blend") {
        source = source.replace("const narrow_blend = false;", "const narrow_blend = true;");
    }
    if on("lamp-points") {
        source = source.replace("const short_points = false;", "const short_points = true;");
    }
    source
}

#[test]
fn switches_name_one_change_each() {
    let usual = Switches::parse("", "");
    for (i, &(name, default)) in CHANGES.iter().enumerate() {
        assert_eq!(usual.has(name), default);
        let without = Switches::parse(name, "");
        let with = Switches::parse("all", name);
        assert!(!without.has(name) && with.has(name));
        for (j, &(other, default)) in CHANGES.iter().enumerate() {
            if i != j {
                assert_eq!(without.has(other), default);
                assert!(!with.has(other));
            }
        }
    }
    assert_eq!(Switches::parse(" , nonsense", ""), usual);
}

#[test]
fn four_changes_are_on_by_themselves_and_go_off_by_name() {
    let four = ["batches", "lean-models", "corners", "lamp-grid"];
    let usual = Switches::parse("", "");
    let (off, on) = (Switches::parse(&four.join(","), ""), Switches::parse("", &four.join(",")));
    for (name, _) in CHANGES {
        if four.contains(&name) {
            assert!(usual.has(name) && !off.has(name) && on.has(name), "{name}");
        } else {
            assert!(off.has(name) == usual.has(name) && on.has(name) == usual.has(name), "{name}");
        }
    }
    assert!(usual.has("background") && usual.has("open-land") && usual.has("flat-rings") && !usual.has("versions"));
}
