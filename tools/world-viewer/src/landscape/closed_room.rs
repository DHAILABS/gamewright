//! The program of a model's surface covers the sun and its shadow filters, the
//! sky's light, weather, probes, panel lights, broken repeats and relief. In a
//! closed room none of it can apply, but a graphics card sets aside registers
//! for all of it and works on fewer pixels at once. This is the same source
//! with `closed_room` set, for plain surfaces in such a room.
use super::*;

const SWITCH: &str = "const closed_room = false;";

/// The same programs for a closed room. None if the source lacks the switch,
/// as an older GW_SHADER_DIR does.
pub(super) fn source(general: &str) -> Option<String> {
    general.contains(SWITCH).then(|| general.replace(SWITCH, "const closed_room = true;"))
}

/// Whether everything the programs leave out is off in this frame. What a single
/// surface asks for is in `Surface::suits_closed_room`. One line per test in the WGSL.
pub(super) fn applies(u: &[f32]) -> bool {
    let lights = &u[LIGHTS_AT..PALETTE_AT];
    let panels = lights[4..].chunks_exact(12).take(lights[0] as usize).any(|l| l[11] < -2.5);
    u[71] >= 0.5                            // a room
        && u[75] == 0.                      // no share of the sun in it
        && u[COVER_AT + 4] == 0.            // all of the scene, not one house in it
        && !panels
        && u[ROCK_AT + 3] == 0.             // no cliff skin and no open ground
        && u[SURFACE_AT..SURFACE_AT + 3] == [0.; 3] // rain, frost, wear
        && u[SURFACE_AT + 6..SURFACE_AT + 8] == [0.; 2] // light from probes
        && u[SKY_AT + 8] == 0.              // puddles
        && u[BANKS_AT + 3] <= 0.            // drifting fog
}
