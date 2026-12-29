//! Application state, tools and document lifecycle. Layout lives in `ui`,
//! actions in `commands`, viewport interaction in `viewport`, voxel
//! operations in `tools` and `sketch`, platform glue in `platform`.

use std::path::PathBuf;

use egui_phosphor::regular as icon;
use glam::{DVec2, IVec3, Vec3};

use crate::camera::Camera;
use crate::document::{Document, History, Object, Rgba};
use crate::mesher::MeshCache;
use crate::platform::Platform;
use crate::sketch::{Extrude, SketchPlane};
use crate::tools::Brush;
use crate::ui::UiState;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Select,
    Build,
    BuildUp,
    QuickSketch,
    Erase,
    Paint,
    Fill,
    Picker,
    Plane,
    SketchSelect,
    SketchRect,
    SketchCircle,
    SketchPolygon,
    Extrude,
    Orbit,
}

impl Tool {
    pub fn icon(self) -> &'static str {
        match self {
            Tool::Select => icon::CURSOR,
            Tool::Build => icon::CUBE,
            Tool::BuildUp => icon::STACK_PLUS,
            Tool::QuickSketch => icon::SELECTION_PLUS,
            Tool::Erase => icon::ERASER,
            Tool::Paint => icon::PAINT_BRUSH,
            Tool::Fill => icon::PAINT_BUCKET,
            Tool::Picker => icon::EYEDROPPER,
            Tool::Plane => icon::SQUARE_HALF,
            Tool::SketchSelect => icon::CURSOR_CLICK,
            Tool::SketchRect => icon::RECTANGLE,
            Tool::SketchCircle => icon::CIRCLE,
            Tool::SketchPolygon => icon::POLYGON,
            Tool::Extrude => icon::ARROW_FAT_LINE_UP,
            Tool::Orbit => icon::ARROWS_CLOCKWISE,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tool::Select => "Select & Move",
            Tool::Build => "Build",
            Tool::BuildUp => "Build Up",
            Tool::QuickSketch => "Quick Sketch",
            Tool::Erase => "Erase",
            Tool::Paint => "Paint",
            Tool::Fill => "Fill",
            Tool::Picker => "Eyedropper",
            Tool::Plane => "Plane",
            Tool::SketchSelect => "Edit Shapes",
            Tool::SketchRect => "Sketch Rectangle",
            Tool::SketchCircle => "Sketch Circle",
            Tool::SketchPolygon => "Sketch Polygon",
            Tool::Extrude => "Extrude",
            Tool::Orbit => "Orbit",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Tool::Select => "Click or drag a box to select · G moves (X / Y / Z lock) · Drag the gizmo arrows / squares · Right-drag orbits",
            Tool::Build => "Click or drag to add voxels · Ctrl+click erases · Hold the right button to fly (W A S D) · The stroke stays on the layer it started on · [ and ] change the size",
            Tool::BuildUp => "Click a face to add a layer on the connected same-coloured faces · Drag outward for more layers, inward to dig · Right-click removes a layer",
            Tool::QuickSketch => "Click a corner on a face or the ground, then the opposite corner (or drag) · Then move to raise it in layers (into the face digs), click to apply · Shift: square · Type the height · Esc cancels",
            Tool::Erase => "Click or drag to remove voxels or planes · A stroke stays on the layer it starts on · [ and ] change the size",
            Tool::Paint => "Click or drag to recolour voxels, single faces or planes · Shift+click paints a straight line from the last stroke · [ and ] change the size",
            Tool::Fill => "Click to recolour the connected area of the same colour; Shift+click replaces that colour everywhere in the object",
            Tool::Picker => "Click a voxel or plane to pick its colour (once, then back to the previous tool)",
            Tool::Plane => "Click or drag to draw zero-thickness planes · On a face or plane they lie flat on it · Ctrl+click erases · Hold the right button to fly (W A S D)",
            Tool::SketchSelect => "Click a point, line or circle to pick it (Shift adds), inside a shape to select it · Drag to move · O T D… constrain the picks · K construction · Del deletes",
            Tool::SketchRect => "Click a corner, then click the opposite one · Snaps to points and lines (they stay attached; Ctrl: no snap) · Or type the size (Tab: next side), Enter · Esc cancels",
            Tool::SketchCircle => "Click the centre, then click the edge · Snaps to points and lines (they stay attached; Ctrl: no snap) · Or type the diameter, Enter · Esc cancels",
            Tool::SketchPolygon => "Click where the sketch starts and press X, Y or Z · Then click corners (they snap to points and lines; Ctrl: no snap) · Click the first corner or Enter closes",
            Tool::Extrude => "Drag the arrow to set the depth · Drag elsewhere to orbit · Enter applies",
            Tool::Orbit => "Drag to orbit · Shift+drag pans · Scroll zooms · The middle button orbits with any tool",
        }
    }

    pub fn is_sketch(self) -> bool {
        matches!(self, Tool::SketchSelect | Tool::SketchRect | Tool::SketchCircle | Tool::SketchPolygon)
    }

}

