@tool
extends EditorSceneFormatImporter
## Imports mtzdVoxel `.mvox` documents. Like Godot's `.blend` import, it runs
## mtzdVoxel (`mtzd-voxel --export IN.mvox OUT.glb`) to convert the file to
## glTF, then imports that. Saving the `.mvox` re-imports it.

const SETTING := "filesystem/import/mtzd_voxel/executable_path"
const FLATPAK_ID := "pro.mtzd.MtzdVoxel"
## Project-wide default materials, used when a file's own option is empty.
const PROJECT_MATERIAL := "mtzd_voxel/import/material"
const PROJECT_MATERIAL_DOUBLE := "mtzd_voxel/import/double_sided_material"
## Models whose first import extracted textures but still has to re-import
## to use them (finished on the next editor start if interrupted).
const PENDING := "res://.godot/mtzd_voxel_imports.cfg"
## Raise when imports would come out differently, so the editor re-imports
## every .mvox once (Godot only re-imports when a file or its options change).
const IMPORT_VERSION := 3
## physics/collision: a box around each mesh.
const COLLISION_BOX := 3
const MATERIAL_FILTER := "*.tres,*.res,*.material,*.gdshader,*.shader"


static func register_settings() -> void:
	var es := EditorInterface.get_editor_settings()
	if not es.has_setting(SETTING):
		es.set_setting(SETTING, "")
	es.set_initial_value(SETTING, "", false)
	es.add_property_info({
		"name": SETTING,
		"type": TYPE_STRING,
		"hint": PROPERTY_HINT_GLOBAL_FILE,
	})
	for setting in [PROJECT_MATERIAL, PROJECT_MATERIAL_DOUBLE]:
		if not ProjectSettings.has_setting(setting):
			ProjectSettings.set_setting(setting, "")
		ProjectSettings.set_initial_value(setting, "")
		ProjectSettings.set_as_basic(setting, true)
		ProjectSettings.add_property_info({
			"name": setting,
			"type": TYPE_STRING,
			"hint": PROPERTY_HINT_FILE,
			"hint_string": MATERIAL_FILTER,
		})


func _get_extensions() -> PackedStringArray:
	return PackedStringArray(["mvox"])


func _get_import_options(path: String) -> void:
	if not path.is_empty() and path.get_extension().to_lower() != "mvox":
		return
	# Auto: the atlas, unless the material projects its texture itself
	# (doesn't read UV), in which case colours go into the vertices.
	add_import_option_advanced(TYPE_INT, "mvox/colors", 0, PROPERTY_HINT_ENUM, "Auto,Texture Atlas,Vertex Colors")
	add_import_option("mvox/greedy_meshing", true)
	add_import_option_advanced(TYPE_INT, "mvox/pivot", 1, PROPERTY_HINT_ENUM, "World Origin,Bottom Center,Center")
	add_import_option("mvox/merge_objects", false)
	add_import_option("mvox/include_hidden", false)
	add_import_option("mvox/atlas_padding", false)
	add_import_option("mvox/atlas_power_of_two", false)
	# Write the atlas as a PNG into a folder named after the file
	# (models/house.mvox → models/house/house_atlas.png), like .blend
	# import; off = embedded in the imported scene.
	add_import_option("textures/extract", true)
	# A Material or Shader for the voxels; empty = the project default
	# (Project Settings › mtzd Voxel › Import), else glTF's StandardMaterial3D.
	add_import_option_advanced(TYPE_STRING, "material/material", "", PROPERTY_HINT_FILE, MATERIAL_FILTER)
	# For planes (double-sided); empty = the project default, else the above.
	add_import_option_advanced(TYPE_STRING, "material/double_sided_material", "", PROPERTY_HINT_FILE, MATERIAL_FILTER)
	# The sampler2D that gets the atlas; empty = albedo_texture / the first texture.
	add_import_option("material/texture_parameter", "")
	# Save each material as an editable .tres in the model's folder
	# (house/house_voxels.tres); re-imports only update its texture.
	add_import_option("material/extract", true)
	# Values stay as they were (saved in .import files); Box was added last.
	add_import_option_advanced(TYPE_INT, "physics/collision", COLLISION_BOX, PROPERTY_HINT_ENUM, "None:0,Static Box:3,Static Trimesh:1,Static Convex:2")
	add_import_option_advanced(TYPE_INT, "physics/layer", 1, PROPERTY_HINT_LAYERS_3D_PHYSICS, "")
	add_import_option_advanced(TYPE_INT, "physics/mask", 1, PROPERTY_HINT_LAYERS_3D_PHYSICS, "")


