//! Command registry. Every user-facing action is a `Cmd` with a single source
//! of truth for its label, icon, shortcut(s), category, enablement and
//! behaviour. Menus, the toolbar, context menus, the quick-actions palette
//! and the keyboard dispatcher all read from here.

use egui::{Key, KeyboardShortcut, Modifiers};
use egui_phosphor::regular as icon;

use crate::app::{App, Tool};
use crate::camera::ViewPreset;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Cmd {
    // File
    New,
    Open,
    Save,
    SaveAs,
    Export,
    QuickExport,
    RenderTurnaround,
    CloseTab,
    NextTab,
    PrevTab,
    Quit,
    // Edit
    Undo,
    Redo,
    Preferences,
    // Object
    NewObject,
    Duplicate,
    Delete,
    MergeObjects,
    SetOrigin,
    SetOriginBottom,
    ClearOrigin,
    SeparateVoxels,
    CopyVoxelsToObject,
    SplitLooseParts,
    SelectStray,
    DeleteStray,
    ToggleHidden,
    ToggleLocked,
    Rename,
    FlipX,
    FlipY,
    FlipZ,
    RotateX,
    RotateY,
    RotateZ,
    DropToGround,
    Hollow,
    ClearObject,
    // Sketch
    NewSketch,
    FinishSketch,
    ApplyExtrude,
    DeleteSketch,
    /// Selected sketch shapes become guides (or new shapes do).
    ToggleConstruction,
    // View
    FrameAll,
    FrameSelection,
    View(ViewPreset),
    ToggleOrtho,
    ToggleGrid,
    ToggleEdges,
    ToggleXray,
    ToggleStray,
    /// Model ⇄ Pixel mode.
    ToggleMode,
    /// Paint the side of the object facing the camera as one image.
    ProjectSide,
    ToolPie,
    Grab,
    RotateModal,
    BoxSelect,
    ToggleReference,
    ToggleStudio,
    // Colour / brush
    SwapColors,
    BrushBigger,
    BrushSmaller,
    MirrorX,
    MirrorZ,
    // Help
    Palette,
    Shortcuts,
    CheckUpdates,
    About,
    Tool(Tool),
    /// Pixel mode only.
    Pixel(PixelCmd),
}

/// Pixel mode commands (their keys only work there).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum PixelCmd {
    Cut,
    Copy,
    Paste,
    Clear,
    SelectAll,
    Deselect,
    Reselect,
    Invert,
    FlipH,
    FlipV,
    RotateCw,
    RotateCcw,
    Rotate180,
    ShiftLeft,
    ShiftRight,
    ShiftUp,
    ShiftDown,
    Transform,
    Apply,
    Cancel,
    NewLayer,
    DuplicateLayer,
    DeleteLayer,
    MergeDown,
    Flatten,
    Fit,
    Grid,
    Underlay,
    DepthShade,
    /// Colour adjustment or effect, previewed live (see ui::pixel_fx).
    Effect(crate::fx::Fx),
}

impl PixelCmd {
    pub const ALL: [PixelCmd; 37] = {
        use crate::fx::Fx as F;
        use PixelCmd::*;
        [
            Cut, Copy, Paste, Clear, SelectAll, Deselect, Reselect, Invert, FlipH, FlipV, RotateCw, RotateCcw, Rotate180, ShiftLeft, ShiftRight, ShiftUp, ShiftDown, Transform, Apply, Cancel, NewLayer, DuplicateLayer, DeleteLayer, MergeDown,
            Flatten, Fit, Grid, Underlay, DepthShade, Effect(F::ReplaceColour), Effect(F::Invert), Effect(F::BrightnessContrast), Effect(F::HueSaturation), Effect(F::Posterize), Effect(F::Outline),
            Effect(F::Despeckle), Effect(F::SnapToPalette),
        ]
    };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    File,
    Edit,
    Object,
    Sketch,
    View,
    Tools,
    Pixel,
    Help,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::File => "File",
            Category::Edit => "Edit",
            Category::Object => "Object",
            Category::Sketch => "Sketch",
            Category::View => "View",
            Category::Tools => "Tool",
            Category::Pixel => "Pixel Mode",
            Category::Help => "Help",
        }
    }
}

/// When a shortcut may fire.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    Global,
    /// Not while an egui text field has keyboard focus.
    NoTextField,
    /// Not while typing anywhere.
    Canvas,
}

pub struct Meta {
    pub label: &'static str,
    pub icon: &'static str,
    pub keys: &'static [KeyboardShortcut],
    pub category: Category,
    pub scope: Scope,
}

const NONE: Modifiers = Modifiers::NONE;
const CMD: Modifiers = Modifiers::COMMAND;
const CMD_SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::COMMAND };
const CMD_ALT: Modifiers = Modifiers { alt: true, ..Modifiers::COMMAND };
const SHIFT: Modifiers = Modifiers::SHIFT;
const ALT: Modifiers = Modifiers::ALT;
const ALT_SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::ALT };

macro_rules! ks {
    ($m:expr, $k:ident) => {
        KeyboardShortcut { modifiers: $m, logical_key: Key::$k }
    };
}

/// Tool by name (`build`, `Sketch Rectangle`, `SketchRect`…).
pub fn tool_by_name(name: &str) -> Option<Tool> {
    let n = name.to_lowercase().replace([' ', '_', '-', '&'], "");
    Cmd::TOOLS.iter().find_map(|c| match c {
        Cmd::Tool(t) if format!("{t:?}").to_lowercase() == n || t.name().to_lowercase().replace([' ', '-', '&'], "") == n => Some(*t),
        _ => None,
    })
}

