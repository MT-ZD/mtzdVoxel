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

### Scale and orientation

- Voxels per meter per document (welcome screen presets, the title-bar menu or Properties › Scale); lengths show in m / cm / mm.
- **Z up**, Blender style: X red, Y green (into the front view), Z blue and vertical, in the viewport, the axis gizmo, fields and keys. glTF exports stay Y-up as the format requires.
- **Size reference:** a translucent 1.8 m humanoid or two stacked 1 m cubes, never edited or exported. Shift+H toggles it; click it with the Select tool, then drag it, press G or use the gizmo.

### Building

- **Brushes:** Build, Erase, Paint and Plane with cube, sphere, cylinder and diamond tips, sizes 1–64 and X / Y / Z mirroring. Strokes follow the surface as it was when they started, so they never pile up toward the camera or dig in while you hold still. Right-click erases with Build and Plane.
- **Build Up** (U): click a face and the flat patch of connected faces of the same colour grows by a layer, each column in its face's colour. Drag outward for more layers or inward to dig; right-click removes a layer. Hovering previews the layer.
- **Planes:** zero-thickness, voxel-sized squares on grid lines, facing the clicked face or a fixed X / Y / Z direction. A plane laid flat on a voxel face replaces that face. They render and export double-sided.
- **Objects:** several voxel objects per document, merged, hidden, locked, flipped, rotated, hollowed or centred on the origin.

### Sketches and constraints

- **Sketch mode:** pick a sketch tool, click where the sketch starts and press X, Y or Z for its plane. The tool column and keys switch to the sketch: V edit shapes, R / C / P rectangle, circle, polygon, E extrude, F look at it, Esc back out.
- **Drawing, CAD style:** click to start a rectangle or circle, then click again to place it, or type its size first (width, Tab, height; or the diameter) in voxels, `m`, `cm` or `mm` and press Enter. Typed sizes become dimensions. Dragging it out in one motion works too; polygons take a click per corner.
- Shapes have CAD handles (corners, edges, centres, radius, vertices; dragging an edge's middle adds a corner) and numeric fields named after the world axes. Overlapping profiles cut holes.
- **Constraints:** click handles to pick points and edges, then D dimension (lengths, distances, rectangle sizes, diameters), A align, O coincident or concentric, L lock, = equal, M midpoint, plus parallel and perpendicular. Type a dimension's value in voxels, `m`, `cm` or `mm`, or double-click it later. Dragging and typing go through the solver; the degrees of freedom left show in Properties and fully constrained shapes turn green.
- **Extrude:** drag the arrow or type a depth, then Add, Cut, Paint, Plane (fill the profile with planes) or Walls (planes along the outline).

### Painting

- Paint whole voxels or single faces; the brush previews its colour on the model before you click.
- Fill (K) recolours the connected area of one colour, with a preview of what it will change.
- The colour picker stays open next to primary and secondary chips (X swaps them), with an eyedropper button (I) and the document palette. Alt+click picks a colour with any colour tool.

### Selecting and moving

- **Select** (V) clicks or box-selects objects; **M** box-selects voxels. Shift adds, Ctrl removes. Without X-ray the box takes only the voxels you can see; with X-ray (Z) everything inside it.
- **G** moves the selection with the pointer: X / Y / Z lock an axis, Shift+X / Y / Z a plane, typed numbers give an exact distance; click or Enter confirms, Esc or right-click cancels.
- **R** rotates it in 90° steps by circling the mouse (X / Y / Z pick the axis, or type degrees). Shift+R, Alt+R and Ctrl+Shift+R turn a quarter about Z, X and Y; Properties also flips.
- **The gizmo** on the selection does the same with a drag: arrows for an axis, squares for a plane, the centre for free movement, rings to turn.
- Shift+D duplicates selected voxels and moves the copy. Painted faces travel with their voxels, and undo restores the selection too.

### Viewing

- Perspective or orthographic, view presets on the axis gizmo, framing, and orbit / pan / zoom on the middle and right buttons with any tool.
- **X-ray** (Z) draws models see-through, for sketching or selecting behind faces.
- **Quick tools pie** (Q): hold Q, flick toward a tool and let go, or tap Q and click one; 1–8 pick directly.
- The status bar shows the triangles the current export settings would produce.

### Documents and export

- Tabs, autosave, crash recovery, atomic saves with an optional backup, recent files, and a single instance that opens files handed to it.
- **glTF export:** GLB, self-contained `.gltf`, or `.gltf` + `.bin` + `.png`; greedy meshing; a UV atlas where single-coloured quads share one texel, identical patterns are stored once and islands are skyline-packed (padding and power-of-two sizes optional), or vertex colours; pivot at the bottom centre, the centre or the world origin.
- **`.mvox`** is a zip with the document as JSON, run-length encoded objects (voxels, planes, painted faces) and a preview image.

### Godot

The addon in [`godot/addons/mtzd_voxel`](godot/addons/mtzd_voxel) imports
`.mvox` files directly, the way Godot imports `.blend` files: drop `.mvox`
documents into the project and they become scenes, re-imported every time
you save them in mtzdVoxel. It can apply your own material or shader
(filling in the texture atlas, or using vertex colours for triplanar shaders)
and generate collision shapes. See [its README](godot/addons/mtzd_voxel/README.md).

### Finding things

Press **Ctrl+K** for quick actions: every command and tool, found by name or
by the names other apps use. Typing "marquee" finds Box Select, "push pull"
Build Up, and "see through" X-ray.

## Command line

    mtzd-voxel [FILE …]                          open files (each in a tab)
    mtzd-voxel --new-window [FILE …]             don't hand the files to a running instance
    mtzd-voxel --export IN.mvox OUT.glb|OUT.gltf [OPTIONS]  convert to glTF without a window
    mtzd-voxel --thumbnail IN|- OUT|- [SIZE]     PNG preview (CPU only)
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
