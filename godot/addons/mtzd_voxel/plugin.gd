@tool
extends EditorPlugin

const Importer := preload("res://addons/mtzd_voxel/mvox_importer.gd")

var _importer: EditorSceneFormatImporter


func _enter_tree() -> void:
	Importer.register_settings()
	_importer = Importer.new()
	add_scene_format_importer_plugin(_importer)
	Importer.finish_pending()


func _exit_tree() -> void:
	remove_scene_format_importer_plugin(_importer)
	_importer = null
