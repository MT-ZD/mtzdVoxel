# mtzdVoxel

A GPU-accelerated voxel modeller for game assets, in the mtzdVector /
mtzdRaster family (same docked studio UI, command palette, tabs and
headless driver).

- **Z up**: the viewport, axis gizmo, fields and keys use Blender's
  convention: X red, Y green (into the front view), Z blue and vertical.
  glTF exports stay Y-up as the format requires.
- **Scale**: every document has a voxels-per-meter value (welcome screen
  presets, the title-bar menu or Properties › Scale). Lengths show in
  m / cm / mm and glTF exports in meters.
- **Brushes**: Build, Erase, Paint and Plane with cube, sphere, cylinder and
  diamond tips, sizes 1–64, X/Y/Z mirroring. Strokes follow the surface as
  it was when the stroke started (no pile-up toward the camera, no digging
  while held); right-click erases with Build and Plane. Paint previews its colour on the faces it will cover; the bucket previews
  the region it will recolour. Paint
  and Fill (K) work on whole voxels or single faces. Alt-click picks colours; the eyedropper button next to the colour chips (I) picks once and returns to the previous tool.
- **Quick tools pie** (Q): tools on a ring around the pointer, the
  current colours in the middle. Hold Q, flick toward a tool and let go, or
  tap Q and click one; 1–8 pick directly, Esc / right-click closes.