impl Cmd {
    pub const TOOLS: [Cmd; 15] = [
        Cmd::Tool(Tool::Select),
        Cmd::Tool(Tool::Build),
        Cmd::Tool(Tool::BuildUp),
        Cmd::Tool(Tool::QuickSketch),
        Cmd::Tool(Tool::Erase),
        Cmd::Tool(Tool::Paint),
        Cmd::Tool(Tool::Fill),
        Cmd::Tool(Tool::Picker),
        Cmd::Tool(Tool::Plane),
        Cmd::Tool(Tool::SketchSelect),
        Cmd::Tool(Tool::SketchRect),
        Cmd::Tool(Tool::SketchCircle),
        Cmd::Tool(Tool::SketchPolygon),
        Cmd::Tool(Tool::Extrude),
        Cmd::Tool(Tool::Orbit),
    ];

    pub const VIEWS: [ViewPreset; 7] = [ViewPreset::Front, ViewPreset::Back, ViewPreset::Right, ViewPreset::Left, ViewPreset::Top, ViewPreset::Bottom, ViewPreset::Iso];

    /// Every command, in menu order.
    pub fn all() -> Vec<Cmd> {
        use Cmd::*;
        let mut v = vec![
            New, Open, Save, SaveAs, Export, QuickExport, RenderTurnaround, CloseTab, NextTab, PrevTab, Quit, Undo, Redo, Preferences, NewObject, Duplicate, Delete, MergeObjects, SetOrigin, SetOriginBottom, ClearOrigin, SeparateVoxels, CopyVoxelsToObject, SplitLooseParts, SelectStray, DeleteStray, ToggleHidden, ToggleLocked, Rename, FlipX, FlipY, FlipZ, RotateX, RotateY,
            RotateZ, DropToGround, Hollow, ClearObject, NewSketch, FinishSketch, ApplyExtrude, DeleteSketch, ToggleConstruction, FrameAll, FrameSelection,
        ];
        v.extend(Cmd::VIEWS.map(View));
        v.extend([Grab, RotateModal, BoxSelect, ToolPie, ToggleOrtho, ToggleGrid, ToggleEdges, ToggleXray, ToggleStray, ToggleReference, ToggleStudio, ToggleMode, ProjectSide, SwapColors, BrushBigger, BrushSmaller, MirrorX, MirrorZ, Palette, Shortcuts, CheckUpdates, About]);
        v.extend(Cmd::TOOLS);
        v.extend(PixelCmd::ALL.map(Pixel));
        v
    }

