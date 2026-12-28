//! The ground's program covers rooms, panel lights, decals, water, cliff skins,
//! rain and frost, the overhead map and an older moor. All of it is compiled into one shader, and
//! on a Radeon 680M that takes 168 registers and 174 KB of code, so few pixels
//! are in flight at once. Most ground on screen needs none of it. This is the
//! same source with `open_land` set, for tiles where the rest cannot apply.
use super::*;

const SWITCH: &str = "const open_land = false;";

/// The same program for plain land alone. None if the source lacks the switch,
/// as an older GW_SHADER_DIR does.
pub(super) fn source(general: &str) -> Option<String> {
    general.contains(SWITCH).then(|| general.replace(SWITCH, "const open_land = true;"))
}

/// Whether everything the program leaves out is off in this frame. Water and
/// decals are left to the caller, tile by tile. One line per test in the WGSL.
pub(super) fn applies(u: &[f32]) -> bool {
    let lights = &u[LIGHTS_AT..PALETTE_AT];
    let panels = lights[4..].chunks_exact(12).take(lights[0] as usize).any(|l| l[11] < -2.5);
    u[19] < 0.                              // a camera in the world, not the overhead map
        && u[36] < 0.5                      // the older night
        && u[38] < 0.5                      // overhead haze
        && u[47] >= 0.                      // the older moor
        && u[71] < 0.5                      // a room
        && !panels
        && u[TILE_TINTS_AT + 3] < 0.        // a zone's metre grid
        && u[SHADOWS_AT + 32] < 0.          // a fixed sun with baked daylight
        && environment::soft_sun(&u[OUTDOOR_AT..])
        && u[OUTDOOR_AT] > 0.               // a zone's own air
        && u[ROCK_AT + 3] <= 0.             // a zone without a cliff skin
        && u[SURFACE_AT..SURFACE_AT + 3] == [0.; 3] // rain, frost, wear
        && u[SURFACE_AT + 6..SURFACE_AT + 8] == [0.; 2] // light from probes
        && u[SKY_AT + 8] == 0.              // puddles
        && u[SURFACE_AT + 4] <= 0.          // mist over water
        && u[BANKS_AT + 3] <= 0.            // drifting fog
}

#[cfg(test)]
impl Landscape {
    /// Leave out the plants' small program, or the ground's. Says whether
    /// there was one.
    pub(crate) fn general_plants(&mut self) -> bool {
        self.full.as_deref_mut().and_then(|f| f.plants.as_mut()).is_some_and(|p| p.general_only())
    }
    pub(crate) fn general_ground(&mut self) -> bool {
        self.full.as_deref_mut().is_some_and(|f| f.zone_land.take().is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain() -> Vec<f32> {
        let mut u = vec![0.; UNIFORMS];
        u[19] = -1.;
        u[TILE_TINTS_AT + 3] = -2.;
        u[SHADOWS_AT + 32] = -1.;
        u[OUTDOOR_AT] = 1.;
        environment::set_soft_sun(&mut u[OUTDOOR_AT..]);
        u
    }

    #[test]
    fn anything_the_program_leaves_out_brings_the_general_one_back() {
        assert!(applies(&plain()));
        for (at, value) in [(19, 1.), (36, 1.), (38, 1.), (47, -1.), (71, 1.), (TILE_TINTS_AT + 3, 1.),
            (SHADOWS_AT + 32, 2.), (OUTDOOR_AT, 0.), (SURFACE_AT + 4, 0.1), (BANKS_AT + 3, 1.),
            (ROCK_AT + 3, 1.), (SURFACE_AT + 1, 0.2), (SURFACE_AT + 6, 0.5), (SKY_AT + 8, 0.3)] {
            let mut u = plain();
            u[at] = value;
            assert!(!applies(&u), "{at}");
        }
        // Lamps are part of the program, panels are not.
        let mut u = plain();
        u[LIGHTS_AT] = 2.;
        assert!(applies(&u));
        u[LIGHTS_AT + 4 + 12 + 11] = -3.;
        assert!(!applies(&u));
        u[LIGHTS_AT] = 1.;
        assert!(applies(&u));
    }

    /// Smaller, valid, and still without a discard.
    #[test]
    fn the_small_program_reads_what_the_general_one_binds() {
        use naga::valid::{Capabilities, ValidationFlags, Validator};
        let w::ShaderSource::Wgsl(general) = shader().source else { unreachable!() };
        let small = source(&general).unwrap();
        let uses = |src: &str| {
            let module = naga::front::wgsl::parse_str(src).unwrap();
            let info = Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&module).unwrap();
            let i = module.entry_points.iter().position(|e| e.name == "fs_zone").unwrap();
            let entry = info.get_entry_point(i);
            assert!(!entry.may_kill);
            let mut bindings: Vec<_> = module.global_variables.iter().filter(|(h, _)| !entry[*h].is_empty())
                .filter_map(|(_, g)| g.binding.as_ref().map(|b| (b.group, b.binding))).collect();
            bindings.sort_unstable();
            bindings
        };
        assert_eq!(uses(&small), uses(&general));
        assert!(source("fn old() {}").is_none());
    }
}
