@tool
class_name MeshwrightToonExtension
extends GLTFDocumentExtension

## GLTFDocumentExtension mapping meshwright's versioned `extras.meshwright.toon`
## material contract to Godot 4's StandardMaterial3D (DIFFUSE_TOON, SPECULAR_TOON,
## rim light, shadow tint via backlight, and unlit back-face-culled outline hulls).

const SUPPORTED_CONTRACT_VERSION := 1


func _import_post(state: GLTFState, _root: Node) -> Error:
	var json_data: Dictionary = state.json
	var gltf_materials: Array = json_data.get("materials", [])
	var materials: Array = state.get_materials()
	var count := mini(gltf_materials.size(), materials.size())

	for i in range(count):
		var raw_mat = gltf_materials[i]
		if not (raw_mat is Dictionary):
			continue
		var extras = (raw_mat as Dictionary).get("extras", null)
		if not (extras is Dictionary):
			continue
		var mw_ext = (extras as Dictionary).get("meshwright", null)
		if not (mw_ext is Dictionary):
			continue
		var toon = (mw_ext as Dictionary).get("toon", null)
		if not (toon is Dictionary):
			continue

		var mat: Variant = materials[i]
		if not (mat is BaseMaterial3D):
			continue
		_apply_toon_contract(mat as BaseMaterial3D, toon as Dictionary)

	return OK


func _apply_toon_contract(mat: BaseMaterial3D, toon: Dictionary) -> void:
	var version := int(toon.get("version", 1))
	if version > SUPPORTED_CONTRACT_VERSION:
		push_warning(
			"MeshwrightToonExtension: material '%s' uses toon contract v%d (extension supports v%d); applying best-effort mapping."
			% [mat.resource_name, version, SUPPORTED_CONTRACT_VERSION]
		)

	# Preserve the full contract dictionary on the material for optional custom shaders.
	mat.set_meta("meshwright_toon", toon.duplicate(true))

	var is_outline := bool(toon.get("outline", false))
	if is_outline:
		mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		mat.cull_mode = BaseMaterial3D.CULL_BACK
		mat.disable_receive_shadows = true
		mat.disable_ambient_light = true
		return

	# Cel-shaded surface material
	mat.diffuse_mode = BaseMaterial3D.DIFFUSE_TOON
	mat.specular_mode = BaseMaterial3D.SPECULAR_TOON
	# Preserve double-sided culling on alpha-masked cut-out panels; otherwise use back-face culling.
	if mat.transparency != BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR:
		mat.cull_mode = BaseMaterial3D.CULL_BACK

	var is_metal := bool(toon.get("metal", false))
	if is_metal:
		# Keep cel diffuse readable without an HDRI sky while preserving a crisp SPECULAR_TOON glint.
		mat.metallic = 0.20
		mat.metallic_specular = 0.90
		mat.roughness = 0.16
	else:
		mat.metallic = 0.0
		mat.roughness = 1.0
		mat.metallic_specular = 0.0

	var rim_val := clampf(float(toon.get("rim", 0.0)), 0.0, 1.0)
	if rim_val > 0.0:
		mat.rim_enabled = true
		mat.rim = rim_val
		mat.rim_tint = 0.35
	else:
		mat.rim_enabled = false

	# Tint the shadowed hemisphere (N.L < 0) toward `shadow_color` using StandardMaterial3D's
	# built-in backlight channel (works across Forward+, Mobile, and Compatibility renderers
	# with zero custom shader code).
	var shadow_hex := String(toon.get("shadow_color", "#3a4a6a"))
	var shadow_amount := clampf(float(toon.get("shadow_amount", 0.0)), 0.0, 1.0)
	if shadow_amount > 0.0 and Color.html_is_valid(shadow_hex):
		var s_col := Color.html(shadow_hex)
		mat.backlight_enabled = true
		mat.backlight = Color(
			s_col.r * shadow_amount * 0.65,
			s_col.g * shadow_amount * 0.65,
			s_col.b * shadow_amount * 0.65,
			1.0
		)
	else:
		mat.backlight_enabled = false