    /// Other names people search for (Ctrl+K), comma-separated.
    pub fn aliases(self) -> &'static str {
        use Cmd::*;
        match self {
            New => "create, blank, new file, document, scale",
            Open => "load, browse, mvox",
            Save => "store, write",
            SaveAs => "save copy, rename file",
            Export => "gltf, glb, mesh, model, game, unity, godot, unreal, blender, uv, texture, atlas",
            QuickExport => "export again, re-export, gltf, glb",
            RenderTurnaround => "turntable, turnaround, video, webm, spin, render, clip, animation, hdri, showcase",
            CloseTab => "close file, close tab",
            Quit => "exit, close app",
            Preferences => "settings, options, configure",
            Undo => "revert, back, step back",
            Redo => "repeat, forward",
            NewObject => "add object, layer, new model, part",
            Duplicate => "clone, copy object",
            Delete => "remove object, trash",
            MergeObjects => "combine, join, union",
            SetOrigin | SetOriginBottom => "origin, pivot, anchor, set origin, origin to selection, hinge",
            ClearOrigin => "reset origin, remove pivot",
            SeparateVoxels => "rip, split, detach, extract, break off, separate, new object from selection",
            CopyVoxelsToObject => "copy to object, duplicate voxels, new object from selection",
            SelectStray => "stray, floating, loose voxels, orphan, slip, cleanup, find lonely voxels",
            DeleteStray => "stray, floating, loose voxels, orphan, slip, cleanup, remove lonely voxels",
            ToggleStray => "stray, floating, loose voxels, highlight, cleanup",
            SplitLooseParts => "separate by loose parts, split, islands, disconnected, pieces, break apart, explode",
            ToggleHidden => "visibility, hide, show, eye",
            ToggleLocked => "lock, unlock, protect",
            Rename => "name, label",
            FlipX | FlipY | FlipZ => "mirror object, reflect",
            RotateX | RotateY | RotateZ => "turn, 90 degrees",
            DropToGround => "centre, center, origin, floor, align, pivot",
            Hollow => "shell, thickness, empty inside",
            ClearObject => "erase all, empty object",
            NewSketch => "sketch, profile, cad, draw",
            FinishSketch => "close sketch, done",
            ApplyExtrude => "extrude, push, pull, boss, pocket, cut",
            DeleteSketch => "remove sketch",
            ToggleConstruction => "construction geometry, guide, reference line, helper",
            FrameAll => "fit, show all, overview, home",
            FrameSelection => "focus, zoom to selection",
            View(_) => "camera, view, angle, orthographic",
            ToggleOrtho => "orthographic, perspective, projection, parallel",
            ToggleGrid => "floor, ground grid",
            ToggleEdges => "outlines, voxel grid, wireframe",
            ToggleXray => "xray, x-ray, see through, transparent, ghost",
            ToggleMode => "pixel art, texture, paint faces, 2d editor, layers, mode, uv, sprite, model mode",
            ProjectSide => "projection, project, whole side, axis, front view paint, planar, camera projection, decal, stamp",
            ToolPie => "pie menu, radial, quick tools, popup palette, wheel",
            Grab => "move, translate, grab, drag selection",
            RotateModal => "rotate, turn, spin selection",
            BoxSelect => "marquee, box select, voxel selection, rectangle select",
            ToggleReference => "human, person, scale, mannequin, size, cube, meter, reference",
            ToggleStudio => "panels, sidebar, inspector, hide ui",
            SwapColors => "exchange colours, switch colours",
            BrushBigger | BrushSmaller => "brush size, diameter",
            MirrorX | MirrorZ => "symmetry, mirror, mirror brush",
            Palette => "command palette, search",
            Shortcuts => "hotkeys, keybindings, keys",
            About => "version, info, credits",
            CheckUpdates => "update, upgrade, new version, release, download",
            Tool(t) => match t {
                crate::app::Tool::Select => "move, pointer, arrow, select object",
                crate::app::Tool::Build => "add, place, draw, voxel, pencil, brush",
                crate::app::Tool::Erase => "remove, delete voxels, rubber, carve",
                crate::app::Tool::Paint => "colour, color, recolour, brush",
                crate::app::Tool::Fill => "paint bucket, bucket fill, flood",
                crate::app::Tool::BuildUp => "extrude face, push pull, grow, raise, layer, thicken",
                crate::app::Tool::QuickSketch => "quick sketch, rectangle, box, block, push pull, extrude, raise, dig, pocket",
                crate::app::Tool::Picker => "eyedropper, colour picker, color picker, sample, pipette",
                crate::app::Tool::Plane => "quad, card, sheet, leaf, foliage, zero thickness",
                crate::app::Tool::SketchSelect => "edit sketch, move shape, resize, handles, cad",
                crate::app::Tool::SketchRect => "rectangle, box, square, profile",
                crate::app::Tool::SketchCircle => "circle, round, cylinder, profile",
                crate::app::Tool::SketchPolygon => "polygon, polyline, outline, profile",
                crate::app::Tool::Extrude => "extrude, push, pull, boss, pocket, cut",
                crate::app::Tool::Orbit => "rotate view, turntable, navigate",
            },
            Pixel(p) => match p {
                PixelCmd::Cut | PixelCmd::Copy | PixelCmd::Paste => "clipboard, pixels, selection",
                PixelCmd::Clear => "delete pixels, erase selection",
                PixelCmd::SelectAll | PixelCmd::Deselect | PixelCmd::Reselect | PixelCmd::Invert => "selection, marquee, inverse",
                PixelCmd::FlipH | PixelCmd::FlipV => "mirror pixels, flip selection",
                PixelCmd::RotateCw | PixelCmd::RotateCcw | PixelCmd::Rotate180 => "turn pixels, rotate selection",
                PixelCmd::ShiftLeft | PixelCmd::ShiftRight | PixelCmd::ShiftUp | PixelCmd::ShiftDown => "roll, wrap, offset, tile",
                PixelCmd::Transform => "scale, resize, rotate, free transform, handles",
                PixelCmd::Apply | PixelCmd::Cancel => "drop, commit, floating",
                PixelCmd::NewLayer | PixelCmd::DuplicateLayer | PixelCmd::DeleteLayer | PixelCmd::MergeDown | PixelCmd::Flatten => "layers",
                PixelCmd::Fit => "zoom to fit, whole canvas",
                PixelCmd::Grid => "pixel grid",
                PixelCmd::Underlay => "voxel colours, background, under",
                PixelCmd::DepthShade => "projection depth, shading, steps, overlay",
                PixelCmd::Effect(f) => match f {
                    crate::fx::Fx::ReplaceColour => "recolour, recolor, swap colour, change color, filter",
                    crate::fx::Fx::Invert => "negative, invert colors, filter",
                    crate::fx::Fx::BrightnessContrast => "adjustment, lighter, darker, brighten, filter",
                    crate::fx::Fx::HueSaturation => "adjustment, hue shift, saturation, colorize, tint, filter",
                    crate::fx::Fx::Posterize => "adjustment, reduce colours, levels, filter",
                    crate::fx::Fx::Outline => "fx, border, stroke, outline sprite, filter",
                    crate::fx::Fx::Despeckle => "fx, median, denoise, clean up, filter",
                    crate::fx::Fx::SnapToPalette => "fx, quantize, nearest colour, palette, filter",
                },
            },
            _ => "",
        }
    }

    pub fn meta(self) -> Meta {
        use Category as C;
        use Cmd::*;
        use Scope::*;
        let m = |label, icon, keys, category, scope| Meta { label, icon, keys, category, scope };
        match self {
            New => m("New…", icon::FILE_PLUS, &[ks!(CMD, N)], C::File, Global),
            Open => m("Open…", icon::FOLDER_OPEN, &[ks!(CMD, O)], C::File, Global),
            Save => m("Save", icon::FLOPPY_DISK, &[ks!(CMD, S)], C::File, Global),
            SaveAs => m("Save As…", icon::FLOPPY_DISK_BACK, &[ks!(CMD_SHIFT, S)], C::File, Global),
            Export => m("Export glTF…", icon::EXPORT, &[ks!(CMD_ALT, S)], C::File, Global),
            QuickExport => m("Export Again", icon::ARROW_SQUARE_OUT, &[ks!(CMD, E)], C::File, Global),
            RenderTurnaround => m("Render Turnaround…", icon::FILM_STRIP, &[], C::File, Global),
            CloseTab => m("Close Document", icon::X, &[ks!(CMD, W)], C::File, Global),
            NextTab => m("Next Document Tab", icon::ARROW_RIGHT, &[ks!(CMD, Tab), ks!(CMD, PageDown)], C::File, Global),
            PrevTab => m("Previous Document Tab", icon::ARROW_LEFT, &[ks!(CMD_SHIFT, Tab), ks!(CMD, PageUp)], C::File, Global),
            Quit => m("Quit", icon::SIGN_OUT, &[ks!(CMD, Q)], C::File, Global),

            Undo => m("Undo", icon::ARROW_COUNTER_CLOCKWISE, &[ks!(CMD, Z)], C::Edit, NoTextField),
            Redo => m("Redo", icon::ARROW_CLOCKWISE, &[ks!(CMD_SHIFT, Z), ks!(CMD, Y)], C::Edit, NoTextField),
            Preferences => m("Preferences…", icon::GEAR_SIX, &[ks!(CMD, Comma)], C::Edit, Global),

            NewObject => m("New Object", icon::PLUS_SQUARE, &[ks!(CMD_SHIFT, N)], C::Object, Canvas),
            Duplicate => m("Duplicate", icon::COPY_SIMPLE, &[ks!(CMD, J)], C::Object, Canvas),
            Delete => m("Delete Object", icon::TRASH, &[ks!(NONE, Delete)], C::Object, Canvas),
            MergeObjects => m("Merge Selected Objects", icon::STACK_SIMPLE, &[ks!(CMD_SHIFT, E)], C::Object, Canvas),
            SetOrigin => m("Set Origin to Selection", icon::CROSSHAIR, &[ks!(CMD_ALT, O)], C::Object, Canvas),
            SetOriginBottom => m("Set Origin to Selection Bottom", icon::ALIGN_BOTTOM_SIMPLE, &[], C::Object, Canvas),
            ClearOrigin => m("Clear Origin", icon::CROSSHAIR_SIMPLE, &[], C::Object, Canvas),
            SeparateVoxels => m("Separate Selected Voxels", icon::SCISSORS, &[ks!(SHIFT, P)], C::Object, Canvas),
            CopyVoxelsToObject => m("Copy Selected Voxels to New Object", icon::COPY, &[ks!(CMD_SHIFT, P)], C::Object, Canvas),
            SelectStray => m("Select Stray Voxels", icon::CROSSHAIR, &[], C::Object, Canvas),
            DeleteStray => m("Delete Stray Voxels", icon::BROOM, &[], C::Object, Canvas),
            SplitLooseParts => m("Split Loose Parts", icon::PUZZLE_PIECE, &[ks!(ALT, P)], C::Object, Canvas),
            ToggleHidden => m("Show / Hide Object", icon::EYE, &[ks!(NONE, H)], C::Object, Canvas),
            ToggleLocked => m("Lock / Unlock Object", icon::LOCK_SIMPLE, &[ks!(CMD, L)], C::Object, Canvas),
            Rename => m("Rename Object", icon::PENCIL_SIMPLE_LINE, &[ks!(NONE, F2)], C::Object, Canvas),
            // Internal Y is the displayed Z (up), internal Z the displayed Y.
            FlipX => m("Flip X", icon::FLIP_HORIZONTAL, &[], C::Object, Canvas),
            FlipY => m("Flip Z (upside down)", icon::FLIP_VERTICAL, &[], C::Object, Canvas),
            FlipZ => m("Flip Y", icon::ARROWS_DOWN_UP, &[], C::Object, Canvas),
            RotateX => m("Rotate 90° about X", icon::ARROW_ARC_RIGHT, &[ks!(ALT, R)], C::Object, Canvas),
            RotateY => m("Rotate 90° about Z (vertical)", icon::ARROW_CLOCKWISE, &[ks!(SHIFT, R)], C::Object, Canvas),
            RotateZ => m("Rotate 90° about Y", icon::ARROW_ARC_LEFT, &[ks!(CMD_SHIFT, R)], C::Object, Canvas),
            DropToGround => m("Centre on Origin & Floor", icon::ALIGN_BOTTOM, &[ks!(SHIFT, D)], C::Object, Canvas),
            Hollow => m("Hollow Out", icon::CUBE_TRANSPARENT, &[], C::Object, Canvas),
            ClearObject => m("Clear Voxels", icon::BROOM, &[], C::Object, Canvas),

            NewSketch => m("New Sketch", icon::PENCIL_RULER, &[ks!(SHIFT, S)], C::Sketch, Canvas),
            FinishSketch => m("Finish Sketch", icon::CHECK, &[], C::Sketch, Canvas),
            ApplyExtrude => m("Apply Extrude", icon::ARROW_FAT_LINE_UP, &[], C::Sketch, Canvas),
            DeleteSketch => m("Delete Sketch", icon::TRASH_SIMPLE, &[], C::Sketch, Canvas),
            // K in sketch mode (see ui::sketch_key; K is Fill elsewhere).
            ToggleConstruction => m("Construction", icon::LINE_SEGMENTS, &[], C::Sketch, Canvas),

            FrameAll => m("Frame All", icon::ARROWS_OUT, &[ks!(NONE, Home)], C::View, Canvas),
            FrameSelection => m("Frame Selection", icon::FRAME_CORNERS, &[ks!(NONE, F)], C::View, Canvas),
            View(v) => match v {
                ViewPreset::Front => m("Front View", icon::SQUARE, &[ks!(NONE, Num1)], C::View, Canvas),
                ViewPreset::Back => m("Back View", icon::SQUARE, &[ks!(CMD, Num1)], C::View, Canvas),
                ViewPreset::Right => m("Right View", icon::SQUARE, &[ks!(NONE, Num3)], C::View, Canvas),
                ViewPreset::Left => m("Left View", icon::SQUARE, &[ks!(CMD, Num3)], C::View, Canvas),
                ViewPreset::Top => m("Top View", icon::SQUARE, &[ks!(NONE, Num7)], C::View, Canvas),
                ViewPreset::Bottom => m("Bottom View", icon::SQUARE, &[ks!(CMD, Num7)], C::View, Canvas),
                ViewPreset::Iso => m("Three-Quarter View", icon::CUBE, &[ks!(NONE, Num0)], C::View, Canvas),
            },
            ToggleOrtho => m("Orthographic", icon::CUBE_FOCUS, &[ks!(NONE, Num5)], C::View, Canvas),
            ToggleGrid => m("Show Grid", icon::GRID_FOUR, &[ks!(SHIFT, G)], C::View, Canvas),
            ToggleEdges => m("Show Voxel Edges", icon::GRID_NINE, &[ks!(SHIFT, W)], C::View, Canvas),
            ToggleStray => m("Highlight Stray Voxels", icon::CROSSHAIR, &[], C::View, Canvas),
            ToggleXray => m("X-ray", icon::CUBE_TRANSPARENT, &[ks!(NONE, Z)], C::View, Canvas),
            ToggleMode => m("Pixel Mode", icon::CHECKERBOARD, &[ks!(SHIFT, Tab)], C::View, Canvas),
            ProjectSide => m("Paint Whole Side (Projection)", icon::PROJECTOR_SCREEN, &[], C::View, Canvas),
            BoxSelect => m("Box Select Voxels", icon::SELECTION, &[ks!(NONE, M)], C::Tools, Canvas),
            RotateModal => m("Rotate Selection", icon::ARROWS_CLOCKWISE, &[ks!(NONE, R)], C::Object, Canvas),
            Grab => m("Move Selection", icon::ARROWS_OUT_CARDINAL, &[ks!(NONE, G)], C::Object, Canvas),
            ToolPie => m("Quick Tools Pie", icon::CIRCLE_DASHED, &[ks!(NONE, Q)], C::Tools, Canvas),
            ToggleReference => m("Show Size Reference", icon::PERSON_SIMPLE, &[ks!(SHIFT, H)], C::View, Canvas),
            ToggleStudio => m("Show Studio", icon::SIDEBAR_SIMPLE, &[ks!(NONE, Tab)], C::View, Canvas),

            SwapColors => m("Swap Colours", icon::ARROWS_LEFT_RIGHT, &[ks!(NONE, X)], C::Tools, Canvas),
            BrushBigger => m("Larger Brush", icon::PLUS_CIRCLE, &[ks!(NONE, CloseBracket)], C::Tools, Canvas),
            BrushSmaller => m("Smaller Brush", icon::MINUS_CIRCLE, &[ks!(NONE, OpenBracket)], C::Tools, Canvas),
            MirrorX => m("Mirror Brush on X", icon::FLIP_HORIZONTAL, &[ks!(ALT, X)], C::Tools, Canvas),
            MirrorZ => m("Mirror Brush on Y", icon::FLIP_VERTICAL, &[ks!(ALT, Y)], C::Tools, Canvas),

            Palette => m("Quick Actions", icon::LIGHTNING, &[ks!(CMD, K)], C::Help, Global),
            Shortcuts => m("Keyboard Shortcuts", icon::KEYBOARD, &[ks!(CMD, Slash)], C::Help, Global),
            About => m("About mtzdVoxel", icon::INFO, &[], C::Help, Global),
            CheckUpdates => m("Check for Updates", icon::CLOUD_ARROW_DOWN, &[], C::Help, Global),

            Pixel(p) => {
                use PixelCmd as P;
                let (label, glyph, keys): (&'static str, &'static str, &'static [KeyboardShortcut]) = match p {
                    P::Cut => ("Cut", icon::SCISSORS, &[ks!(CMD, X)]),
                    P::Copy => ("Copy", icon::COPY, &[ks!(CMD, C)]),
                    P::Paste => ("Paste", icon::CLIPBOARD, &[ks!(CMD, V)]),
                    P::Clear => ("Clear", icon::ERASER, &[ks!(NONE, Delete), ks!(NONE, Backspace)]),
                    P::SelectAll => ("Select All", icon::SELECTION_ALL, &[ks!(CMD, A)]),
                    P::Deselect => ("Deselect", icon::SELECTION_SLASH, &[ks!(CMD, D)]),
                    P::Reselect => ("Reselect", icon::SELECTION_PLUS, &[ks!(CMD_SHIFT, D)]),
                    P::Invert => ("Invert Selection", icon::SELECTION_INVERSE, &[ks!(CMD_SHIFT, I)]),
                    P::FlipH => ("Flip Horizontally", icon::FLIP_HORIZONTAL, &[ks!(SHIFT, H)]),
                    P::FlipV => ("Flip Vertically", icon::FLIP_VERTICAL, &[ks!(SHIFT, V)]),
                    P::RotateCw => ("Rotate 90° Clockwise", icon::ARROW_CLOCKWISE, &[ks!(ALT, R)]),
                    P::RotateCcw => ("Rotate 90° Anticlockwise", icon::ARROW_COUNTER_CLOCKWISE, &[ks!(ALT_SHIFT, R)]),
                    P::Rotate180 => ("Rotate 180°", icon::ARROWS_CLOCKWISE, &[]),
                    P::ShiftLeft => ("Shift Left", icon::ARROW_LEFT, &[]),
                    P::ShiftRight => ("Shift Right", icon::ARROW_RIGHT, &[]),
                    P::ShiftUp => ("Shift Up", icon::ARROW_UP, &[]),
                    P::ShiftDown => ("Shift Down", icon::ARROW_DOWN, &[]),
                    P::Transform => ("Transform", icon::BOUNDING_BOX, &[ks!(CMD, T)]),
                    P::Apply => ("Apply Transform", icon::CHECK, &[ks!(NONE, Enter)]),
                    P::Cancel => ("Cancel Transform", icon::X, &[ks!(NONE, Escape)]),
                    P::NewLayer => ("New Layer", icon::PLUS_SQUARE, &[ks!(CMD_SHIFT, N)]),
                    P::DuplicateLayer => ("Duplicate Layer", icon::COPY_SIMPLE, &[ks!(CMD, J)]),
                    P::DeleteLayer => ("Delete Layer", icon::TRASH, &[]),
                    P::MergeDown => ("Merge Down", icon::ARROW_LINE_DOWN, &[ks!(CMD, E)]),
                    P::Flatten => ("Flatten Layers", icon::STACK_SIMPLE, &[]),
                    P::Fit => ("Fit on Screen", icon::ARROWS_OUT, &[ks!(CMD, Num0)]),
                    P::Grid => ("Pixel Grid", icon::GRID_FOUR, &[ks!(CMD, Quote)]),
                    P::Underlay => ("Show Voxel Colours", icon::CUBE_TRANSPARENT, &[]),
                    P::DepthShade => ("Shade Projection Depth", icon::STACK, &[]),
                    P::Effect(f) => {
                        use crate::fx::Fx as F;
                        let (label, glyph, keys): (&'static str, &'static str, &'static [KeyboardShortcut]) = match f {
                            // Aseprite's keys.
                            F::ReplaceColour => ("Replace Colour…", icon::SWAP, &[ks!(SHIFT, R)]),
                            F::Invert => ("Invert Colours…", icon::CIRCLE_HALF, &[ks!(CMD, I)]),
                            F::BrightnessContrast => ("Brightness / Contrast…", icon::SUN, &[]),
                            F::HueSaturation => ("Hue / Saturation…", icon::DROP_HALF, &[ks!(CMD, U)]),
                            F::Posterize => ("Posterize…", icon::STEPS, &[]),
                            F::Outline => ("Outline…", icon::SELECTION_BACKGROUND, &[]),
                            F::Despeckle => ("Despeckle…", icon::SPARKLE, &[]),
                            F::SnapToPalette => ("Snap to Palette…", icon::PALETTE, &[]),
                        };
                        (label, glyph, keys)
                    }
                };
                m(label, glyph, keys, C::Pixel, Canvas)
            }
            Tool(t) => {
                let keys: &'static [KeyboardShortcut] = match t {
                    crate::app::Tool::Select => &[ks!(NONE, V)],
                    crate::app::Tool::Build => &[ks!(NONE, B)],
                    crate::app::Tool::Erase => &[ks!(NONE, E)],
                    crate::app::Tool::Paint => &[ks!(NONE, P)],
                    crate::app::Tool::Fill => &[ks!(NONE, K)],
                    crate::app::Tool::BuildUp => &[ks!(NONE, U)],
                    crate::app::Tool::QuickSketch => &[ks!(NONE, S)],
                    crate::app::Tool::Picker => &[ks!(NONE, I)],
                    crate::app::Tool::Plane => &[ks!(NONE, L)],
                    // V inside sketch mode (see ui::App::sketch_key).
                    crate::app::Tool::SketchSelect => &[],
                    // R rotates; in sketch mode R still draws rectangles.
                    crate::app::Tool::SketchRect => &[],
                    crate::app::Tool::SketchCircle => &[ks!(NONE, C)],
                    crate::app::Tool::SketchPolygon => &[ks!(NONE, N)],
                    crate::app::Tool::Extrude => &[ks!(NONE, T)],
                    crate::app::Tool::Orbit => &[ks!(NONE, O)],
                };
                m(t.name(), t.icon(), keys, C::Tools, Canvas)
            }
        }
    }

    pub fn label(self) -> &'static str {
        self.meta().label
    }

    pub fn icon(self) -> &'static str {
        self.meta().icon
    }

    pub fn shortcut_text(self) -> Option<String> {
        self.meta().keys.first().map(format_shortcut)
    }

    pub fn enabled(self, app: &App) -> bool {
        use Cmd::*;
        let has_obj = app.active().is_some();
        let editable = app.active().is_some_and(|o| !o.locked);
        let has_voxels = app.active().is_some_and(|o| !o.vol.is_empty());
        let sketch = app.sketch.active.and_then(|id| app.doc.sketch(id));
        match self {
            Undo => app.history.can_undo(),
            Redo => app.history.can_redo(),
            NextTab | PrevTab => app.tab_count() > 1,
            QuickExport => app.ui.export.last_path.is_some(),
            Duplicate | Delete | ToggleHidden | ToggleLocked | Rename => has_obj,
            MergeObjects => app.selected.len() > 1,
            SelectStray | DeleteStray => !app.stray_voxels().is_empty(),
            SeparateVoxels | CopyVoxelsToObject => !app.live_voxel_selection().is_empty(),
            SetOrigin | SetOriginBottom => (app.select_voxels && !app.live_voxel_selection().is_empty()) || editable && has_voxels,
            ClearOrigin => app.selected.iter().any(|id| app.doc.get(*id).is_some_and(|o| o.pivot.is_some())),
            FlipX | FlipY | FlipZ | RotateX | RotateY | RotateZ | DropToGround | Hollow | ClearObject | SplitLooseParts => editable && has_voxels,
            FinishSketch | DeleteSketch | ToggleConstruction => sketch.is_some(),
            ApplyExtrude => sketch.is_some_and(|s| s.has_profile()),
            CheckUpdates => crate::update::supported(),
            Pixel(p) => crate::ui::pixel_canvas::cmd_enabled(app, p),
            _ => true,
        }
    }

    pub fn checked(self, app: &App) -> Option<bool> {
        match self {
            Cmd::ToggleStudio => Some(app.ui.show_studio),
            Cmd::ToggleConstruction => {
                let sk = app.sketch.active.and_then(|id| app.doc.sketch(id))?;
                let sel: Vec<usize> = app.sketch.selected.iter().copied().filter(|i| *i < sk.shapes.len()).collect();
                Some(if sel.is_empty() { app.sketch.construction } else { sel.iter().all(|i| sk.is_construction(*i)) })
            }
            Cmd::ToggleOrtho => Some(app.camera.ortho),
            Cmd::ToggleGrid => Some(app.ui.show_grid),
            Cmd::ToggleEdges => Some(app.ui.show_edges),
            Cmd::ToggleXray => Some(app.ui.xray),
            Cmd::ToggleStray => Some(app.settings.stray_highlight),
            Cmd::ToggleMode => Some(app.mode == crate::pixel::Mode::Pixel),
            Cmd::ToggleReference => Some(app.doc.reference.visible),
            Cmd::MirrorX => Some(app.brush.mirror[0]),
            Cmd::MirrorZ => Some(app.brush.mirror[2]),
            Cmd::Tool(t) => Some(app.tool == t),
            Cmd::Pixel(PixelCmd::Grid) => Some(app.settings.pixel_grid),
            Cmd::Pixel(PixelCmd::Underlay) => Some(app.settings.pixel_underlay),
            Cmd::Pixel(PixelCmd::DepthShade) => Some(app.settings.pixel_depth_shade),
            _ => None,
        }
    }

    pub fn run(self, app: &mut App, ctx: &egui::Context) {
        use Cmd::*;
        if !self.enabled(app) {
            return;
        }
        match self {
            New => app.ui.welcome_open = true,
            Open => app.guarded(crate::session::Guarded::Open(None)),
            Save => app.save(false),
            SaveAs => app.save(true),
            Export => app.ui.export.open = true,
            QuickExport => app.quick_export(),
            RenderTurnaround => app.ui.turnaround.open = true,
            CloseTab => app.request_close_tab(app.tab),
            NextTab => app.next_tab(1),
            PrevTab => app.next_tab(-1),
            Quit => app.guarded(crate::session::Guarded::Quit),
            Undo => app.undo(),
            Redo => app.redo(),
            Preferences => app.ui.prefs_open = true,
            NewObject => app.new_object(),
            Duplicate => app.duplicate_objects(),
            Delete if app.tool == crate::app::Tool::Select && app.select_voxels && !app.vox_sel.is_empty() => app.delete_voxels(),
            Delete if app.ref_selected && app.tool == crate::app::Tool::Select => app.notify("The size reference can't be deleted; Shift+H hides it"),
            Delete => app.delete_objects(),
            MergeObjects => app.merge_objects(),
            SetOrigin => app.set_origin(false),
            SetOriginBottom => app.set_origin(true),
            ClearOrigin => app.clear_origin(),
            SeparateVoxels => app.separate_voxels(false),
            CopyVoxelsToObject => app.separate_voxels(true),
            SplitLooseParts => app.split_loose_parts(),
            SelectStray => app.select_stray(),
            DeleteStray => app.delete_stray(),
            ToggleHidden => {
                if let Some(id) = app.active_id() {
                    app.toggle_visible(id)
                }
            }
            ToggleLocked => {
                if let Some(id) = app.active_id() {
                    app.toggle_locked(id)
                }
            }
            Rename => {
                if let Some(o) = app.active() {
                    app.renaming = Some((o.id, o.name.clone()));
                    app.ui.tab[crate::ui::studio::OBJECTS] = 0;
                    app.ui.collapsed[crate::ui::studio::OBJECTS] = false;
                }
            }
            // With a voxel selection (Select › Voxels) these act on it.
            FlipX | FlipY | FlipZ | RotateX | RotateY | RotateZ => {
                let (label, axis, rotate) = match self {
                    FlipX => ("Flip X", 0, false),
                    FlipY => ("Flip Z", 1, false),
                    FlipZ => ("Flip Y", 2, false),
                    RotateX => ("Rotate X", 0, true),
                    RotateY => ("Rotate Z", 1, true),
                    _ => ("Rotate Y", 2, true),
                };
                let t = if rotate { crate::tools::Turn::Rotate(axis, 1) } else { crate::tools::Turn::Flip(axis) };
                if app.transforms_voxels() {
                    app.transform_voxels(label, move |v| t.apply(v));
                } else {
                    app.turn_objects(label, t);
                }
            }
            DropToGround => app.drop_to_ground(),
            Hollow => app.transform_objects("Hollow", |v| crate::tools::hollow(v, 1)),
            ClearObject => app.transform_objects("Clear", |_| crate::voxel::Volume::default()),
            NewSketch => {
                app.finish_sketch();
                app.set_tool(app.sketch_tool);
                app.notify("Click a face or the ground to place the sketch");
            }
            FinishSketch => app.finish_sketch(),
            ToggleConstruction => app.toggle_construction(),
            ApplyExtrude => app.apply_extrude(),
            DeleteSketch => {
                if let Some(id) = app.sketch.active {
                    app.checkpoint("Delete Sketch");
                    app.doc.sketches.retain(|s| s.id != id);
                    app.sketch.active = None;
                }
            }
            FrameAll => app.frame_animated(false),
            FrameSelection => app.frame_animated(true),
            View(v) => app.view_preset(v),
            ToggleOrtho => app.camera.ortho = !app.camera.ortho,
            ToggleGrid => app.ui.show_grid = !app.ui.show_grid,
            ToggleEdges => app.ui.show_edges = !app.ui.show_edges,
            ToggleXray => app.ui.xray = !app.ui.xray,
            ToggleStray => app.settings.stray_highlight = !app.settings.stray_highlight,
            ToggleMode => app.toggle_mode(),
            ProjectSide => {
                // The selected object, else the one under the pointer, else the only one.
                let id = app.active_id().or(app.hover.and_then(|p| p.obj)).or_else(|| (app.doc.objects.len() == 1).then(|| app.doc.objects[0].id));
                match id {
                    Some(id) => {
                        let dir = app.facing_side();
                        app.enter_projection(id, dir);
                    }
                    None => app.notify("Select an object to paint its side"),
                }
            }
            Grab => app.grab_key(ctx, false),
            RotateModal => app.rotate_key(ctx),
            ToolPie => {
                if matches!(app.drag, crate::app::Drag::None) {
                    app.open_pie(ctx);
                }
            }
            ToggleReference => {
                app.checkpoint("Reference");
                app.doc.reference.visible = !app.doc.reference.visible;
            }
            ToggleStudio => app.ui.show_studio = !app.ui.show_studio,
            SwapColors => {
                std::mem::swap(&mut app.primary, &mut app.secondary);
                app.ui.swap_flash = app.now;
                app.notify(format!("Colours swapped: now painting with {}", app.primary.to_hex()));
            }
            BrushBigger | BrushSmaller => {
                let k = if self == BrushBigger { 1 } else { -1 };
                let s = app.brush.size;
                let step = (s / 6).max(1);
                app.brush.size = (s + k * step).clamp(1, 128);
            }
            MirrorX => app.brush.mirror[0] = !app.brush.mirror[0],
            MirrorZ => app.brush.mirror[2] = !app.brush.mirror[2],
            Palette => app.ui.open_palette(),
            Shortcuts => app.ui.shortcuts_open = true,
            About => app.ui.about_open = true,
            CheckUpdates => app.check_updates(ctx),
            // V again in Select switches between objects and voxels.
            // V: select objects; M: box-select voxels.
            Tool(crate::app::Tool::Select) => {
                app.set_tool(crate::app::Tool::Select);
                app.select_voxels = false;
            }
            BoxSelect => {
                app.set_tool(crate::app::Tool::Select);
                app.select_voxels = true;
            }
            Tool(t) => app.set_tool(t),
            Pixel(p) => crate::ui::pixel_canvas::run(app, p),
        }
        let _ = ctx;
    }
}