/// A brush stroke in progress.
pub struct Stroke {
    /// What the stroke does: Build, Erase, Paint or Plane (a right-button
    /// stroke with Build or Plane erases).
    pub tool: Tool,
    pub button: egui::PointerButton,
    /// Object edited.
    pub obj: u64,
    /// Plane strokes stay on the grid line they started on.
    pub lock: Option<Lock>,
    /// The document when the stroke began: voxel strokes pick against it,
    /// so they follow the original surface (no stacking toward the camera,
    /// no digging while the button is held).
    pub base: Option<crate::document::Document>,
    /// Last stamped world cell.
    pub last: Option<IVec3>,
    /// Last pointer position (screen), for sampling the path.
    pub last_pos: Option<egui::Pos2>,
    /// World point of the last stamp (the centre of its face), where a
    /// Shift+click line continues from.
    pub last_point: Option<Vec3>,
    pub changed: usize,
}

/// A plane stroke's grid line `coord` on `axis`, found under the pointer
/// on the plane `axis = face`.
#[derive(Clone, Copy, Debug)]
pub struct Lock {
    pub axis: usize,
    pub coord: i32,
    pub face: f32,
    pub planes: bool,
}

pub enum Drag {
    None,
    Orbit,
    Pan,
    /// Flying the camera with the right button held (look, WASD / QE).
    Fly,
    Stroke(Stroke),
    /// Editing sketch shapes: a handle of one shape, or moving the
    /// selected shapes (`handle` None). `orig` are the shapes before.
    ShapeEdit { handle: Option<(usize, crate::sketch::Handle)>, start: DVec2, orig: Vec<(usize, crate::sketch::Shape)>, changed: bool },
    /// Pressing to start a rectangle / circle (a drag places it on release).
    Shape,
    /// Rubber-band voxel selection from screen point `start`.
    BoxSelect { start: egui::Pos2, mode: crate::voxel_select::SelMode },
    /// Build Up: `region` (local cells of one flat same-coloured face
    /// patch facing `dir`) grows by `layers` (negative digs in); `base` is
    /// the document before.
    /// Quick Sketch: a rectangle on a face, then its height.
    Quick(Box<crate::quick_sketch::Quick>),
    BuildUp { base: Box<crate::document::Document>, obj: u64, region: Vec<IVec3>, dir: usize, grab: Vec3, start: i32, layers: i32, button: egui::PointerButton },
    /// Moving the selection (G or the move gizmo).
    Grab(Box<crate::grab::Grab>),
    /// Turning the selection with a gizmo ring.
    Rotate(Box<crate::grab::Rotate>),
    /// Dragging the extrude arrow.
    /// Dragging an extrude arrow: `back` is the one against the normal
    /// (the second side, or the mirror of a symmetric extrusion).
    Extrude { start_depth: i32, grab: f32, back: bool },
}

/// A rectangle or circle being placed, CAD style: the first click set
/// `start`, the next click (or Enter) places it. `fields` hold typed sizes:
/// width and height for a rectangle, diameter for a circle.
#[derive(Clone, Debug)]
pub struct ShapeDraft {
    pub start: DVec2,
    pub fields: [String; 2],
    /// The field typing goes into.
    pub field: usize,
    /// Screen point of the first press (a drag places on release).
    pub press_at: egui::Pos2,
    /// What the first corner / centre snapped to (becomes a constraint).
    pub snap: Option<crate::constraints::Elem>,
}

/// Polygon under construction.
#[derive(Clone, Default)]
pub struct PolyDraft {
    pub pts: Vec<DVec2>,
    /// What each point snapped to (becomes a constraint).
    pub snaps: Vec<Option<crate::constraints::Elem>>,
}