func _import_scene(path: String, flags: int, options: Dictionary) -> Object:
	var cmd := find_command()
	if cmd.is_empty():
		push_error("mtzdVoxel: can't import %s: mtzdVoxel wasn't found. Install it, or set Editor Settings › %s to the mtzd-voxel executable." % [path, SETTING])
		return null

	var single := _load_material(options.get("material/material", ""), PROJECT_MATERIAL)
	var double := _load_material(options.get("material/double_sided_material", ""), PROJECT_MATERIAL_DOUBLE)
	if double == null:
		double = single
	var colors: int = options.get("mvox/colors", 0)
	if colors == 0:
		var projected := single != null and not _reads_uv(single)
		colors = 2 if projected else 1

	var out := ProjectSettings.globalize_path("res://.godot/imported/%s-%s.glb" % [path.get_file().get_basename(), path.md5_text()])
	var args: PackedStringArray = cmd.slice(1)
	args.append_array(["--export", ProjectSettings.globalize_path(path), out])
	if colors == 2:
		args.append("--vertex-colors")
	if not options.get("mvox/greedy_meshing", true):
		args.append("--no-greedy")
	args.append_array(["--pivot", ["origin", "bottom", "center"][clampi(options.get("mvox/pivot", 1), 0, 2)]])
	if options.get("mvox/merge_objects", false):
		args.append("--merge")
	if options.get("mvox/include_hidden", false):
		args.append("--include-hidden")
	if options.get("mvox/atlas_padding", false):
		args.append("--padding")
	if options.get("mvox/atlas_power_of_two", false):
		args.append("--power-of-two")

	var output := []
	var code := OS.execute(cmd[0], args, output, true)
	if code != 0 or not FileAccess.file_exists(out):
		push_error("mtzdVoxel: converting %s failed (exit %d):\n%s" % [path, code, "".join(output)])
		return null

	var gltf := GLTFDocument.new()
	var state := GLTFState.new()
	# Keep the atlas inside the scene rather than writing PNGs next to the import.
	state.handle_binary_image = GLTFState.HANDLE_BINARY_EMBED_AS_UNCOMPRESSED
	var err := gltf.append_from_file(out, state, flags)
	if err != OK:
		push_error("mtzdVoxel: reading the converted %s failed: %s" % [path, error_string(err)])
		return null
	var fps: float = options.get("animation/fps", 30)
	var root := gltf.generate_scene(state, fps, options.get("animation/trimming", false), false)
	if root == null:
		return null
	root.name = path.get_file().get_basename()
	# A folder created during an import can't be registered with the editor
	# until it rescans (Godot's _find_file can't add it), so the first
	# import writes the files, keeps embedded copies, and re-imports once
	# the rescan has found them.
	var dir := path.get_basename()
	var known := EditorInterface.get_resource_filesystem().get_filesystem_path(dir) != null
	var wrote := false
	if options.get("textures/extract", true):
		var t := _extract_textures(root, path, known)
		wrote = t.wrote
		# A new atlas file: imported by the next scan, then this model again.
		known = known and not t.missing
	var extract_materials: bool = options.get("material/extract", true)
	if extract_materials or single != null or double != null:
		wrote = _apply_materials(root, path, single, double, options.get("material/texture_parameter", ""), extract_materials, known) or wrote
	var pending := wrote and not known
	_set_pending(path, pending)
	if pending:
		_reimport_after_scan.call_deferred(path, dir)
	var collision: int = options.get("physics/collision", COLLISION_BOX)
	if collision != 0:
		_add_collision(root, collision, options.get("physics/layer", 1), options.get("physics/mask", 1))
	return root


## Saves the embedded atlas images as PNGs in a folder named after the
## source (res://models/house.mvox → res://models/house/house_atlas.png)
## and points the materials at their textures. Returns whether it wrote
## any, and whether one isn't imported yet (the material keeps the
## embedded copy until the model re-imports).
##
## Nothing is imported during this import: importing the PNG from here
## makes the editor reload the open scenes before this model is saved, so
## they keep the old mesh or atlas. Changed PNGs re-import once this
## import is over, which updates the texture everywhere.
static func _extract_textures(root: Node, path: String, known: bool) -> Dictionary:
	var dir := path.get_basename()
	var stem := path.get_file().get_basename()
	var done := {}
	var missing := false
	for node in _mesh_nodes(root):
		var mesh = node.mesh
		var importer: bool = mesh is ImporterMesh
		for i in mesh.get_surface_count():
			var mat: Material = mesh.get_surface_material(i) if importer else mesh.surface_get_material(i)
			if not mat is BaseMaterial3D or not mat.albedo_texture is ImageTexture:
				continue
			var tex: ImageTexture = mat.albedo_texture
			if not done.has(tex):
				var file := dir.path_join("%s_atlas%s.png" % [stem, "" if done.is_empty() else "_%d" % done.size()])
				done[tex] = _save_texture(tex.get_image(), file, known)
				if done[tex] == null:
					missing = true
			if done[tex] != null:
				mat.albedo_texture = done[tex]
	return {"wrote": not done.is_empty(), "missing": missing}


