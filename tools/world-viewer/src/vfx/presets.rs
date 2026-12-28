//! Built-in recipes. Keep the compact source available for editing and offline tooling.
use super::*;

#[derive(Debug, Serialize)]
pub struct Preset {
    pub name: &'static str,
    pub group: &'static str,
    pub description: &'static str,
    pub preview_time: f32,
    #[serde(skip)]
    pub json: &'static str,
}
macro_rules! library {
    ($(($name:literal,$group:literal,$desc:literal,$time:literal)),+ $(,)?) => {
        pub const PRESETS:&[Preset]=&[$(Preset{name:$name,group:$group,description:$desc,
            preview_time:$time,json:include_str!(concat!($name,".json"))}),+];
    };
}
library!(
    (
        "eruption",
        "Impact",
        "Molten fragments, rising smoke and a cooling scar",
        0.84
    ),
    (
        "storm",
        "Spell",
        "Forked lightning from source to target",
        0.57
    ),
    (
        "ward",
        "Spell",
        "Rotating protective seal in gold and jade",
        1.15
    ),
    (
        "ember",
        "Spell",
        "Travelling fire with a trailing plume",
        0.65
    ),
    (
        "heal",
        "Spell",
        "Rising golden stars and a restorative pulse",
        0.83
    ),
    ("nova", "Spell", "Radial ice burst and lingering rime", 0.46),
    (
        "venom",
        "Spell",
        "Bubbling toxic cloud over a caustic pool",
        1.1
    ),
    (
        "shatter",
        "Impact",
        "Flying stone chips and a fractured surface",
        0.41
    ),
    (
        "sparks",
        "Impact",
        "Hot metal sparks with short bouncing trails",
        0.29
    ),
    (
        "campfire",
        "Environment",
        "Flickering coals, drifting smoke and embers",
        1.48
    ),
    ("gust", "Environment", "Windblown dust and grit", 1.2),
    (
        "cinders",
        "Environment",
        "Drifting field of fire motes",
        1.3
    ),
    ("scorch", "Decal", "Charred blast mark", 0.5),
    ("fracture", "Decal", "Branching impact cracks", 0.5),
    ("frost", "Decal", "Crystalline ice bloom", 0.5),
    ("tracks", "Decal", "A pair of muddy boot prints", 0.5),
    ("splash", "Decal", "Spattered dark stain", 0.5),
    ("corrosion", "Decal", "Caustic residue", 0.5),
    ("ripple", "Decal", "Concentric water marks", 0.5),
    ("target", "Decal", "Timed warning perimeter", 0.5),
    ("runes", "Decal", "Persistent arcane seal", 0.5),
    ("arrow", "Decal", "Persistent direction marker", 0.5),
    ("molten_cracks", "Decal", "Recessed fissures radiating amber light", 0.5),
    ("gilt_seal", "Decal", "Raised gold inlay with a polished finish", 0.5),
    ("wet_tracks", "Decal", "Shallow glossy boot prints", 0.5),
    ("rime", "Decal", "Raised crystalline frost with a cool glint", 0.5),
    (
        "sunwell",
        "Ritual",
        "A bright sun suspended above a golden well",
        0.94
    ),
    (
        "gate",
        "Ritual",
        "Two counterrotating spirals around a portal",
        0.94
    ),
    (
        "thorns",
        "Ritual",
        "Green barbs spring from a broken ground seal",
        0.94
    ),
    (
        "soul_cage",
        "Ritual",
        "A tightening ring traps a violet soul",
        0.94
    ),
    (
        "tide_call",
        "Ritual",
        "Blue spray curls over a widening ripple",
        0.94
    ),
    (
        "phoenix",
        "Ritual",
        "A hot spiral lifts a bright core from ashes",
        0.94
    ),
    (
        "north_star",
        "Ritual",
        "Cold points of light guide a traveller",
        0.94
    ),
    (
        "briar_sleep",
        "Ritual",
        "Rose motes settle into a velvet ring",
        0.94
    ),
    (
        "banish",
        "Ritual",
        "A blinding pulse drives dark residue outwards",
        0.94
    ),
    (
        "time_lock",
        "Ritual",
        "A clock face held in suspended sparks",
        0.94
    ),
    (
        "comet",
        "Flight",
        "A descending ice head with a long tail",
        0.748
    ),
    (
        "firefly",
        "Flight",
        "An erratic golden courier shedding sparkles",
        1.0
    ),
    ("wisp", "Flight", "Drifting blue spirit leaving haze", 1.258),
    (
        "meteor",
        "Flight",
        "Heavy fireball with a falling ember trail",
        0.626
    ),
    (
        "heartseed",
        "Flight",
        "Blooming seed with a spiral of pollen",
        0.864
    ),
    ("sunshot", "Flight", "Bright fast sun flare", 0.34),
    ("shadow_step", "Flight", "A low veil of violet smoke", 0.598),
    (
        "bubble",
        "Flight",
        "Floating shell with a trail of tiny rings",
        1.19
    ),
    (
        "soul_return",
        "Flight",
        "A pale bead pulled along a low arc",
        0.721
    ),
    (
        "firebrand",
        "Flight",
        "Spinning brand scattering hot coals",
        0.53
    ),
    (
        "gravel",
        "Impact",
        "Loose stone spray and a dark dent",
        0.34
    ),
    (
        "slate",
        "Impact",
        "A broken slab throwing wide sharp chips",
        0.34
    ),
    (
        "crystal",
        "Impact",
        "Glowing shards over a frost star",
        0.34
    ),
    (
        "clay",
        "Impact",
        "Terracotta fragments disappear in ochre dust",
        0.34
    ),
    (
        "hailstones",
        "Impact",
        "Scattered hailstones bounce off ice",
        0.34
    ),
    (
        "coal",
        "Impact",
        "Charcoal fragments release a warm puff",
        0.34
    ),
    (
        "masonry",
        "Impact",
        "Large stone blocks settle into rubble",
        0.34
    ),
    (
        "geode",
        "Impact",
        "Amethyst fragments split out of a cracked rock",
        0.34
    ),
    (
        "brass",
        "Impact",
        "Glinting flecks fan out in a wide circle",
        0.34
    ),
    (
        "bark",
        "Impact",
        "Dry chips scatter through wood dust",
        0.34
    ),
    (
        "chimney",
        "Volume",
        "Soft drifting smoke from a chimney",
        0.81
    ),
    (
        "dust_devil",
        "Volume",
        "A narrow twisting column of ochre grit",
        0.81
    ),
    (
        "ground_fog",
        "Volume",
        "Low cool fog creeping over stone",
        0.81
    ),
    ("steam", "Volume", "A hot white vent plume", 0.81),
    ("smoke", "Volume", "Smoke", 1.5),
    ("miasma", "Volume", "A crawling luminous green vapour", 0.81),
    (
        "rift",
        "Volume",
        "Distorted violet light suspended in air",
        0.81
    ),
    ("oil_flare", "Volume", "A brief low flare of burning oil", 0.26),
    ("fire_column", "Volume", "Tall swirling wall of flame", 0.81),
    (
        "blizzard",
        "Volume",
        "Cold mist caught in a strong crosswind",
        0.81
    ),
    (
        "incense",
        "Volume",
        "Thin aromatic wisps curling upwards",
        0.81
    ),
    (
        "sandstorm",
        "Volume",
        "Copper dust rolls along the ground",
        0.81
    ),
    (
        "waystone",
        "Decal",
        "An arrow set in a standing circle",
        0.76
    ),
    (
        "lava_crust",
        "Decal",
        "Cooling char above hot fissures",
        0.76
    ),
    (
        "ice_step",
        "Decal",
        "Dark boot marks in frosted stone",
        0.76
    ),
    (
        "trailhead",
        "Decal",
        "Footprints leading into an arrowhead",
        0.76
    ),
    ("frozen_pool", "Decal", "Cracks spreading beneath ice", 0.76),
    ("moss", "Decal", "Moss spreading into a rock seam", 0.76),
    (
        "ritual_stain",
        "Decal",
        "Spilled pigment over a faded seal",
        0.76
    ),
    (
        "broken_ward",
        "Decal",
        "A damaged seal with a bright split",
        0.76
    ),
    (
        "safe_zone",
        "Decal",
        "A teal ring enclosing a smaller seal",
        0.76
    ),
    (
        "impact_site",
        "Decal",
        "Burnt earth under a warning circle",
        0.76
    ),
    (
        "compass",
        "Decal",
        "Crossed arrows marking an intersection",
        0.76
    ),
    (
        "sinkhole",
        "Decal",
        "Deep fractures around a dark centre",
        0.76
    ),
    (
        "algae",
        "Decal",
        "A vivid green film around a still pool",
        0.76
    ),
    (
        "ink",
        "Decal",
        "A dark splash surrounded by fine speckles",
        0.76
    ),
    (
        "cold_brand",
        "Decal",
        "A blue rune frozen into scorched ground",
        0.76
    ),
    ("mud_step", "Decal", "Wet footsteps in a puddle", 0.76),
    (
        "sun_dial",
        "Decal",
        "Warm inscriptions around a single pointer",
        0.76
    ),
    (
        "tidemark",
        "Decal",
        "Overlapping concentric tide lines",
        0.76
    ),
    (
        "fault_line",
        "Decal",
        "Branching cracks from a sliding plate",
        0.76
    ),
    (
        "arrival",
        "Decal",
        "A bright circle appearing over a rune",
        0.76
    ),
    (
        "snowfall",
        "Environment",
        "Slow thick flakes in still air",
        1.25
    ),
    (
        "pollen",
        "Environment",
        "A soft cloud of airborne dust",
        1.25
    ),
    (
        "fireflies",
        "Environment",
        "Isolated golden flecks over grass",
        1.25
    ),
    (
        "ashfall",
        "Environment",
        "Warm grey ash drifts downwind",
        1.25
    ),
    (
        "stardust",
        "Environment",
        "Fine pinpoints slowly turning overhead",
        1.25
    ),
    (
        "updraft",
        "Environment",
        "Streaks of bright pollen drawn skyward",
        1.25
    ),
    (
        "cave_dust",
        "Environment",
        "Glittering dust in a narrow air current",
        1.25
    ),
    (
        "sea_spray",
        "Environment",
        "A windblown drift of cool droplets",
        1.25
    ),
    (
        "embershower",
        "Environment",
        "A spiral of hot coals falling to earth",
        1.25
    ),
    ("spores", "Environment", "Suspended luminous spores", 1.25),
    (
        "level_up",
        "Cue",
        "Three ascending gold pulses and a crown",
        0.55
    ),
    ("dispel", "Cue", "A violet veil unravels outward", 0.55),
    (
        "haste",
        "Cue",
        "A burst of forward motion over an arrow",
        0.55
    ),
    ("slow", "Cue", "A circle of stars sinks to the floor", 0.55),
    (
        "barrier_break",
        "Cue",
        "Falling shards from a ring of protection",
        0.55
    ),
    (
        "revive",
        "Cue",
        "Green stars rise through a warm pulse",
        0.55
    ),
    (
        "blink",
        "Cue",
        "A tight implosion followed by afterimages",
        0.55
    ),
    ("discovery", "Cue", "A tall glint above a small halo", 0.55),
    (
        "drain",
        "Cue",
        "Violet tendrils collapse towards a point",
        0.55
    ),
    (
        "overload",
        "Cue",
        "Blue arcs and hot sparks surge outwards",
        0.55
    ),
);
impl Preset {
    pub fn find(name: &str) -> Option<&'static Self> {
        PRESETS.iter().find(|p| p.name == name)
    }
}
impl Effect {
    /// Compile once at load time and reuse across casts.
    pub fn preset(name: &str) -> anyhow::Result<Self> {
        let p = Preset::find(name).ok_or_else(|| anyhow::anyhow!("unknown VFX preset {name:?}"))?;
        Self::parse(p.json)
    }
    /// Make an independently validated variant. Layer indices are zero-based.
    pub fn tuned(&self, edit: impl FnOnce(&mut Recipe, &mut Advanced)) -> anyhow::Result<Self> {
        let (mut r, mut a) = ((*self.0).clone(), (*self.1).clone());
        edit(&mut r, &mut a);
        Self::validated(r, a, |id, kind| {
            self.1
                .decals
                .iter()
                .flat_map(Decal::textures)
                .any(|entry| entry == (id, kind))
        })
    }
    pub fn parts(&self) -> (&Recipe, &Advanced) {
        (&self.0, &self.1)
    }
    pub fn to_json(&self) -> anyhow::Result<String> {
        #[derive(Serialize)]
        struct File<'a> {
            #[serde(flatten)]
            recipe: &'a Recipe,
            advanced: &'a Advanced,
        }
        Ok(serde_json::to_string_pretty(&File {
            recipe: &self.0,
            advanced: &self.1,
        })?)
    }
}
