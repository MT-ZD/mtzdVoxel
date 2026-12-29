@tool
extends EditorContextMenuPlugin
## Scene tree › right-click a CSG shape › Convert to mtzdVoxel Model…: the
## CSG result (combiners and operations included) is voxelized into a new
## .mvox (`mtzd-voxel --voxelize`), which can replace the CSG node in the
## scene and open in mtzdVoxel to carry on modelling from there.

const Importer := preload("res://addons/mtzd_voxel/mvox_importer.gd")
const META := "mtzd_voxel"

var _dialog: ConfirmationDialog
var _path: LineEdit
var _vpm: SpinBox
var _size: Label
var _replace: CheckBox
var _open: CheckBox
var _browse: EditorFileDialog
var _csg: CSGShape3D


func _popup_menu(paths: PackedStringArray) -> void:
	var root := EditorInterface.get_edited_scene_root()
	if root == null:
		return
	for p in paths:
		if root.get_node_or_null(p) is CSGShape3D:
			var icon := EditorInterface.get_editor_theme().get_icon("CSGCombiner3D", "EditorIcons")
			add_context_menu_item("Convert to mtzdVoxel Model…", _on_convert, icon)
			return


func _on_convert(nodes: Array) -> void:
	for n in nodes:
		if n is CSGShape3D:
			show_dialog(root_shape(n))
			return


## The CSG root a shape belongs to (operations only apply at the root).
static func root_shape(node: CSGShape3D) -> CSGShape3D:
	var n := node
	while n.get_parent() is CSGShape3D:
		n = n.get_parent()
	return n


# ---------------------------------------------------------------------------
# Dialog
# ---------------------------------------------------------------------------

func show_dialog(csg: CSGShape3D) -> void:
	_csg = csg
	if _dialog == null:
		_build_dialog()
	var es := EditorInterface.get_editor_settings()
	_vpm.value = es.get_project_metadata(META, "csg_vpm", 16)
	_replace.button_pressed = es.get_project_metadata(META, "csg_replace", true)
	_open.button_pressed = es.get_project_metadata(META, "csg_open", true)
	_replace.disabled = csg == EditorInterface.get_edited_scene_root()
	if _replace.disabled:
		_replace.button_pressed = false
		_replace.tooltip_text = "The scene's root can't be replaced"
	_path.text = default_path(csg)
	_update_size()
	_dialog.title = "Convert %s to an mtzdVoxel Model" % csg.name
	_dialog.popup_centered(Vector2i(520, 0))


func _build_dialog() -> void:
	_dialog = ConfirmationDialog.new()
	_dialog.ok_button_text = "Convert"
	var box := VBoxContainer.new()
	box.add_theme_constant_override("separation", 8)
	_dialog.add_child(box)

	var grid := GridContainer.new()
	grid.columns = 2
	box.add_child(grid)
	grid.add_child(_label("File"))
	var row := HBoxContainer.new()
	row.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_path = LineEdit.new()
	_path.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(_path)
	var pick := Button.new()
	pick.icon = EditorInterface.get_editor_theme().get_icon("Folder", "EditorIcons")
	pick.tooltip_text = "Choose where to save the model"
	pick.pressed.connect(_on_browse)
	row.add_child(pick)
	grid.add_child(row)

	grid.add_child(_label("Voxels per meter"))
	_vpm = SpinBox.new()
	_vpm.min_value = 1
	_vpm.max_value = 256
	_vpm.value_changed.connect(func(_v): _update_size())
	grid.add_child(_vpm)
	grid.add_child(Control.new())
	_size = Label.new()
	_size.modulate = Color(1, 1, 1, 0.6)
	grid.add_child(_size)

	_replace = CheckBox.new()
	_replace.text = "Replace the CSG node with the model (undoable)"
	box.add_child(_replace)
	_open = CheckBox.new()
	_open.text = "Open it in mtzdVoxel"
	box.add_child(_open)
	var hint := Label.new()
	hint.text = "The CSG result is filled with voxels; each face takes the colour of the nearest CSG material (albedo colour)."
	hint.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	hint.custom_minimum_size.x = 480
	hint.modulate = Color(1, 1, 1, 0.6)
	box.add_child(hint)

	_dialog.confirmed.connect(_on_confirmed)
	EditorInterface.get_base_control().add_child(_dialog)


func _label(text: String) -> Label:
	var l := Label.new()
	l.text = text
	return l


func _update_size() -> void:
	if _csg == null:
		return
	var s := _csg.get_aabb().size * _vpm.value
	# Width × depth × height, as mtzdVoxel shows it (Z up).
	_size.text = "About %d × %d × %d voxels" % [ceili(s.x), ceili(s.z), ceili(s.y)]