/// The command modifier and Alt as macOS and the others name them.
pub const CTRL_NAME: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
pub const ALT_NAME: &str = if cfg!(target_os = "macos") { "Option" } else { "Alt" };

pub fn format_shortcut(k: &KeyboardShortcut) -> String {
    let m = k.modifiers;
    let mut s = String::new();
    if m.command || m.ctrl {
        s.push_str(CTRL_NAME);
        s.push('+');
    }
    if m.alt {
        s.push_str(ALT_NAME);
        s.push('+');
    }
    if m.shift {
        s.push_str("Shift+");
    }
    let key = match k.logical_key {
        Key::Plus => "+",
        Key::Minus => "-",
        Key::Equals => "=",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::Backslash => "\\",
        Key::Slash => "/",
        Key::Comma => ",",
        Key::Delete => "Del",
        Key::Backspace => "Backspace",
        Key::Enter => "Enter",
        k => return format!("{s}{}", k.symbol_or_name()),
    };
    s.push_str(key);
    s
}

/// A key press seen this frame.
#[derive(Clone, Copy, Debug)]
pub struct Press {
    pub key: Key,
    pub physical: Option<Key>,
    pub mods: Modifiers,
}

fn mods_match(want: Modifiers, got: Modifiers, key: Key) -> bool {
    let cmd = |m: Modifiers| m.command || m.ctrl;
    let shift_ok = want.shift == got.shift || matches!(key, Key::Plus | Key::Minus | Key::Equals);
    cmd(want) == cmd(got) && want.alt == got.alt && shift_ok
}