## Writes the PNG (only if its pixels changed, so an unchanged atlas
## doesn't re-import). Returns its texture if it was imported before
## (re-imported after this import if it changed), else null.
static func _save_texture(image: Image, file: String, known: bool) -> Texture2D:
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(file.get_base_dir()))
	var png := image.save_png_to_buffer()
	var old := FileAccess.get_file_as_bytes(file) if FileAccess.file_exists(file) else PackedByteArray()
	var changed := old != png
	if changed:
		var f := FileAccess.open(file, FileAccess.WRITE)
		if f == null:
			push_error("mtzdVoxel: can't write %s: %s" % [file, error_string(FileAccess.get_open_error())])
			return null
		f.store_buffer(png)
		f.close()
	# Lossless, no mipmaps, never VRAM-compressed: crisp pixel-art atlases.
	# A texture imported before keeps the settings chosen in the Import dock.
	if not FileAccess.file_exists(file + ".import"):
		var cfg := ConfigFile.new()
		cfg.set_value("remap", "importer", "texture")
		cfg.set_value("remap", "type", "CompressedTexture2D")
		cfg.set_value("params", "compress/mode", 0)
		cfg.set_value("params", "mipmaps/generate", false)
		cfg.set_value("params", "detect_3d/compress_to", 0)
		cfg.save(file + ".import")
	var efs := EditorInterface.get_resource_filesystem()
	if not known or efs.get_file_type(file).is_empty() or not ResourceLoader.exists(file):
		return null
	if changed:
		_reimport_when_idle.call_deferred(file)
	# The texture as it is now; the scene stores only its path.
	return load(file) as Texture2D


## Re-imports a file once the editor has finished importing (Godot then
## reloads the texture in place, in every open scene and material).
static func _reimport_when_idle(file: String) -> void:
	var efs := EditorInterface.get_resource_filesystem()
	var tree := Engine.get_main_loop() as SceneTree
	while efs.is_importing() or efs.is_scanning():
		await tree.process_frame
	efs.update_file(file)
	efs.reimport_files(PackedStringArray([file]))


## Records that a model was imported by this importer version, and whether
## it still has to re-import to pick up extracted files.
static func _set_pending(path: String, pending: bool) -> void:
	var cfg := ConfigFile.new()
	cfg.load(PENDING)
	cfg.set_value("imported", path, IMPORT_VERSION)
	if pending:
		cfg.set_value("pending", path, true)
	elif cfg.has_section_key("pending", path):
		cfg.erase_section_key("pending", path)
	cfg.save(PENDING)


## On editor start, once the project is scanned: re-import models whose
## extraction didn't finish or that an older importer version made.
static func finish_pending() -> void:
	var efs := EditorInterface.get_resource_filesystem()
	var go := func():
		var cfg := ConfigFile.new()
		cfg.load(PENDING)
		var paths := PackedStringArray()
		for p in _find_mvox(efs.get_filesystem()):
			# (Never imported yet: the editor is importing it anyway.)
			if not FileAccess.file_exists(p + ".import") or efs.get_file_type(p).is_empty():
				continue
			if cfg.get_value("pending", p, false) or cfg.get_value("imported", p, 0) != IMPORT_VERSION:
				paths.append(p)
		if not paths.is_empty():
			var tree := Engine.get_main_loop() as SceneTree
			while efs.is_importing() or efs.is_scanning():
				await tree.process_frame
			efs.reimport_files(paths)
	if efs.is_scanning() or efs.get_filesystem().get_subdir_count() == 0:
		efs.filesystem_changed.connect(go, CONNECT_ONE_SHOT)
	else:
		go.call()


static func _find_mvox(dir: EditorFileSystemDirectory) -> PackedStringArray:
	var out := PackedStringArray()
	for i in dir.get_file_count():
		if dir.get_file(i).get_extension().to_lower() == "mvox":
			out.append(dir.get_file_path(i))
	for i in dir.get_subdir_count():
		out.append_array(_find_mvox(dir.get_subdir(i)))
	return out