func _on_browse() -> void:
	if _browse == null:
		_browse = EditorFileDialog.new()
		_browse.file_mode = EditorFileDialog.FILE_MODE_SAVE_FILE
		_browse.access = EditorFileDialog.ACCESS_RESOURCES
		_browse.add_filter("*.mvox", "mtzdVoxel model")
		_browse.file_selected.connect(func(p: String): _path.text = p)
		EditorInterface.get_base_control().add_child(_browse)
	_browse.current_path = _path.text
	_browse.popup_file_dialog()


func _on_confirmed() -> void:
	var es := EditorInterface.get_editor_settings()
	es.set_project_metadata(META, "csg_vpm", int(_vpm.value))
	es.set_project_metadata(META, "csg_replace", _replace.button_pressed)
	es.set_project_metadata(META, "csg_open", _open.button_pressed)
	var path := _path.text.strip_edges()
	if not path.ends_with(".mvox"):
		path += ".mvox"
	convert_csg(_csg, path, int(_vpm.value), _replace.button_pressed and not _replace.disabled, _open.button_pressed)


## `res://<scene folder>/<node_name>.mvox`, numbered if taken.
static func default_path(csg: CSGShape3D) -> String:
	var root := EditorInterface.get_edited_scene_root()
	var dir := "res://"
	if root != null and not root.scene_file_path.is_empty():
		dir = root.scene_file_path.get_base_dir()
	var stem := String(csg.name).to_snake_case()
	var path := dir.path_join(stem + ".mvox")
	var n := 2
	while FileAccess.file_exists(path):
		path = dir.path_join("%s_%d.mvox" % [stem, n])
		n += 1
	return path


# ---------------------------------------------------------------------------
# Conversion
# ---------------------------------------------------------------------------

func convert_csg(csg: CSGShape3D, path: String, vpm: int, replace: bool, open: bool) -> void:
	var cmd := Importer.find_command()
	if cmd.is_empty():
		_error("mtzdVoxel wasn't found. Install it, or set Editor Settings › %s." % Importer.SETTING)
		return
	var err := voxelize(csg, path, vpm, cmd)
	if not err.is_empty():
		_error(err)
		return
	write_import_options(path, csg)
	if open:
		var args: PackedStringArray = cmd.slice(1)
		args.append(ProjectSettings.globalize_path(path))
		OS.create_process(cmd[0], args)
	var efs := EditorInterface.get_resource_filesystem()
	efs.scan()
	if not replace:
		return
	# Wait until the editor has imported the new file, including the
	# importer's own second pass for the atlas it extracts. Loading it any
	# earlier fails (the .import file written above is already there) and
	# races the import.
	var tree := EditorInterface.get_base_control().get_tree()
	var ready := 0
	for i in 480:
		await tree.create_timer(0.25).timeout
		if not is_instance_valid(csg) or not csg.is_inside_tree():
			_error("%s was saved, but the CSG node left the scene before it was imported, so nothing was replaced." % path)
			return
		ready = ready + 1 if is_imported(path) else 0
		if ready >= 3:
			break
	if ready < 3:
		_error("%s was saved, but Godot hasn't finished importing it. Once it shows in the FileSystem dock, drag it into the scene." % path)
		return
	var scene := ResourceLoader.load(path, "PackedScene") as PackedScene
	if scene == null:
		_error("%s was saved, but Godot couldn't load it (see the Output panel). Drag it from the FileSystem dock into the scene." % path)
		return
	replace_node(csg, scene)


## Whether the editor has finished importing the model at `path`: not
## busy, the file known as a scene, its imported copy written and no
## follow-up import pending.
static func is_imported(path: String) -> bool:
	var efs := EditorInterface.get_resource_filesystem()
	if efs.is_scanning() or efs.is_importing() or efs.get_file_type(path) != "PackedScene":
		return false
	var cfg := ConfigFile.new()
	if cfg.load(path + ".import") != OK:
		return false
	var dest: String = cfg.get_value("remap", "path", "")
	if dest.is_empty() or not FileAccess.file_exists(dest):
		return false
	var pending := ConfigFile.new()
	pending.load(Importer.PENDING)
	return not pending.get_value("pending", path, false)


## Write the CSG result as an OBJ and turn it into `path`. Returns an error
## message, empty on success.
static func voxelize(csg: CSGShape3D, path: String, vpm: int, cmd: PackedStringArray) -> String:
	var obj := ProjectSettings.globalize_path("res://.godot/mtzd_voxel_csg.obj")
	var err := write_obj(csg, obj)
	if not err.is_empty():
		return err
	var args: PackedStringArray = cmd.slice(1)
	args.append_array(["--voxelize", obj, ProjectSettings.globalize_path(path), "--vpm", str(vpm), "--name", String(csg.name)])
	var output := []
	var code := OS.execute(cmd[0], args, output, true)
	DirAccess.remove_absolute(obj)
	if code != 0 or not FileAccess.file_exists(path):
		return "Voxelizing %s failed (exit %d):\n%s" % [csg.name, code, "".join(output)]
	return ""


