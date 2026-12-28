//! Game-owned preferences shared by menus, HUD and world presentation.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub contrast: bool,
    pub reduced_motion: bool,
}

#[test]
fn old_profiles_default_to_full_motion() {
    let p: Preferences = serde_json::from_str(r#"{"contrast":true}"#).unwrap();
    assert!(p.contrast && !p.reduced_motion);
    assert_eq!(
        p,
        serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap()
    );
}

/// Pair every colour cue with a persistent shape. RGB values are sRGB.
pub fn cue(index: usize, contrast: bool) -> (&'static str, [u8; 3]) {
    let (symbol, rgb) = [
        ("●", [86, 180, 233]),
        ("▲", [230, 159, 0]),
        ("■", [0, 158, 115]),
        ("◆", [204, 121, 167]),
    ][index % 4];
    (symbol, if contrast { [255; 3] } else { rgb })
}
