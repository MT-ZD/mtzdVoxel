<p align="center">
  <img src="logo.svg" width="112" alt="mtzdVoxel logo">
</p>

<h1 align="center">mtzdVoxel</h1>

<p align="center">
  A fast, GPU-accelerated voxel modeller for game assets, written in Rust.<br>
  Brushes, CAD sketches and painting in one app, with documents saved as <code>.mvox</code> and exported to glTF.
</p>

<p align="center">
  <a href="#installation">Installation</a> ·
  <a href="#features">Features</a> ·
  <a href="#command-line">Command line</a> ·
  <a href="#development">Development</a> ·
  <a href="#license">License</a>
</p>

> [!NOTE]
> **This project is vibe coded.** It is written almost entirely with an AI
> coding assistant, and I steer it rather than write the code by hand.
> It exists because I wanted a voxel modeller shaped around my own game,
> in the same family as [mtzdVector](https://github.com/MT-ZD/mtzdVector).
> I'm not looking for outside contributions, so please don't open pull
> requests. **Bug reports are welcome**: open an issue with steps to
> reproduce and, if you can, the file that shows the problem.

![mtzdVoxel with a painted building, a tree selected with the move and rotate gizmo, and the size reference](docs/screenshot.png)

## Highlights

- **Real-world scale:** every document has a voxels-per-meter value, a human or 1 m cube size reference, and exports in meters.
- **Model your way:** brushes, Build Up on faces, zero-thickness planes, and CAD sketches with constraints that extrude, cut, paint or become walls.
- **Paint in place:** whole voxels or single faces, with a live colour preview, a bucket fill and an eyedropper.
- **Blender-style editing:** Z up, G to move and R to rotate with axis locks, box selection that respects X-ray, a gizmo and a Q tool pie.
- **Game-ready export:** greedy-meshed glTF / GLB with a tightly packed UV atlas or vertex colours, and the triangle count always in view.
- **Fast:** sparse 32³ chunks meshed in parallel on every CPU core and drawn by the GPU, with near-free undo.

## Installation

### Prebuilt packages

[Releases](https://github.com/MT-ZD/mtzdVoxel/releases) has these for x86_64
and aarch64:

- **Flatpak:** `flatpak install --user mtzd-voxel-<version>-<arch>.flatpak`,
  which fetches the runtime from Flathub.
- **AppImage:** `chmod +x mtzd-voxel-<version>-<arch>.AppImage`, then run it.
- **Binary:** extract `mtzd-voxel-<version>-linux-<arch>.tar.gz` and run
  `./mtzd-voxel`.

On first start the AppImage and binary add themselves to your application
menu. Both need glibc 2.35 or newer (Ubuntu 22.04 and later).

There is also a Windows build (x86_64, Windows 10 1803 or newer): run
`mtzd-voxel-<version>-windows-x86_64-setup.exe`, which installs it for your
user (no admin rights), adds it to the Start menu and opens `.mvox` files
with it, or extract the portable `mtzd-voxel-<version>-windows-x86_64.zip`
and run `mtzd-voxel.exe`. Either way it updates itself from these releases:
on start it downloads a newer version in the background and installs it for
the next start (Restart in the status bar, Help › Check for Updates, or turn
it off in Preferences).

For macOS 11 or newer there is `mtzd-voxel-<version>-macos-universal.dmg`
(Apple Silicon and Intel): open it and drag mtzdVoxel into Applications.
The app isn't notarized, so macOS blocks the first launch: open it once,
then allow it under System Settings › Privacy & Security › Open Anyway (or
run `xattr -dr com.apple.quarantine /Applications/mtzdVoxel.app`). Open
`.mvox` files from File › Open or by dropping them on the window. Like the
Windows build it updates itself from these releases (it needs to be able to
write where the app is, e.g. /Applications for an admin user).

### Flatpak (recommended)

All you need is `flatpak`. The build script does the rest: it adds the
Flathub remote for your user, gets `flatpak-builder` (or the
`org.flatpak.Builder` Flatpak), vendors the Rust crates, then builds and
installs the app.

    packaging/flatpak/build.sh           # build and install, or update the installed version
    packaging/flatpak/build.sh --run     # … and start it
    packaging/flatpak/build.sh --clean   # rebuild from scratch
    packaging/flatpak/build.sh --bundle  # also write mtzd-voxel.flatpak to share

Run it again after pulling changes to update. The first build downloads the
Freedesktop SDK and the Rust toolchain extension.

Start it from your app launcher, or:

    flatpak run pro.mtzd.MtzdVoxel [FILE.mvox …]

The launcher, icon and `.mvox` file type come with it, so double-clicking a
`.mvox` file opens it. To remove it:
`flatpak uninstall --user pro.mtzd.MtzdVoxel`.

### From source

You need Rust 1.85 or newer (edition 2024), a C toolchain, the Wayland and
X11 development headers your distro uses for winit, and a GPU driver with
Vulkan or OpenGL.

    cargo build --release
    ./target/release/mtzd-voxel

On first start the binary registers itself for your user, and refreshes
that registration when something changes. It writes these files to
`~/.local/share`:

| File | Purpose |
|---|---|
| `applications/pro.mtzd.MtzdVoxel.desktop` | launcher and `.mvox` handler |
| `icons/hicolor/*/apps/pro.mtzd.MtzdVoxel.png` | app icon |
| `mime/packages/pro.mtzd.MtzdVoxel.xml` | the file type (`update-mime-database` runs automatically) |
| `thumbnailers/mtzdVoxel.thumbnailer` | file manager thumbnails |

To register without opening a window, for example after moving the binary,
run `mtzd-voxel --install-desktop`. To uninstall, delete the binary and
those files, then run `update-mime-database ~/.local/share/mime`.

### Thumbnails

File managers show `.mvox` previews through a standard `.thumbnailer` entry,
read by Dolphin, GNOME Files, Nemo, Thunar and Caja. The app writes it on
start, pointing at the native binary or at `flatpak run`, so there's nothing
extra to install. Every saved file also carries its own isometric preview.

Dolphin only previews the file types ticked in its settings. If you saved
those settings before, tick **mtzdVoxel** under
*Settings › Interface › Previews*, then restart Dolphin.

## Features

### Finding your way

- **Two modes**, switched in the toolbar (or Shift+Tab): **Model** builds and shapes voxels in 3D, **Pixel** paints flat surfaces as 2D images with layers.
- **Tools column** with each tool's name and key, grouped (Select, Voxels, Colour, Shapes, View in Model; Draw, Shapes, Fill & select in Pixel). The arrows at the bottom fold it to icons only.

### Scale and orientation

- Voxels per meter per document (welcome screen presets, the title-bar menu or Properties › Scale); lengths show in m / cm / mm.
- **Z up**, Blender style: X red, Y green (into the front view), Z blue and vertical, in the viewport, the axis gizmo, fields and keys. glTF exports stay Y-up as the format requires.
- **Size reference:** a translucent 1.8 m humanoid or two stacked 1 m cubes, never edited or exported. Shift+H toggles it; click it with the Select tool, then drag it, press G or use the gizmo.

### Building

- **Brushes:** Build, Erase, Paint and Plane with cube, sphere, cylinder and diamond tips, sizes 1–64 and X / Y / Z mirroring. Strokes follow the surface as it was when they started, so they never pile up toward the camera or dig in while you hold still. Ctrl+click erases with Build and Plane.
- **Build Up** (U): click a face and the flat patch of connected faces of the same colour grows by a layer, each column in its face's colour. Drag outward for more layers or inward to dig; right-click removes a layer. Hovering previews the layer.
- **Quick Sketch** (S): click a corner on a face or the ground, then the opposite corner (or drag); the rectangle then rises with the pointer in layers of the primary colour (into the face digs), and a click applies. Shift draws a square, typing a number sets the height, Esc or right-click cancels. No sketch mode, nothing left in the Sketches panel. Switch it to **Paint** in Properties to recolour instead: the surface you clicked under the rectangle takes the primary colour (bumps and dips on it too, but not an overhang or a tabletop above it), as faces (applied at the second corner) or as voxels, moving into the face to paint deeper layers.
- **Planes:** zero-thickness, voxel-sized squares on grid lines, facing the clicked face or a fixed X / Y / Z direction. A plane laid flat on a voxel face replaces that face. They render and export double-sided.
- **Objects:** several voxel objects per document, merged, hidden, locked, flipped, rotated, hollowed or centred on the origin.

### Sketches and constraints

- **Sketch mode:** pick a sketch tool, click where the sketch starts and press X, Y or Z for its plane. The tool column and keys switch to the sketch: V edit shapes, R / C / P rectangle, circle, polygon, E extrude, F look at it, Esc back out.
- **Drawing, CAD style:** click to start a rectangle or circle, then click again to place it, or type its size first (width, Tab, height; or the diameter) in voxels, `m`, `cm` or `mm` and press Enter. Typed sizes become dimensions. Dragging it out in one motion works too; polygons take a click per corner. The cursor snaps to nearby points, lines, circles and the sketch's origin and axes (a marker shows it), and what it snapped to stays attached as a constraint, as in Fusion 360; hold Ctrl to place freely.
- Shapes have CAD handles (corners, edges, centres, radius, vertices; dragging an edge's middle adds a corner) and numeric fields named after the world axes. Overlapping profiles cut holes.
- **Picking:** every point, line and circle of every shape is pickable (they light up under the pointer), and so are the sketch's origin and two axes. Click one to pick it, Shift-click to add more from any shape; click inside a shape to select the whole shape. Dragging a point, line or circle moves it through the solver.
- **Constraints:** with fitting picks, a key applies it at once; with none, the key (or a Properties tile) starts that constraint as a tool: a banner says what to pick, it applies as soon as the picks are complete and stays active for the next one until Esc (Enter applies when the picks could still grow, like a line that might become an angle). O coincident works on two points, a point and a line (point on line), a point and a circle, or two circles (concentric); T tangent (line and circle, two circles); S symmetric (two points about a line); D dimension (a line's length, a circle's diameter, two points, a point's distance from a line, the gap between parallel lines, or the angle between two lines); A align, L lock, = equal (lines or circles), M midpoint, plus parallel, perpendicular and collinear. The first picks move onto the last, and shapes move whole when they can rather than being stretched. Type a dimension's value in voxels, `m`, `cm` or `mm` (angles in degrees), or double-click it later. Sizes and dimensions take arithmetic, each number with its own unit (`144/3`, `1m/3`, `2m + 10cm`). Dragging and typing go through the solver; the degrees of freedom left show in Properties and fully constrained shapes turn green.
- **Construction shapes:** K (in sketch mode), Sketch › Construction, the right-click menu or Properties › Use as turns the selected shapes into construction geometry: dashed blue guides you can constrain and dimension against, which are never extruded. With nothing selected, K switches whether new shapes are drawn as construction (also Properties › Draw while a drawing tool is active).
- **Extrude:** drag the arrow or type a depth, then Add, Cut, Paint, Plane (fill the profile with planes) or Walls (planes along the outline).

### Painting

- Paint whole voxels or single faces; the brush previews its colour on the model before you click. Shift+click paints a straight line from where the last stroke ended, with a preview while Shift is held.
- Fill (K) recolours the connected area of one colour, or with Every match (Shift+click flips it for one click) replaces that colour everywhere in the object: every voxel and plane, or in Faces mode every face showing it. A preview shows what it will change.
- **Pixel mode** (the Model | Pixel switch in the toolbar, Paint as Pixels in the Tools column, Shift+Tab over a surface, or right-click it › Edit in Pixel Mode; with nothing open yet you click the surface to paint, highlighted as you hover): the flat patch (connected faces on one side, or connected planes) becomes a 2D pixel canvas, turned to match the camera, with a live 3D preview in the corner and an optional pixel grid (Ctrl+', off by default). Open several surfaces at once: each opens in its own tab above the canvas, keeping its zoom and view. Drag a tab to the right or left side of the canvas to split the view and edit two or more surfaces side by side (drop it in the middle of another pane, or on its tabs, to move it there; drag the line between panes to resize them). The pane you last clicked is the one you edit; the others update live as you paint, and scrolling over one zooms it. Tools: pencil (B), eraser (E), line (L), rectangle (U), ellipse (O), fill (G), eyedropper (I) and select-and-move (M), with square or round brushes, pixel-perfect strokes, mirroring, Shift for straight lines, squares and 45° steps, right button for the secondary colour and Alt to pick. Inks, as in Aseprite: Simple (translucent colours blend), Lock Alpha (only recolours what's already painted) and Shading (steps pixels along the palette, or the selected palette range; right button steps back). Fill can be contiguous or take every match (Shift+click flips it), sampling the layer or all layers. **Layers** with visibility, opacity, reorder, merge down and flatten are saved in the `.mvox`. The model always holds the flattened result, so export is unaffected; changing the model there another way (adding voxels, painting in 3D, Aseprite) flattens that patch's layers. On faces, transparent pixels show the voxels' own colours (drawn faded over a checkerboard, so transparency is always visible; the toolbar turns them off), cells with no face to paint are hatched; on planes transparent pixels remove planes and painting adds them. Cells with no face can't be painted. In Pixel mode the menus become File · Edit · Select · Layer · View · Help, and right-clicking with the Select tool opens the same selection items. Open Pixel tabs and how they're split are saved in the `.mvox` and reopen with it.
- **Projection painting:** paint a whole side of an object as one image (View › Paint Whole Side, the Tools column, right-click a face › Paint Whole … Side, or the side buttons when picking a surface). Each pixel lands on the first face seen from that side, across steps, holes and separate parts; deeper faces are shaded on the canvas so the shape reads (toggle it with the toolbar button or View › Shade Projection Depth to see the true colours). Like any tab it has layers, and it's saved with the document.
- **Selections and transforms**, as in Aseprite: Select (M) drags a rectangle, Lasso (Q) draws around pixels, Magic Wand (W) takes a colour (connected or everywhere, from the layer or all layers). Shift adds to the selection, Alt subtracts, both intersect; Ctrl+Shift+I inverts. The selection stays visible with every tool and limits drawing and fills to it; the selection tools show handles on it. Drag inside to move the pixels (Ctrl drags a copy, Shift keeps to one axis), drag a handle to scale them (Shift keeps the proportions, Alt scales from the centre) or just outside a corner to turn them (Shift snaps to 15°; RotSprite keeps pixel-art lines clean, or Fast for plain nearest neighbour, in Properties); arrows nudge (Shift: 8 px). Moved, pasted or transformed pixels float until Enter or a click elsewhere applies them; Esc puts everything back as it was, Delete removes them. While floating they're shown whole, past the canvas edge and over cells with no face (faintly hatched, as those pixels won't stay), and every scale or turn resamples the original pixels, so nothing degrades. Edit has Cut / Copy / Paste (Ctrl+X / C / V, across tabs; a paste lands where it was copied from if that's in view, otherwise in the middle of the view), Clear (Del), Flip (Shift+H / Shift+V), Rotate (90° Alt+R, Alt+Shift+R the other way, 180°), Shift (roll with wrap-around) and Transform (Ctrl+T: float the selection, or the whole layer, for handles). Select has Select All (Ctrl+A), Deselect (Ctrl+D) and Reselect (Ctrl+Shift+D); Layer has New (Ctrl+Shift+N), Duplicate (Ctrl+J), Delete, Merge Down (Ctrl+E) and Flatten.
- **Ruler** (R): drag to measure between pixel corners; it shows width × height, length and angle in pixels, and the same in metres from the voxel scale. Shift snaps to 45°; drag an end or the line to adjust; Esc or right-click clears it.
- **Recolouring**, as in Aseprite (Edit menu or right-click): Replace Colour (Shift+R; click the canvas to pick the colour to replace, right-click for the new one, with a tolerance), Invert Colours (Ctrl+I, per channel), Adjustments › Brightness / Contrast, Hue / Saturation (Ctrl+U, with Colorize) and Posterize, and FX › Outline (outside or inside, plus or square), Despeckle (median) and Snap to Palette. Each opens a small window and shows the result live on the canvas and the model while you change it; it only touches the selection (or the whole active layer with none). Enter or OK keeps it as one undo step, Esc or Cancel puts the layer back; settings are remembered.
- **Edit in Aseprite:** right-click a plane or a flat surface and choose Edit in Aseprite. The connected patch opens as an image, one pixel per cell, as seen from where you clicked and turned to match the camera (to the nearest 90°), and every save in Aseprite updates the model live (one undo step per save). Transparent pixels remove planes or reset painted faces; painting outside a patch of planes adds planes, which is handy for cut-outs like leaves. Aseprite is found on PATH, in Steam or in the usual install folders, or set its path in Preferences. The status bar shows live links; click there to stop them.
- Colours: primary and secondary chips (X swaps them) with an eyedropper button (I), the document palette, and the colour picker. Alt+click picks a colour with any colour tool.
- **Palette**, Aseprite style: left-click a swatch for the primary colour, right-click for the secondary (both are marked on their swatches), Shift+click to select a range, drag to reorder; add the primary colour, replace or remove entries; Shift+[ and Shift+] step through it. The menu has presets (PICO-8, DawnBringer 16, Sweetie 16, Endesga 32), loading GIMP `.gpl`, Lospec `.hex`, JASC `.pal` or an image's colours, saving `.gpl` / `.hex`, sorting by hue, lightness or saturation, and removing duplicates. **Document colours** below it lists every colour the model uses, most used first, and its + adds the missing ones to the palette. Palette edits are undoable and saved with the document.

### Selecting and moving

- **Select** (V) clicks or box-selects objects; **M** box-selects voxels. Shift adds, Ctrl removes. Without X-ray the box takes only the voxels you can see; with X-ray (Z) everything inside it.
- **G** moves the selection with the pointer: X / Y / Z lock an axis, Shift+X / Y / Z a plane, typed numbers give an exact distance; click or Enter confirms, Esc or right-click cancels.
- **R** rotates it in 90° steps by circling the mouse (X / Y / Z pick the axis, or type degrees). Shift+R, Alt+R and Ctrl+Shift+R turn a quarter about Z, X and Y; Properties also flips.
- **The gizmo** on the selection does the same with a drag: arrows for an axis, squares for a plane, the centre for free movement, rings to turn.
- Shift+D duplicates selected voxels and moves the copy. Painted faces travel with their voxels, and undo restores the selection too.
- **Separate** (Shift+P, Object menu, right-click, or Properties) rips the selected voxels out into a new object, in place; **Copy to New Object** (Ctrl+Shift+P) keeps the originals. Painted faces come along, the new object is selected with its voxels still selected so G moves it right away, and an object left empty is removed.
- **Split Loose Parts** (Alt+P, Object menu or right-click) breaks each selected object into one object per disconnected piece (voxels touching face to face stay together). The biggest piece keeps the object's name and origin; the others become "… part 1", "… part 2" in place, with their painted faces and any planes touching them.
- **Stray voxels** are flagged automatically: tiny loose bits (up to 4 voxels by default) away from the rest of their object, like a slip of the brush, get a pulsing ring that shows through the model, and an arrow at the edge of the view when they're off screen. A banner at the bottom counts them, with **Select** (selects and frames them) and **Delete**; both are in the Object menu too. The size limit and the highlight are in Preferences and View.
- **Centre on floor** (Properties › Place with the Select tool, Object › Centre on Origin & Floor, the toolbar, or Shift+D with objects selected) stands the object on the ground, centred on the origin, which is where game engines put its pivot. Several selected objects move together and keep their arrangement.
- **Origin** (pivot): select voxels and press Ctrl+Alt+O (or Properties › Origin › Centre / Bottom, Object › Set Origin to Selection, right-click) to put the object's origin in the middle of them, or the middle of their bottom; with objects selected it goes to the object's middle. A crosshair marks it, the gizmo sits on it, rotate and flip turn the object about it, and the glTF export (and the Godot importer) places the model's node there, overriding the export pivot. Clear Origin goes back to the export setting.

### Viewing

- Perspective or orthographic, view presets on the axis gizmo, framing, and orbit / pan / zoom on the middle button with any tool.
- **Fly camera**, as in Godot: hold the right button and move the mouse to look around; W A S D move along the view, Q / E go down and up, Shift is faster and Alt slower, and the wheel sets the speed (shown at the bottom, remembered). A right-click without dragging still opens the menu. Preferences › Right drag switches back to orbiting (and right-click erasing with Build and Plane).
- **X-ray** (Z) draws models see-through, for sketching or selecting behind faces.
- **Quick tools pie** (Q): hold Q, flick toward a tool and let go, or tap Q and click one; 1–8 pick directly.
- The status bar shows the triangles the current export settings would produce.

### Documents and export

- Tabs, autosave, crash recovery, atomic saves with an optional backup, recent files, and a single instance that opens files handed to it.
- **glTF export:** GLB, self-contained `.gltf`, or `.gltf` + `.bin` + `.png`; greedy meshing; a UV atlas where single-coloured quads share one texel, identical patterns are stored once and islands are skyline-packed (padding and power-of-two sizes optional), or vertex colours; pivot at the bottom centre, the centre or the world origin, or each object's own origin when one is set.
- **Turnaround videos** (File ▸ Render Turnaround…): the model spinning a full turn as a WebM (VP9) or a looping animated WebP (lossy, or lossless at quality 100), with an alpha channel on a transparent background, or over a colour or an HDRI. Light it with the studio light or an equirectangular `.hdr` / `.exr` HDRI (diffuse image-based lighting, turnable, with exposure); the HDRI turns with the camera, so the background holds still while the light sweeps across the model. In scenes with several objects it renders the whole scene or just the selected objects. The model spins around its centre of mass (so lopsided models don't wobble) or the middle of its bounding box. Size, length, frame rate, zoom (closer than the automatic fit), elevation, start angle, direction, orthographic and voxel edges are options, the framing fits the model all the way round, and a live preview scrubs through the turn. Rendering runs in the background with a progress bar. Encoding uses libvpx and libwebp (part of the Flatpak runtime and most Linux systems).
- **`.mvox`** is a zip with the document as JSON, run-length encoded objects (voxels, planes, painted faces) and a preview image.

### Godot

The addon in [`godot/addons/mtzd_voxel`](godot/addons/mtzd_voxel) imports
`.mvox` files directly, the way Godot imports `.blend` files: drop `.mvox`
documents into the project and they become scenes, re-imported every time
you save them in mtzdVoxel. It can apply your own material or shader
(filling in the texture atlas, or using vertex colours for triplanar shaders)
and generate collision shapes. Right-clicking a CSG shape in the scene tree
turns the CSG result into a new `.mvox` to carry on modelling from, replacing
the CSG nodes in the scene. See [its README](godot/addons/mtzd_voxel/README.md).

### Finding things

Press **Ctrl+K** for quick actions: every command and tool, found by name or
by the names other apps use. Typing "marquee" finds Box Select, "push pull"
Build Up, and "see through" X-ray.

## Command line

    mtzd-voxel [FILE …]                          open files (each in a tab)
    mtzd-voxel --new-window [FILE …]             don't hand the files to a running instance
    mtzd-voxel --export IN.mvox OUT.glb|OUT.gltf [OPTIONS]  convert to glTF without a window
    mtzd-voxel --voxelize IN.obj OUT.mvox [--vpm N] [--name NAME]  fill a mesh with voxels
    mtzd-voxel --thumbnail IN|- OUT|- [SIZE]     PNG preview (CPU only)
    mtzd-voxel --turnaround OUT.webm|OUT.webp FILE [OPTIONS]  render a turnaround without a window
    mtzd-voxel --install-desktop                 register launcher, icons, MIME type, thumbnailer
    mtzd-voxel --write-icons DIR                 write the hicolor icon set (packaging)
    mtzd-voxel --screenshot OUT.png [FILE] [--size WxH] [--scale S] [--frames N]
    mtzd-voxel --script SCRIPT [FILE] [--size WxH] [--scale S]

`--screenshot` and `--script` render the UI offscreen without opening a
window, which is handy for tests and documentation. The script commands are
listed at the top of [`src/headless.rs`](src/headless.rs); `wclick` /
`wdrag` take world voxel coordinates.

`--export` writes the format given by the output's extension and prints the
object and triangle count. Options: `--vertex-colors`, `--no-greedy`,
`--pivot origin|bottom|center`, `--merge`, `--include-hidden`, `--padding`,
`--power-of-two`, and `--separate` (`.gltf` + `.bin` + `.png`). It exits with 0 on success, 1 if the export
failed, and 2 on a usage error. From the Flatpak, use
`flatpak run pro.mtzd.MtzdVoxel --export …`.

`--turnaround` options: `--size WxH`, `--seconds S`, `--fps N`, `--quality 1-100`, `--spin mass|bounds`, `--zoom X` (1 fits the model, 2 is twice as close),
`--pitch DEG`, `--yaw DEG`, `--clockwise`, `--ortho`, `--edges`, `--hdri FILE`,
`--rotation DEG`, `--exposure EV`, `--studio-light`,
`--background transparent|hdri|RRGGBB`, and `--still N` to write frame N as a PNG instead.

None of the headless modes (`--export`, `--thumbnail`, `--screenshot`,
`--script`) write settings, recent files or autosaves.

## Data locations

| What | Native | Flatpak |
|---|---|---|
| Settings, recent files, autosaves | `~/.local/share/mtzd-voxel/` | `~/.var/app/pro.mtzd.MtzdVoxel/data/mtzd-voxel/` |

## Development

    cargo test                                                   # unit and UI-driver tests
    cargo test --release perf_probe -- --ignored --nocapture     # meshing and extrude timings
    cargo test --release atlas_report -- --ignored --nocapture   # UV atlas packing report

The viewport is a wgpu renderer inside egui: chunk meshes are packed 8-byte
faces expanded into quads on the GPU (vertex pulling), with baked ambient
occlusion, voxel edge lines, an analytic ground grid and 4× MSAA.

Every push to main is built by GitHub Actions (`.github/workflows/build.yml`):
Linux tarballs and AppImages, Flatpaks, and a Windows zip and installer, each
smoke-tested headlessly with `packaging/smoke.mvox`. Actions › Release › Run
workflow publishes the newest successful build. Packaging files live in
[`packaging/`](packaging/).

App id `pro.mtzd.MtzdVoxel` · MIME type `application/x-mtzdvoxel`

## License

mtzdVoxel is released under the [MIT License](LICENSE).

It's built on many open-source crates, all under MIT-compatible licences
(MIT, Apache-2.0, BSD, ISC, Zlib and similar). The binary also embeds egui's
default fonts (SIL Open Font License and Ubuntu Font Licence) and the
Phosphor icons (MIT), which keep their own authors' licences.