## The CSG result in the node's own space, one colour per material.
static func write_obj(csg: CSGShape3D, file: String) -> String:
	var mesh: ArrayMesh = csg.bake_static_mesh()
	if mesh == null or mesh.get_surface_count() == 0:
		return "%s has no geometry (an empty or fully subtracted CSG)." % csg.name
	var f := FileAccess.open(file, FileAccess.WRITE)
	if f == null:
		return "Couldn't write %s: %s" % [file, error_string(FileAccess.get_open_error())]
	f.store_line("# %s, from Godot CSG" % csg.name)
	var base := 1
	for s in mesh.get_surface_count():
		var mat := csg.material_override if csg.material_override != null else mesh.surface_get_material(s)
		var c := material_color(mat)
		var col := " %.4f %.4f %.4f" % [c.r, c.g, c.b]
		var arrays := mesh.surface_get_arrays(s)
		var verts: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
		var idx: PackedInt32Array = arrays[Mesh.ARRAY_INDEX] if arrays[Mesh.ARRAY_INDEX] != null else PackedInt32Array()
		for v in verts:
			f.store_line("v %f %f %f%s" % [v.x, v.y, v.z, col])
		var count := idx.size() if not idx.is_empty() else verts.size()
		for t in range(0, count - 2, 3):
			var a := idx[t] if not idx.is_empty() else t
			var b := idx[t + 1] if not idx.is_empty() else t + 1
			var cc := idx[t + 2] if not idx.is_empty() else t + 2
			# Godot's front faces are clockwise; OBJ's counter-clockwise.
			f.store_line("f %d %d %d" % [base + a, base + cc, base + b])
		base += verts.size()
	f.close()
	return ""


## A material's colour: albedo (times its texture's average), a Color
## shader parameter with a usual name, or light grey.
static func material_color(mat: Material) -> Color:
	if mat is BaseMaterial3D:
		var c: Color = mat.albedo_color
		var tex: Texture2D = mat.albedo_texture
		if tex != null:
			var img := tex.get_image()
			if img != null:
				img = img.duplicate()
				if img.is_compressed():
					img.decompress()
				if not img.is_compressed():
					img.resize(1, 1, Image.INTERPOLATE_BILINEAR)
					c *= img.get_pixel(0, 0)
		return c
	if mat is ShaderMaterial:
		for name in ["albedo", "albedo_color", "base_color", "color", "tint"]:
			var v = mat.get_shader_parameter(name)
			if v is Color:
				return v
	return Color(0.8, 0.8, 0.8)


## Collision on the CSG carries over to the model's import (Static Trimesh,
## as exact as the CSG's own; none if the CSG had none).
static func write_import_options(path: String, csg: CSGShape3D) -> void:
	if FileAccess.file_exists(path + ".import"):
		return
	var cfg := ConfigFile.new()
	cfg.set_value("remap", "importer", "scene")
	cfg.set_value("remap", "type", "PackedScene")
	cfg.set_value("params", "physics/collision", 1 if csg.use_collision else 0)
	cfg.set_value("params", "physics/layer", csg.collision_layer)
	cfg.set_value("params", "physics/mask", csg.collision_mask)
	cfg.save(path + ".import")


## Swap the CSG node for an instance of the model, as one undo step.
static func replace_node(csg: CSGShape3D, scene: PackedScene) -> Node:
	var root := EditorInterface.get_edited_scene_root()
	var parent := csg.get_parent()
	var index := csg.get_index()
	var inst := scene.instantiate(PackedScene.GEN_EDIT_STATE_INSTANCE) as Node3D
	inst.name = csg.name
	inst.transform = csg.transform
	inst.visible = csg.visible
	var owned: Array[Node] = [csg]
	for n in csg.find_children("*", "", true, false):
		if n.owner == root:
			owned.append(n)
	var ur := EditorInterface.get_editor_undo_redo()
	ur.create_action("Convert %s to mtzdVoxel Model" % csg.name, UndoRedo.MERGE_DISABLE, root)
	ur.add_do_method(parent, "remove_child", csg)
	ur.add_do_method(parent, "add_child", inst, true)
	ur.add_do_method(parent, "move_child", inst, index)
	ur.add_do_method(inst, "set_owner", root)
	ur.add_do_reference(inst)
	ur.add_undo_method(parent, "remove_child", inst)
	ur.add_undo_method(parent, "add_child", csg, true)
	ur.add_undo_method(parent, "move_child", csg, index)
	for n in owned:
		ur.add_undo_method(n, "set_owner", root)
	ur.add_undo_reference(csg)
	ur.commit_action()
	EditorInterface.get_selection().clear()
	EditorInterface.get_selection().add_node(inst)
	return inst


func _error(msg: String) -> void:
	push_error("mtzdVoxel: " + msg)
	var d := AcceptDialog.new()
	d.title = "mtzdVoxel"
	d.dialog_text = msg
	d.confirmed.connect(d.queue_free)
	d.canceled.connect(d.queue_free)
	EditorInterface.get_base_control().add_child(d)
	d.popup_centered()