static func _reimport_after_scan(path: String, dir: String) -> void:
	var efs := EditorInterface.get_resource_filesystem()
	efs.filesystem_changed.connect(func():
		if efs.get_filesystem_path(dir) != null:
			(func(): efs.reimport_files(PackedStringArray([path]))).call_deferred()
	, CONNECT_ONE_SHOT)
	efs.scan()


## The material from a file option or, if empty, the project setting. A
## Shader is wrapped in a new ShaderMaterial.
static func _load_material(file: String, setting: String) -> Material:
	if file.strip_edges().is_empty():
		file = ProjectSettings.get_setting(setting, "")
	file = file.strip_edges()
	if file.is_empty():
		return null
	var res := load(file)
	if res is Shader:
		var m := ShaderMaterial.new()
		m.shader = res
		return m
	if res is Material:
		return res
	push_error("mtzdVoxel: %s is not a Material or Shader" % file)
	return null


## Whether the material maps its texture through the mesh UVs (so the atlas
## fits). Projection shaders that never read UV get vertex colours instead.
static func _reads_uv(mat: Material) -> bool:
	if not mat is ShaderMaterial or mat.shader == null:
		return true
	var regex := RegEx.create_from_string("\\bUV\\b")
	return regex.search(_shader_source(mat.shader.code, mat.shader.resource_path, {})) != null


## Shader code with its #includes inlined (comments left in; good enough
## to look for the UV built-in).
static func _shader_source(code: String, from: String, seen: Dictionary) -> String:
	var include := RegEx.create_from_string("#include\\s+\"([^\"]+)\"")
	for m in include.search_all(code):
		var p := m.get_string(1)
		if p.is_relative_path():
			p = from.get_base_dir().path_join(p)
		if seen.has(p) or not ResourceLoader.exists(p):
			continue
		seen[p] = true
		var inc := load(p) as ShaderInclude
		if inc:
			code += "\n" + _shader_source(inc.code, p, seen)
	# Drop comments so a mention of UV in one doesn't count.
	code = RegEx.create_from_string("//[^\\n]*").sub(code, "", true)
	return RegEx.create_from_string("(?s)/\\*.*?\\*/").sub(code, "", true)


## Replaces the glTF materials: plain surfaces get `single`, double-sided
## ones (planes) `double` (each falls back to glTF's StandardMaterial3D).
## Extracted, each becomes house/house_voxels.tres (or _planes): made once
## from the template, then only its texture is updated, so edits to it are
## kept. Not extracted, a material with an atlas is copied into the scene
## with the atlas set, and one without is used as is (shared by every model).
## Returns whether it wrote a file.
static func _apply_materials(root: Node, path: String, single: Material, double: Material, param: String, extract: bool, known: bool) -> bool:
	var dir := path.get_basename()
	var stem := path.get_file().get_basename()
	var made := {}
	var wrote := false
	for node in _mesh_nodes(root):
		# During import, glTF gives ImporterMeshInstance3D (ImporterMesh);
		# MeshInstance3D is handled too in case that changes.
		var mesh = node.mesh
		var importer: bool = mesh is ImporterMesh
		for i in mesh.get_surface_count():
			var orig: Material = mesh.get_surface_material(i) if importer else mesh.surface_get_material(i)
			var two_sided: bool = orig is BaseMaterial3D and orig.cull_mode == BaseMaterial3D.CULL_DISABLED
			var template := double if two_sided else single
			var atlas: Texture2D = orig.albedo_texture if orig is BaseMaterial3D else null
			# An embedded atlas (not extracted yet) would end up inside the .tres.
			var embedded := atlas != null and (atlas.resource_path.is_empty() or "::" in atlas.resource_path)
			var mat: Material = null
			var key := [template if template else orig, atlas]
			if made.has(key):
				mat = made[key]
			elif extract and not embedded:
				var file := dir.path_join("%s_%s.tres" % [stem, "planes" if two_sided else "voxels"])
				if ResourceLoader.exists(file):
					mat = ResourceLoader.load(file, "", ResourceLoader.CACHE_MODE_REUSE) as Material
				if mat != null:
					if atlas != null and _set_texture(mat, atlas, param):
						ResourceSaver.save(mat, file)
						wrote = true
				else:
					mat = (template if template else orig).duplicate()
					if atlas != null:
						_set_texture(mat, atlas, param)
					DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(dir))
					ResourceSaver.save(mat, file)
					if known:
						EditorInterface.get_resource_filesystem().update_file(file)
					# Use the file itself, so the scene references it.
					mat = ResourceLoader.load(file, "", ResourceLoader.CACHE_MODE_REPLACE) as Material
					wrote = true
			elif template == null:
				continue
			elif atlas != null:
				mat = template.duplicate()
				_set_texture(mat, atlas, param)
			else:
				mat = template
			made[key] = mat
			if importer:
				mesh.set_surface_material(i, mat)
			else:
				mesh.surface_set_material(i, mat)
	return wrote