/// The sketch the user is working on, and the shape being drawn.
#[derive(Clone, Default)]
pub struct SketchState {
    pub active: Option<u64>,
    pub poly: Option<PolyDraft>,
    /// Pointer position on the sketch plane (snapped).
    pub cursor: Option<DVec2>,
    /// Grid snapping step in voxels (0 = off).
    pub snap: f64,
    /// Where the next sketch starts (world point, on the grid). Choosing
    /// X / Y / Z puts the sketch plane through it.
    pub anchor: Option<Vec3>,
    /// Selected shapes of the active sketch (indices).
    pub selected: Vec<usize>,
    /// New shapes are drawn as construction.
    pub construction: bool,
    /// Shape (and handle) under the pointer with Edit Shapes.
    pub hover: Option<(usize, Option<crate::sketch::Handle>)>,
    /// Tool to return to when sketch mode ends.
    pub prev_tool: Option<Tool>,
    /// Rectangle / circle being placed.
    pub draft: Option<ShapeDraft>,
    /// Tab presses taken from egui while placing (they switch size fields
    /// instead of moving keyboard focus).
    pub draft_tabs: u32,
    /// Picked points, edges and circles (constraint targets).
    pub elems: Vec<crate::constraints::Elem>,
    /// Point / edge / circle under the pointer (prehighlight), or what the
    /// drawing cursor snapped to.
    pub hover_elem: Option<crate::constraints::Elem>,
    /// What the drawing cursor snapped to (a point, edge or circle).
    pub snap_to: Option<crate::constraints::Elem>,
    /// The element the last press landed on (a click picks it).
    pub press_elem: Option<crate::constraints::Elem>,
    /// Constraint tool: pressed with nothing fitting picked, each click
    /// picks until the constraint can be made; stays until Esc.
    pub con_tool: Option<crate::constraints::Kind>,
    /// Selected and hovered constraint (index in the active sketch).
    pub con_sel: Option<usize>,
    pub con_hover: Option<usize>,
    /// Dimension being typed: (constraint index, text, just opened).
    pub dim_edit: Option<(usize, String, bool)>,
    /// Screen rectangles of constraint glyphs and dimension labels from the
    /// last frame (for hovering and clicking).
    pub glyphs: Vec<(usize, egui::Rect)>,
    /// Degrees-of-freedom analysis, cached by sketch content.
    pub dof: Option<(u64, crate::constraints::Dof)>,
}

pub struct App {
    pub egui_ctx: egui::Context,
    pub doc_uid: u64,
    pub tabs: Vec<crate::tabs::DocTab>,
    pub tab: usize,
    pub doc: Document,
    pub history: History,
    pub meshes: MeshCache,
    pub stray: crate::stray::Cache,
    /// Selected objects; the first is the active one.
    pub selected: Vec<u64>,
    pub camera: Camera,
    pub view_ready: bool,
    pub file_path: Option<PathBuf>,
    pub dirty: bool,

    pub tool: Tool,
    pub sketch_tool: Tool,
    /// The tool to return to after a one-shot eyedropper pick.
    pub picker_return: Option<Tool>,
    pub drag: Drag,
    pub primary: Rgba,
    pub secondary: Rgba,
    pub brush: Brush,
    /// Planes drawn on a voxel face sit this many voxels out.
    pub plane_lift: i32,
    /// Plane tool direction: normal axis 0/1/2, None follows the clicked face.
    pub plane_axis: Option<u8>,
    /// Paint and Fill work on single faces instead of whole voxels.
    pub paint_faces: bool,
    /// Quick Sketch paints the surface instead of building.
    pub quick_paint: bool,
    /// Fill recolours the connected region (true) or every match of the
    /// clicked colour in the object (replace colour). Shift flips it.
    pub fill_contiguous: bool,
    /// Self-update from GitHub Releases (Windows CI builds).
    pub updater: crate::update::Updater,
    /// Triangle counts for the status bar.
    pub tris: crate::tri_stats::TriStats,
    /// The size reference is selected (G / the gizmo move it).
    pub ref_selected: bool,
    /// Select tool works on voxels instead of objects.
    pub select_voxels: bool,
    /// Selected voxels: (object, local cell).
    pub vox_sel: Vec<(u64, IVec3)>,
    /// Bumped whenever the voxel selection changes (highlight cache).
    pub vox_sel_rev: u64,
    pub extrude: Extrude,
    pub sketch: SketchState,