pub fn lookup(p: &Press) -> Option<Cmd> {
    find(p, Cmd::all().into_iter().filter(|c| !matches!(c, Cmd::Pixel(_))))
}

/// The Pixel mode command bound to `p`.
pub fn lookup_pixel(p: &Press) -> Option<PixelCmd> {
    match find(p, PixelCmd::ALL.map(Cmd::Pixel).into_iter()) {
        Some(Cmd::Pixel(c)) => Some(c),
        _ => None,
    }
}

fn find(p: &Press, cmds: impl Iterator<Item = Cmd>) -> Option<Cmd> {
    for c in cmds {
        for k in c.meta().keys {
            let key_ok = k.logical_key == p.key || Some(k.logical_key) == p.physical;
            if key_ok && mods_match(k.modifiers, p.mods, k.logical_key) {
                return Some(c);
            }
        }
    }
    None
}

/// The alias of `aliases` that `query` names (word prefixes, in order).
pub fn alias_match<'a>(query: &str, aliases: &'a str) -> Option<&'a str> {
    let q: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
    if q.is_empty() {
        return None;
    }
    aliases.split(',').map(str::trim).filter(|a| !a.is_empty()).find(|a| {
        let words: Vec<&str> = a.split(|c: char| c.is_whitespace() || c == '-').collect();
        let mut wi = 0;
        q.iter().all(|qw| {
            while wi < words.len() {
                wi += 1;
                if words[wi - 1].to_lowercase().starts_with(qw.as_str()) {
                    return true;
                }
            }
            false
        })
    })
}

