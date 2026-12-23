@tool
extends EditorPlugin

const Importer := preload("res://addons/mtzd_voxel/mvox_importer.gd")
const CsgConverter := preload("res://addons/mtzd_voxel/csg_converter.gd")
const TOOL_ITEM := "Convert CSG to mtzdVoxel Model…"

var _importer: EditorSceneFormatImporter
var _csg: EditorContextMenuPlugin


func _enter_tree() -> void:
	Importer.register_settings()
	_importer = Importer.new()
	add_scene_format_importer_plugin(_importer)
	_csg = CsgConverter.new()
	add_context_menu_plugin(EditorContextMenuPlugin.CONTEXT_SLOT_SCENE_TREE, _csg)
	add_tool_menu_item(TOOL_ITEM, _convert_selected)
	Importer.finish_pending()


func _exit_tree() -> void:
	remove_tool_menu_item(TOOL_ITEM)
	remove_context_menu_plugin(_csg)
	_csg = null
	remove_scene_format_importer_plugin(_importer)
	_importer = null


## Project › Tools › Convert CSG to mtzdVoxel Model… for the selected CSG.
func _convert_selected() -> void:
	for n in EditorInterface.get_selection().get_selected_nodes():
		if n is CSGShape3D:
			_csg.show_dialog(CsgConverter.root_shape(n))
			return
	push_warning("mtzdVoxel: select a CSG shape (or its combiner) in the scene tree first.")