    /// Hovered surface: (object, world hit). `None` over empty space.
    pub hover: Option<crate::viewport::Pick>,
    pub viewport_rect: egui::Rect,
    pub toast: Option<(String, f64)>,
    pub now: f64,
    /// Frame timing for the status bar (MTZD_PERF=1).
    pub perf: Option<crate::ui::statusbar::Perf>,
    /// Patches open in Aseprite, read back when saved there.
    pub aseprite: Vec<crate::aseprite::Link>,
    pub aseprite_polled: f64,
    /// Where the last Paint stroke ended (object, world point): Shift+click
    /// paints a straight line from there.
    pub last_paint: Option<(u64, Vec3)>,
    /// Model or Pixel mode, and the Pixel mode's state.
    pub mode: crate::pixel::Mode,
    pub pixel: crate::pixel::Session,
    pub last_title: String,
    pub ui: UiState,
    pub settings: crate::settings::Settings,
    pub settings_saved: crate::settings::Settings,
    pub settings_last_save: f64,
    pub platform: Platform,
    pub session: crate::session::Session,
    pub renaming: Option<(u64, String)>,
    pub pending_cmd: Option<crate::commands::Cmd>,
    /// Ghost previews (brush, extrusion), rebuilt when their inputs change.
    pub ghosts: crate::viewport::Ghosts,
    /// Chunks meshed last frame (status bar / benchmarks).
    pub last_meshed: usize,
}

impl App {
    pub fn new(ctx: egui::Context, file: Option<PathBuf>) -> Self {
        let mut app = App {
            egui_ctx: ctx,
            doc_uid: crate::tabs::next_uid(),
            tabs: vec![Default::default()],
            tab: 0,
            doc: Document::new(16),
            history: History::default(),
            meshes: MeshCache::default(),
            stray: Default::default(),
            selected: Vec::new(),
            camera: Camera::default(),
            view_ready: false,
            file_path: None,
            dirty: false,
            tool: Tool::Build,
            sketch_tool: Tool::SketchRect,
            picker_return: None,
            drag: Drag::None,
            primary: Rgba::from_hex("ef7d57").unwrap(),
            secondary: Rgba::from_hex("94b0c2").unwrap(),
            brush: Brush::default(),
            plane_lift: 0,
            plane_axis: None,
            paint_faces: false,
            quick_paint: false,
            fill_contiguous: true,
            updater: Default::default(),
            tris: Default::default(),
            ref_selected: false,
            select_voxels: false,
            vox_sel: Vec::new(),
            vox_sel_rev: 0,
            extrude: Extrude::default(),
            sketch: SketchState { snap: 1.0, ..Default::default() },
            hover: None,
            viewport_rect: egui::Rect::NOTHING,
            toast: None,
            now: 0.0,
            perf: std::env::var_os("MTZD_PERF").map(|_| Default::default()),
            aseprite: Vec::new(),
            aseprite_polled: 0.0,
            last_paint: None,
            mode: Default::default(),
            pixel: Default::default(),
            last_title: String::new(),
            ui: UiState::default(),
            settings: Default::default(),
            settings_saved: Default::default(),
            settings_last_save: 0.0,
            platform: Platform::none(),
            session: Default::default(),
            renaming: None,
            pending_cmd: None,
            ghosts: Default::default(),
            last_meshed: 0,
        };
        app.select_default_object();
        if let Some(f) = file {
            app.open_path(f);
        }
        app
    }