static func _mesh_nodes(root: Node) -> Array[Node]:
	var out: Array[Node] = []
	for node in root.find_children("*", "", true, false):
		if (node is ImporterMeshInstance3D or node is MeshInstance3D) and node.mesh != null:
			out.append(node)
	return out


## Puts the atlas into the material's texture; returns whether it changed.
static func _set_texture(mat: Material, atlas: Texture2D, param: String) -> bool:
	if mat is BaseMaterial3D:
		if mat.albedo_texture == atlas:
			return false
		mat.albedo_texture = atlas
		mat.texture_filter = BaseMaterial3D.TEXTURE_FILTER_NEAREST
		return true
	if not mat is ShaderMaterial or mat.shader == null:
		return false
	if param.is_empty():
		var textures: Array = mat.shader.get_shader_uniform_list().filter(
			func(u): return u.type == TYPE_OBJECT and "Texture2D" in u.hint_string)
		for u in textures:
			if u.name == "albedo_texture":
				param = u.name
		if param.is_empty() and not textures.is_empty():
			param = textures[0].name
	if param.is_empty():
		push_warning("mtzdVoxel: %s has no texture parameter for the atlas" % mat.shader.resource_path)
		return false
	if mat.get_shader_parameter(param) == atlas:
		return false
	mat.set_shader_parameter(param, atlas)
	return true


## A StaticBody3D with a collision shape under every mesh: its bounding
## box (`kind` 3), the exact triangles (1) or a convex hull (2).
static func _add_collision(root: Node, kind: int, layer: int, mask: int) -> void:
	for node in _mesh_nodes(root):
		var mesh: Mesh = node.mesh.get_mesh() if node.mesh is ImporterMesh else node.mesh
		var shape: Shape3D = null
		var centre := Vector3.ZERO
		match kind:
			COLLISION_BOX:
				var aabb := mesh.get_aabb()
				if aabb.has_volume() or aabb.get_longest_axis_size() > 0.0:
					var box := BoxShape3D.new()
					# A flat model (a single plane) still gets some thickness.
					box.size = aabb.size.max(Vector3.ONE * 0.01)
					shape = box
					centre = aabb.get_center()
			2:
				shape = mesh.create_convex_shape(true, true)
			_:
				shape = mesh.create_trimesh_shape()
		if shape == null:
			continue
		var body := StaticBody3D.new()
		body.name = "StaticBody3D"
		body.collision_layer = layer
		body.collision_mask = mask
		var col := CollisionShape3D.new()
		col.name = "CollisionShape3D"
		col.shape = shape
		col.position = centre
		node.add_child(body)
		body.add_child(col)
		body.owner = root
		col.owner = root


## The command that runs mtzdVoxel: the editor setting if set, otherwise an
## installed copy (PATH, the Windows installer's folder or the Flatpak).
static func find_command() -> PackedStringArray:
	var custom: String = EditorInterface.get_editor_settings().get_setting(SETTING)
	if not custom.strip_edges().is_empty():
		return PackedStringArray([custom.strip_edges()])

	var windows := OS.get_name() == "Windows"
	var exe := "mtzd-voxel.exe" if windows else "mtzd-voxel"
	var dirs := Array(OS.get_environment("PATH").split(";" if windows else ":", false))
	if windows:
		for base in [OS.get_environment("LOCALAPPDATA").path_join("Programs"), OS.get_environment("ProgramFiles")]:
			if not base.is_empty():
				dirs.append(base.path_join("mtzdVoxel"))
	else:
		dirs.append(OS.get_environment("HOME").path_join(".cargo/bin"))
	# Godot itself in a Flatpak can only reach host programs through flatpak-spawn.
	var sandboxed := not windows and not OS.get_environment("FLATPAK_ID").is_empty()
	if not sandboxed:
		for dir in dirs:
			var p: String = dir.path_join(exe)
			if FileAccess.file_exists(p):
				return PackedStringArray([p])

	if not windows:
		var home := OS.get_environment("HOME")
		for root in [home.path_join(".local/share/flatpak"), "/var/lib/flatpak"]:
			if DirAccess.dir_exists_absolute(root.path_join("app").path_join(FLATPAK_ID)):
				var run := PackedStringArray(["flatpak", "run", "--command=mtzd-voxel", FLATPAK_ID])
				if sandboxed:
					run = PackedStringArray(["flatpak-spawn", "--host"]) + run
				return run
	return PackedStringArray()
