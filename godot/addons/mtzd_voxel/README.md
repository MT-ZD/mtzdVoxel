# mtzdVoxel importer for Godot

Imports [mtzdVoxel](https://github.com/MT-ZD/mtzdVoxel) `.mvox` documents
as scenes, like Godot's built-in `.blend` import: the editor runs mtzdVoxel
to convert the file to glTF and imports that. Saving the `.mvox` in mtzdVoxel
re-imports it, so the game always has the latest model.

Requires Godot 4.4 or newer and mtzdVoxel installed on the same machine.

## Setup

1. Copy `addons/mtzd_voxel` into your project's `addons/` folder (or unzip
   the `godot-addon` zip from a release into the project).
2. Enable it: **Project › Project Settings › Plugins › mtzdVoxel importer**.
3. Put `.mvox` files anywhere in the project.

mtzdVoxel is found automatically: `mtzd-voxel` on the `PATH`, the Windows
installer's folder, `~/.cargo/bin`, or the Flatpak (`pro.mtzd.MtzdVoxel`,
also from a Flatpak Godot). To use a different copy, set
**Editor Settings › FileSystem › Import › mtzd Voxel › Executable Path**.

## Import options

Select a `.mvox` file and open the **Import** dock:

| Option | Default | |
| --- | --- | --- |
| Mvox › Colors | Auto | Texture Atlas, Vertex Colors, or Auto (see below) |
| Mvox › Greedy Meshing | on | merge coplanar faces into larger quads |
| Mvox › Pivot | Bottom Center | or World Origin, Center; objects with an origin set in mtzdVoxel use it instead |
| Mvox › Merge Objects | off | all objects as one mesh |
| Mvox › Include Hidden | off | import hidden objects too |
| Mvox › Atlas Padding | off | 1-texel border around atlas islands (for mipmaps) |
| Mvox › Atlas Power Of Two | off | power-of-two atlas sizes |
| Textures › Extract | on | write the atlas to a PNG in a folder named after the file (see below) |
| Material › Material | project default | a `Material` or `Shader` for the voxels |
| Material › Double Sided Material | project default | the same for planes (double-sided); else the above |
| Material › Texture Parameter | auto | the shader's `sampler2D` that receives the atlas |
| Material › Extract | on | save the material as an editable `.tres` next to the atlas (see below) |
| Physics › Collision | Static Box | None, Static Box, Static Trimesh or Static Convex |
| Physics › Layer / Mask | 1 / 1 | collision layer and mask of the bodies |

The usual scene import options (root type, materials extraction, the
Advanced Import Settings dialog) work as for any glTF. Units are metres from
the document's voxels-per-metre scale, Y up. Atlases are sampled with
nearest filtering.

### Textures

Like `.blend` import, the texture atlas is unpacked into a folder named
after the model: `models/house.mvox` → `models/house/house_atlas.png`. It is
imported losslessly without mipmaps (change that in its Import dock; your
settings are kept), and the PNG is only rewritten when the atlas changes.
Turn **Textures › Extract** off to keep the atlas inside the imported scene.

Godot can't register a folder created during an import, so the very first
import of a model uses embedded copies; once the editor has rescanned the
project (a moment later) the model re-imports with the PNG and material
file (or on the next editor start, if it was closed before that).

### Materials

Set **Project Settings › mtzd Voxel › Import › Material** (and **Double
Sided Material**) once to give every imported model your own material; a
file's own Material option overrides it. Either can be a material resource
(`.tres`) or a shader (`.gdshader`, wrapped in a new `ShaderMaterial`).

- **Shaders that use the mesh UVs** get the model's texture atlas in their
  texture parameter: `albedo_texture` if the shader has one, else its first
  `sampler2D`, or the name given in **Texture Parameter**.
- **Projection shaders** (triplanar and the like, which never read `UV`,
  including through `#include`s) get **vertex colours** instead when Colors
  is Auto, because an atlas can't be projected. Multiply by `COLOR` in the
  shader to show them.

#### Editing a model's material

With **Material › Extract** on (the default), each model gets its own
material file next to its atlas: `models/house/house_voxels.tres` (and
`house_planes.tres` for double-sided planes). It's created on the first
import from the template above (or glTF's StandardMaterial3D if there is
none), and the scene references it, so select it in the FileSystem dock
(or the mesh's surface material) and edit its parameters normally.

Re-imports only update its texture parameter, so your edits stay while
the model keeps changing; edits to the shader file still reach every model.
Changing the template later doesn't touch existing files: delete one to
recreate it from the template. With Extract off, the material is copied into
the imported scene (read-only), or shared as is when there is no atlas.

For values that differ between placed copies of the same model, give the
shader `instance uniform`s and set them per node under Instance Shader
Parameters.

When the importer is updated in a way that changes its output, the editor
re-imports every `.mvox` once on the next start.

### Collision

**Static Box** (the default) puts a `StaticBody3D` with a `BoxShape3D`
around each mesh's bounding box under it: the cheapest shape, fine for
props and furniture. **Static Trimesh** puts a `StaticBody3D` with an exact
`ConcavePolygonShape3D` under every mesh: right for level geometry.
**Static Convex** uses a simplified `ConvexPolygonShape3D` instead, which is
cheaper and also works for moving objects, but fills in concave parts.

## Starting a model from CSG

Block a shape out with Godot's CSG nodes (boxes, cylinders, spheres, tori,
polygons, meshes, combined in a `CSGCombiner3D` with union, subtraction and
intersection), then right-click any of them in the **Scene** tree and choose
**Convert to mtzdVoxel Model…** (also under **Project › Tools**). The whole
CSG tree it belongs to is converted:

- The CSG result is filled with voxels at the chosen voxels per metre (the
  dialog shows the size it will come out at) and saved as a `.mvox`, by
  default next to the scene and named after the node.
- Every face takes the colour of the nearest CSG material facing the same
  way: a `StandardMaterial3D`'s albedo colour (times its texture's average
  colour), or a `Color` shader parameter called `albedo`, `albedo_color`,
  `base_color`, `color` or `tint`. These colours also go to the front of the
  model's palette.
- **Replace the CSG node** swaps the CSG tree for an instance of the new
  model in the same place, with the same name and transform, as one undo
  step. If the CSG had **Use Collision** on, the model is imported with
  Static Trimesh collision on the same layer and mask; otherwise without
  collision.
- **Open it in mtzdVoxel** carries on from there; every save re-imports the
  model in the scene.

Shapes thinner than a voxel disappear, so raise the voxels per metre for
fine detail.