    pub fn notify(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), self.now));
    }

    /// Remember the document before an edit (undo step).
    pub fn checkpoint(&mut self, label: &str) {
        self.history.push(label, &self.doc, &self.selected, &self.vox_sel);
        self.dirty = true;
    }

    pub fn undo(&mut self) {
        if let Some(s) = self.history.undo.pop() {
            let cur = std::mem::replace(&mut self.doc, s.doc);
            let sel = std::mem::replace(&mut self.selected, s.selected);
            let vox = std::mem::replace(&mut self.vox_sel, s.vox_sel);
            self.vox_sel_rev += 1;
            self.history.redo.push(crate::document::Snapshot { label: s.label.clone(), doc: cur, selected: sel, vox_sel: vox });
            self.after_history(&format!("Undo {}", s.label));
        }
    }

    pub fn redo(&mut self) {
        if let Some(s) = self.history.redo.pop() {
            let cur = std::mem::replace(&mut self.doc, s.doc);
            let sel = std::mem::replace(&mut self.selected, s.selected);
            let vox = std::mem::replace(&mut self.vox_sel, s.vox_sel);
            self.vox_sel_rev += 1;
            self.history.undo.push(crate::document::Snapshot { label: s.label.clone(), doc: cur, selected: sel, vox_sel: vox });
            self.after_history(&format!("Redo {}", s.label));
        }
    }

    /// Jump to history entry `n` (0 = oldest) by undoing / redoing.
    pub fn history_goto(&mut self, n: usize) {
        while self.history.undo.len() > n {
            self.undo();
        }
        while self.history.undo.len() < n && self.history.can_redo() {
            self.redo();
        }
    }

    fn after_history(&mut self, msg: &str) {
        self.drag = Drag::None;
        self.sketch.poly = None;
        self.sketch.draft = None;
        self.selected.retain(|id| self.doc.get(*id).is_some());
        if self.selected.is_empty() {
            self.select_default_object();
        }
        if self.sketch.active.is_some_and(|id| self.doc.sketch(id).is_none()) {
            self.sketch.active = None;
        }
        self.dirty = true;
        self.notify(msg.to_string());
    }

    pub fn active(&self) -> Option<&Object> {
        self.selected.first().and_then(|id| self.doc.get(*id))
    }

    pub fn active_id(&self) -> Option<u64> {
        self.selected.first().copied().filter(|id| self.doc.get(*id).is_some())
    }

    pub fn select_default_object(&mut self) {
        self.selected = self.doc.objects.last().map(|o| vec![o.id]).unwrap_or_default();
    }

    /// The object new voxels go into: the active one when it is editable,
    /// else a new object.
    pub fn target_object(&mut self) -> u64 {
        if let Some(o) = self.active().filter(|o| o.visible && !o.locked) {
            return o.id;
        }
        let id = self.doc.alloc_id();
        let name = self.doc.fresh_name("Object");
        self.doc.objects.push(Object::new(id, name));
        self.selected = vec![id];
        id
    }

    pub fn set_tool(&mut self, t: Tool) {
        self.ui.surface_pick = false;
        if t != self.tool && matches!(self.drag, Drag::Quick(_)) {
            self.quick_finish(true);
        }
        if t == self.tool {
            // Pressing the eyedropper again cancels it.
            if t == Tool::Picker {
                self.cancel_picker();
            }
            return;
        }
        // The eyedropper is one-shot: remember where to go back to.
        if t == Tool::Picker {
            self.picker_return = Some(self.tool);
        } else {
            self.picker_return = None;
        }
        // Sketch mode: remember where we came from; leaving it for another
        // tool (other than Extrude) finishes the sketch.
        if t.is_sketch() && !self.tool.is_sketch() && self.tool != Tool::Extrude {
            self.sketch.prev_tool = Some(self.tool);
        }
        if self.tool.is_sketch() && !t.is_sketch() && t != Tool::Extrude {
            self.finish_sketch();
        }
        self.sketch.poly = None;
        self.sketch.con_tool = None;
        self.sketch.draft = None;
        if t.is_sketch() && t != Tool::SketchSelect {
            self.sketch_tool = t;
        }
        if t == Tool::Extrude && self.sketch.active.is_none() {
            // Extrude the most recent visible sketch.
            self.sketch.active = self.doc.sketches.iter().rev().find(|s| s.visible && !s.shapes.is_empty()).map(|s| s.id);
        }
        self.tool = t;
    }

    /// Leave the one-shot eyedropper for the tool it was started from.
    pub fn cancel_picker(&mut self) {
        if self.tool == Tool::Picker {
            let back = self.picker_return.take().filter(|t| *t != Tool::Picker).unwrap_or(Tool::Build);
            self.set_tool(back);
        }
    }

    pub fn doc_name(&self) -> String {
        crate::tabs::doc_name(self.file_path.as_ref())
    }

    /// Start a new sketch on `plane` and make it active.
    pub fn new_sketch(&mut self, plane: SketchPlane) -> u64 {
        let id = self.doc.alloc_id();
        let n = self.doc.sketches.len() + 1;
        let name = (n..).map(|i| format!("Sketch {i}")).find(|s| !self.doc.sketches.iter().any(|k| &k.name == s)).unwrap();
        self.doc.sketches.push(crate::sketch::Sketch { id, name, plane, shapes: Vec::new(), visible: true, constraints: Vec::new(), construction: Vec::new() });
        self.sketch.active = Some(id);
        id
    }

    /// Put the sketch plane through the anchor point, facing `axis`
    /// (0 X, 1 Y, 2 Z). Re-orients a sketch that has no shapes yet.
    pub fn choose_sketch_axis(&mut self, axis: u8) {
        let Some(anchor) = self.sketch.anchor else {
            self.notify("Click a face or the ground first: that point is where the sketch plane goes");
            return;
        };
        let plane = SketchPlane { axis, offset: anchor[axis as usize].round() as i32 };
        let name = format!("{} ({})", crate::axes::plane_name(axis as usize), crate::axes::name(axis as usize));
        match self.sketch.active.and_then(|id| self.doc.sketch(id)).map(|s| (s.id, s.shapes.is_empty())) {
            Some((id, true)) => {
                if let Some(s) = self.doc.sketch_mut(id) {
                    s.plane = plane;
                }
            }
            Some((_, false)) => {
                self.notify("Finish this sketch (Esc) before choosing another plane");
                return;
            }
            None => {
                self.checkpoint("New Sketch");
                self.new_sketch(plane);
            }
        }
        self.notify(format!("Sketching on the {name} — drag to draw"));
    }

    /// Leave sketch mode: finish the sketch and go back to the tool used
    /// before it.
    pub fn exit_sketch_mode(&mut self) {
        let back = self.sketch.prev_tool.take().filter(|t| !t.is_sketch() && *t != Tool::Extrude).unwrap_or(Tool::Select);
        self.finish_sketch();
        self.set_tool(back);
    }

    /// Edit an existing sketch: make it active and enter sketch mode.
    pub fn edit_sketch(&mut self, id: u64) {
        if self.sketch.active != Some(id) {
            self.finish_sketch();
        }
        self.sketch.active = Some(id);
        if let Some(s) = self.doc.sketch_mut(id) {
            s.visible = true;
        }
        self.set_tool(Tool::SketchSelect);
    }

    /// Stop drawing into the active sketch (it stays in the document).
    pub fn finish_sketch(&mut self) {
        self.sketch.poly = None;
        self.sketch.draft = None;
        self.sketch.anchor = None;
        self.sketch.selected.clear();
        self.clear_sketch_picks();
        if let Some(id) = self.sketch.active.take() {
            // An empty sketch isn't worth keeping.
            if self.doc.sketch(id).is_some_and(|s| s.shapes.is_empty()) {
                self.doc.sketches.retain(|s| s.id != id);
            }
        }
    }

    /// Apply the extrusion of the active sketch.
    pub fn apply_extrude(&mut self) {
        let Some(sk) = self.sketch.active.and_then(|id| self.doc.sketch(id)).cloned() else {
            self.notify("Draw a sketch first");
            return;
        };
        if sk.shapes.is_empty() {
            self.notify("The sketch is empty");
            return;
        }
        self.checkpoint(&format!("Extrude {}", self.extrude.mode.label()));
        let id = self.target_object();
        let color = self.primary.voxel();
        let ex = self.extrude;
        let n = {
            let o = self.doc.get_mut(id).unwrap();
            let off = o.offset;
            crate::sketch::apply(&mut o.vol, off, &sk, &ex, color)
        };
        if n == 0 {
            self.history.undo.pop();
            self.notify("Nothing changed");
            return;
        }
        if let Some(s) = self.doc.sketch_mut(sk.id) {
            s.visible = false;
        }
        self.sketch.active = None;
        self.sketch.selected.clear();
        self.sketch.anchor = None;
        // Leave sketch mode for the tool used before it.
        if self.tool == Tool::Extrude || self.tool.is_sketch() {
            self.tool = self.sketch.prev_tool.take().filter(|t| !t.is_sketch() && *t != Tool::Extrude).unwrap_or(Tool::Select);
        }
        self.notify(format!("{} {} cells", self.extrude.mode.label(), n));
    }

    // -----------------------------------------------------------------
    // View
    // -----------------------------------------------------------------

    /// Frame the selection, or everything.
    pub fn frame_view(&mut self, selection: bool) {
        let b = if selection { self.active().and_then(|o| o.world_bounds()) } else { None }.or_else(|| self.doc.bounds());
        match b {
            Some((lo, hi)) => self.camera.frame(lo.as_vec3(), hi.as_vec3()),
            None => {
                let m = self.doc.vpm as f32;
                self.camera.frame(Vec3::new(-m, 0.0, -m), Vec3::new(m, m, m));
            }
        }
    }

    // -----------------------------------------------------------------
    // Documents
    // -----------------------------------------------------------------

    /// Replace the active tab's document with a fresh one.
    pub fn set_document(&mut self, doc: Document, path: Option<PathBuf>) {
        self.leave_pixel_document();
        self.doc = doc;
        self.history = History::default();
        self.meshes = MeshCache::default();
        self.ghosts = Default::default();
        self.file_path = path;
        self.dirty = false;
        self.view_ready = false;
        self.drag = Drag::None;
        self.sketch = SketchState { snap: self.sketch.snap, ..Default::default() };
        self.select_default_object();
    }

    pub fn new_document(&mut self) {
        let vpm = self.ui.new_doc.vpm;
        self.set_document(Document::new(vpm), None);
    }

    pub fn open_dialog(&mut self) {
        let mut dlg = rfd::FileDialog::new().add_filter("mtzdVoxel document", &[crate::io::EXT]).add_filter("All files", &["*"]);
        if let Some(dir) = self.file_path.as_ref().and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        if let Some(p) = dlg.pick_file() {
            self.open_path(p);
        }
    }

    pub fn open_path(&mut self, path: PathBuf) {
        if let Some(i) = self.tab_with_path(&path) {
            self.switch_tab(i);
            return;
        }
        match crate::io::load(&path) {
            Ok(doc) => {
                self.tab_for_new();
                self.set_document(doc, Some(path.clone()));
                self.restore_pixel_tabs();
                crate::recent::push(&path);
                self.ui.welcome_open = false;
                self.notify(format!("Opened {}", path.display()));
            }
            Err(e) => self.notify(format!("Could not open {}: {e}", path.display())),
        }
    }

    pub fn save(&mut self, save_as: bool) {
        let path = match (&self.file_path, save_as) {
            (Some(p), false) => p.clone(),
            _ => {
                let name = format!("{}.{}", self.doc_name(), crate::io::EXT);
                match rfd::FileDialog::new().add_filter("mtzdVoxel document", &[crate::io::EXT]).set_file_name(name).save_file() {
                    Some(p) => p.with_extension(crate::io::EXT),
                    None => return,
                }
            }
        };
        self.save_to(&path);
    }

    pub fn save_to(&mut self, path: &std::path::Path) {
        if self.settings.keep_backup && path.exists() {
            let _ = std::fs::copy(path, path.with_extension("mvox~"));
        }
        let preview = crate::preview::render(&self.doc);
        self.store_pixel_tabs();
        match crate::io::save(&self.doc, path, preview.as_deref()) {
            Ok(()) => {
                self.file_path = Some(path.to_path_buf());
                self.dirty = false;
                crate::session::clear_own(self.doc_uid);
                crate::recent::push(path);
                self.notify(format!("Saved {}", path.display()));
            }
            Err(e) => self.notify(format!("Save failed: {e}")),
        }
    }

    /// Preset UI state from environment variables (headless screenshots).
    pub fn dev_setup(&mut self) {
        if let Ok(t) = std::env::var("MTZD_TOOL") {
            if let Some(tool) = crate::commands::tool_by_name(&t) {
                self.set_tool(tool);
            }
        }
        if let Ok(t) = std::env::var("MTZD_TAB") {
            let groups = crate::ui::studio::GROUPS;
            for (g, tabs) in groups.iter().enumerate() {
                if let Some(i) = tabs.iter().position(|n| n.eq_ignore_ascii_case(&t)) {
                    self.ui.tab[g] = i;
                    self.ui.collapsed[g] = false;
                }
            }
        }
        if std::env::var("MTZD_WELCOME").is_ok() && self.history.undo.is_empty() {
            self.ui.welcome_open = true;
        }
        if let Ok(q) = std::env::var("MTZD_PALETTE") {
            if self.ui.palette.is_none() {
                self.ui.open_palette();
                if let Some(p) = &mut self.ui.palette {
                    p.query = q;
                }
            }
        }
    }
}
