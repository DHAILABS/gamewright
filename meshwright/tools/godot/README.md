# meshwright Godot 4 Integration

This folder ships two drop-in Godot 4 files matching meshwright's built-in preview studio and toon style:

- **`meshwright_studio.tres`** — Godot 4 `Environment` resource approximating meshwright's neutral studio lighting and ACES filmic tone curve (add one warm key `DirectionalLight3D` pointing along `(-0.480, -0.720, -0.501)` to match key highlights and shadows).
- **`meshwright_toon.gd`** — `GLTFDocumentExtension` (`MeshwrightToonExtension`) that maps meshwright's versioned `extras.meshwright.toon` material metadata onto Godot's `StandardMaterial3D`.

## Installing `meshwright_toon.gd` in a Godot 4 project

1. Copy `meshwright_toon.gd` into your project (for example `res://addons/meshwright/meshwright_toon.gd`).
2. **For runtime `.glb` loading**, register the extension once before calling `GLTFDocument.append_from_file(...)`:

```gdscript
var toon_ext := MeshwrightToonExtension.new()
GLTFDocument.register_gltf_document_extension(toon_ext, true)
```

3. **For automatic Editor `.glb` imports**, add a tiny `@tool` `EditorPlugin` (e.g. `res://addons/meshwright/plugin.gd`) and enable it in **Project Settings → Plugins**:

```gdscript
@tool
extends EditorPlugin

var _toon_ext: MeshwrightToonExtension

func _enter_tree() -> void:
	_toon_ext = MeshwrightToonExtension.new()
	GLTFDocument.register_gltf_document_extension(_toon_ext, true)

func _exit_tree() -> void:
	if _toon_ext:
		GLTFDocument.unregister_gltf_document_extension(_toon_ext)
		_toon_ext = null
```

## Contract (`extras.meshwright.toon`, version `1`)

Each material in a `style="toon"` `.glb` exports standard glTF PBR (`roughnessFactor: 1.0`, `metallicFactor: 0.0` except bare metals) plus:

```json
"extras": {
  "meshwright": {
    "toon": {
      "version": 1,
      "bands": 3,
      "shadow_color": "#3a4a6a",
      "shadow_amount": 0.35,
      "rim": 0.3,
      "metal": false,
      "outline": false
    }
  }
}
```

- **Surface materials (`outline: false`):** mapped to `DIFFUSE_TOON`, `SPECULAR_TOON`, `CULL_BACK`, `rim`, and shadow hemisphere tinting via `backlight`. Bare metals (`metal: true`) use `metallic = 0.20`, `metallic_specular = 0.90`, and `roughness = 0.16` so cel base colours stay bright without an HDRI sky while still showing a hard specular dot. The raw dictionary is also stored on `mat.get_meta("meshwright_toon")`.
- **Outline hulls (`outline: true`):** exported as inverted-hull geometry with `KHR_materials_unlit`; mapped to `SHADING_MODE_UNSHADED` and `CULL_BACK` with shadows disabled.
- **Glow (`emissiveFactor` + `KHR_materials_emissive_strength`):** imported natively by Godot's `GLTFDocument` onto `emission_enabled`, `emission`, and `emission_energy_multiplier`. Enable `Environment.glow_enabled = true` (with `glow_hdr_threshold` around `1.15`) to bloom glowing parts.
- **Lighting tip:** Godot 4's `DIFFUSE_TOON` does not divide diffuse irradiance by `π`, so a key `DirectionalLight3D` energy around `0.33` (with `ambient_light_energy` around `0.40`) matches meshwright's toon renders closely without blowing out bright albedo colours.
- **Without the extension:** every asset still loads cleanly with flat colours, correct back-face-culled unlit outlines, and emissive glow—only the cel-shading ramp and rim/shadow tint fall back to standard matte PBR.