/// Fuzzy subsequence match score (higher is better).
pub fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    let q: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    if q.is_empty() {
        return Some(0);
    }
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let mut score = 0;
    let mut qi = 0;
    let mut last: Option<usize> = None;
    for (i, c) in t.iter().enumerate() {
        if qi < q.len() && *c == q[qi] {
            score += 10;
            if last == Some(i.wrapping_sub(1)) {
                score += 15;
            }
            if i == 0 || !t[i - 1].is_alphanumeric() {
                score += 20;
            }
            last = Some(i);
            qi += 1;
        }
    }
    if qi < q.len() {
        return None;
    }
    Some(score - t.len() as i32 / 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_unique() {
        let mut seen: Vec<(String, Cmd)> = Vec::new();
        for c in Cmd::all().into_iter().filter(|c| !matches!(c, Cmd::Pixel(_))) {
            for k in c.meta().keys {
                let s = format_shortcut(k);
                if let Some((_, o)) = seen.iter().find(|(x, _)| *x == s) {
                    panic!("{s} bound to both {o:?} and {c:?}");
                }
                seen.push((s, c));
            }
        }
    }

    /// Pixel mode keys are unique among themselves, and only override the
    /// commands that still work there on purpose.
    #[test]
    fn pixel_shortcuts_are_unique() {
        let mut seen: Vec<(String, PixelCmd)> = Vec::new();
        for c in PixelCmd::ALL {
            for k in Cmd::Pixel(c).meta().keys {
                let s = format_shortcut(k);
                if let Some((_, o)) = seen.iter().find(|(x, _)| *x == s) {
                    panic!("{s} bound to both {o:?} and {c:?}");
                }
                seen.push((s, c));
            }
        }
        // In Pixel mode the other commands reached are those with Ctrl / Cmd
        // and a few plain keys (see ui::handle_keys).
        let overridden = [Cmd::NewObject, Cmd::QuickExport, Cmd::Duplicate, Cmd::RotateZ];
        for c in Cmd::all().into_iter().filter(|c| !matches!(c, Cmd::Pixel(_)) && !overridden.contains(c)) {
            for k in c.meta().keys.iter().filter(|k| k.modifiers.command || matches!(c, Cmd::SwapColors | Cmd::Palette | Cmd::ToggleMode | Cmd::ToggleStudio)) {
                let s = format_shortcut(k);
                if let Some((_, o)) = seen.iter().find(|(x, _)| *x == s) {
                    panic!("{s} bound to both {o:?} (Pixel mode) and {c:?}");
                }
            }
        }
    }

    #[test]
    fn tool_names_resolve() {
        assert_eq!(tool_by_name("build"), Some(Tool::Build));
        assert_eq!(tool_by_name("Sketch Rectangle"), Some(Tool::SketchRect));
        assert_eq!(tool_by_name("select"), Some(Tool::Select));
    }
}