- **Build Up** (U): click a face and the flat patch of connected faces of
  the same colour grows by a layer (each column keeps its face's colour).
  Drag outward for more layers or inward to dig; right-click removes a
  layer. Hovering previews the layer.
- **CAD sketches** are a mode: picking a sketch tool (or a sketch in the
  Sketches panel) swaps the tool column and keys — V edit shapes, R / C / P
  rectangle, circle, polygon, E extrude, F look at, Del delete, Ctrl+D
  duplicate, arrows nudge, Esc back out. Shapes have CAD handles (corners,
  edges, centre / radius, vertices, edge midpoints add corners) and
  numeric fields in Properties. Click where a new sketch starts and press
  X, Y or Z to put its plane through that point, snapped to the voxel grid with live
  dimensions. Overlapping profiles cut holes (even-odd). The Extrude tool
  previews the result; drag its arrow or type a depth, choose Add, Cut,
  Paint, Plane (fill the profile with planes) or Walls (planes along the
  outline), press Enter. Make Plane does the Plane extrusion in one click.
- **Sketch constraints** keep sketches exact. Click a handle to pick a point
  or edge (Shift adds more; picking works on the hovered shape too), or
  select whole shapes, then press a key or click a tile in Properties:
  D dimension (edge length, distance between points, rectangle width and
  height, circle diameter), A align (two points or an edge along an axis),
  O coincident / concentric, L lock a point, = equal (edges or radii),
  M midpoint, plus parallel and perpendicular. A new dimension opens a
  field to type its value (voxels, or `2m`, `30cm`, `125mm`); double-click
  a dimension later to change it. The first pick stays put and the rest
  move to it. Dragging, nudging and typing shape values all go through the
  solver, so constrained geometry follows (or stays put when locked).
  Properties lists the constraints (edit, switch a distance between
  straight and per-axis, delete) and the degrees of freedom left; fully
  constrained shapes turn green. Click a constraint symbol to select it,
  Del removes it.
- **Selecting**: V is the Select tool for objects (click, or drag a box;
  the size reference is selectable too), M box-selects voxels. Shift
  adds, Ctrl removes. Without X-ray the voxel box takes only the voxels you
  can see, with X-ray everything inside it. Del deletes selected voxels,
  Esc deselects, arrows / Page Up / Page Down nudge. Right-drag orbits.
- **Moving** works like Blender: G grabs the selection (objects, or the
  selected voxels) and it follows the pointer; X / Y / Z lock an axis
  (again: free), Shift+X / Y / Z lock a plane, typed numbers (with an axis)
  give an exact distance; click or Enter confirms, Esc or right-click
  cancels. The move gizmo on the selection does the same with a drag:
  arrows for an axis, squares for a plane, the centre for free movement;
  its rings turn the selection in 90° steps (drag around a ring). R turns
  it Blender style: circle the mouse around it (about Z, or X / Y / Z),
  or type degrees, then click or Enter. In sketch mode R still draws
  rectangles.
  Shift+D duplicates selected voxels and grabs the copy. Rotate 90° and
  flip (Properties under the Select tool, Shift+R about Z, Alt+R about X,
  Ctrl+Shift+R about Y) turn the voxel selection about its centre, or the
  selected objects. Undo restores the selection with the voxels. Painted faces move
  with their voxels.
- **X-ray** (Z, View menu, toolbar) draws models see-through, to sketch on
  or behind hidden faces. In sketch mode Z still picks the plane while
  you're choosing one.
- **Planes**: zero-thickness, voxel-sized squares on grid lines (Plane tool,
  facing the clicked face or a fixed X / Y / Z direction, or Extrude › Plane).
  A plane laid flat on a voxel face replaces that face. They render and export double-sided.
- **Size reference**: a 1.8 m humanoid or two stacked 1 m cubes, drawn
  translucent, not editable or exported; Shift+H toggles it. Click it with
  the Select tool to select it, then drag it, press G or use the gizmo.
- **Objects**: several voxel objects per document (Objects panel), moved
  with the Select tool or arrow keys, rotated 90°, flipped, hollowed,
  merged, centred on the origin.
- **Export glTF**: GLB, self-contained .gltf, or .gltf + .bin + .png,
  greedy-meshed, with an auto-generated UV atlas or vertex colours, pivot at
  bottom centre / centre / world origin. In the atlas, single-coloured
  quads share one texel per colour, identical patterns are stored once and
  islands are skyline-packed; padding and power-of-two sizes are options.

## Rendering

Objects / Sketches / History dock on the left, Properties (with the
colour picker for the colour tools) on the right. The status bar shows the
triangles the viewport draws and the triangles a glTF export would have.

The viewport is a wgpu renderer inside egui: chunk meshes are packed
8-byte faces expanded into quads on the GPU (vertex pulling), with baked
ambient occlusion, voxel edge lines, an analytic ground grid and 4× MSAA.
Chunks (32³) are meshed incrementally on all CPU cores; the document keeps
chunks in copy-on-write `Arc`s so undo snapshots are nearly free.

## Files

`.mvox` is a zip: `document.json` (scale, objects, sketches, palette),
`objects/<id>.bin` (run-length encoded chunks and planes) and a
`preview.png` used by the start screen and file-manager thumbnails.

## Command line

```
mtzd-voxel [FILE.mvox…]
mtzd-voxel --export IN.mvox OUT.glb|OUT.gltf
mtzd-voxel --thumbnail IN.mvox OUT.png [SIZE]
mtzd-voxel --screenshot out.png [FILE] [--size WxH] [--scale S]
mtzd-voxel --script script.txt [FILE] [--size WxH] [--scale S]
```

`--screenshot` and `--script` render offscreen without opening a window;
the script commands are listed at the top of `src/headless.rs` (`wclick` /
`wdrag` take world voxel coordinates).

## Navigation

Middle drag orbits (right drag too, away from voxels), Shift+middle drag pans, Space+drag pans,
scroll zooms toward the cursor. The axis gizmo (top right) and keys 1 / 3 /
7 / 0 (Ctrl for the opposite side) jump to views, 5 toggles orthographic,
F frames the selection, Home frames everything.

## Builds and updates

GitHub Actions (`.github/workflows/build.yml`) builds every push to main:
Linux tarballs and AppImages (x86_64, aarch64), Flatpaks, and a Windows zip
and installer, each smoke-tested headlessly with `packaging/smoke.mvox`.
Actions › Release › Run workflow publishes the newest successful build as
a GitHub Release. Windows builds from CI update themselves from the latest
release (Help › Check for Updates, or automatically on start; Preferences
turns that off); the new version runs after a restart.
