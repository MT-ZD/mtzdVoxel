//! Sketch editing that goes through the constraint solver: moving shapes
//! and handles, adding and removing constraints, typing dimensions.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use glam::DVec2;

use crate::app::{App, Tool};
use crate::constraints::{self, Constraint, Dof, Kind, Picked};
use crate::sketch::{Shape, Sketch};

impl App {
    pub fn active_sketch(&self) -> Option<&Sketch> {
        self.sketch.active.and_then(|id| self.doc.sketch(id))
    }

    /// Drop picked points / edges and the constraint selection.
    pub fn clear_sketch_picks(&mut self) {
        self.sketch.elems.clear();
        self.sketch.con_sel = None;
        self.sketch.con_hover = None;
        self.sketch.dim_edit = None;
    }

    /// Replace shapes of the active sketch with edited versions, then let
    /// the constraints follow. `edits`: (shape, new shape, the parameters
    /// the user set directly). Returns false when the constraints can't
    /// hold (nothing changes).
    pub fn edit_shapes(&mut self, edits: &[(usize, Shape, Vec<usize>)]) -> bool {
        let Some(sk) = self.active_sketch() else { return false };
        let id = sk.id;
        let mut shapes = sk.shapes.clone();
        let mut held = HashSet::new();
        for (i, cand, hp) in edits {
            let Some(cur) = shapes.get_mut(*i) else { continue };
            let constrained = sk.constraints.iter().any(|c| c.shapes().contains(i));
            if !constrained || constraints::param_count(cur) != constraints::param_count(cand) {
                *cur = cand.clone();
            } else {
                let p = constraints::params(cand);
                for &k in hp {
                    constraints::set_param(cur, k, p[k]);
                }
            }
            held.extend(hp.iter().map(|k| (*i, *k)));
        }
        if !constraints::solve(&mut shapes, &sk.constraints, &held) {
            return false;
        }
        if let Some(sk) = self.doc.sketch_mut(id) {
            sk.shapes = shapes;
        }
        true
    }

    /// Move whole shapes by `d` (constraints permitting).
    pub fn translate_shapes(&mut self, ids: &[usize], from: &[(usize, Shape)], d: glam::DVec2) -> bool {
        let edits: Vec<(usize, Shape, Vec<usize>)> = from
            .iter()
            .filter(|(i, _)| ids.contains(i))
            .map(|(i, s)| {
                let mut s = s.clone();
                s.translate(d);
                let n = constraints::param_count(&s);
                (*i, s, (0..n).collect())
            })
            .collect();
        self.edit_shapes(&edits)
    }

    /// Add constraints of `kind` for the current picks.
    pub fn add_constraint(&mut self, kind: Kind) -> bool {
        let Some(sk) = self.active_sketch() else { return false };
        let id = sk.id;
        let picked = Picked { shapes: &sk.shapes, elems: &self.sketch.elems, selected: &self.sketch.selected };
        let new = picked.build(kind);
        let anchor = picked.anchor();
        if new.is_empty() {
            self.notify(kind_hint(kind));
            return false;
        }
        let mut shapes = sk.shapes.clone();
        let mut cons = sk.constraints.clone();
        let mut free = constraints::analyze(&shapes, &cons).free;
        let (mut added, mut conflict, mut redundant) = (0, false, false);
        for c in new {
            let mut trial_s = shapes.clone();
            let mut trial_c = cons.clone();
            trial_c.push(c);
            // The first pick stays where it is if it can (a lock already
            // holds itself).
            let held: HashSet<(usize, usize)> = match &anchor {
                Some((a, ps)) if c.shapes().contains(a) && !matches!(c, Constraint::Fixed { .. }) => ps.iter().map(|k| (*a, *k)).collect(),
                _ => HashSet::new(),
            };
            if !constraints::solve(&mut trial_s, &trial_c, &held) {
                trial_s = shapes.clone();
                if !constraints::solve(&mut trial_s, &trial_c, &HashSet::new()) {
                    conflict = true;
                    continue;
                }
            }
            let f = constraints::analyze(&trial_s, &trial_c).free;
            if f >= free {
                redundant = true;
                continue;
            }
            free = f;
            shapes = trial_s;
            cons = trial_c;
            added += 1;
        }
        if added == 0 {
            self.notify(if conflict { format!("{} would conflict with the other constraints", kind.name()) } else { "Already fixed by the other constraints".to_string() });
            return false;
        }
        self.checkpoint(&format!("Add {}", kind.name()));
        let n = cons.len();
        if let Some(sk) = self.doc.sketch_mut(id) {
            sk.shapes = shapes;
            sk.constraints = cons;
        }
        self.sketch.elems.clear();
        self.sketch.con_sel = Some(n - 1);
        if kind == Kind::Dimension && added == 1 {
            self.open_dimension(n - 1);
        }
        if conflict || redundant {
            self.notify(format!("Added {added}; the rest {}", if conflict { "would conflict" } else { "were already fixed" }));
        }
        true
    }

    /// Start typing a new value for dimension `i`.
    pub fn open_dimension(&mut self, i: usize) {
        let Some(v) = self.active_sketch().and_then(|s| s.constraints.get(i)).and_then(|c| c.value()) else { return };
        self.sketch.dim_edit = Some((i, fmt_num(v), true));
        self.sketch.con_sel = Some(i);
    }

    pub fn delete_constraint(&mut self, i: usize) {
        let Some(id) = self.sketch.active else { return };
        if self.doc.sketch(id).is_none_or(|s| i >= s.constraints.len()) {
            return;
        }
        self.checkpoint("Delete Constraint");
        if let Some(s) = self.doc.sketch_mut(id) {
            s.constraints.remove(i);
        }
        self.sketch.con_sel = None;
        self.sketch.con_hover = None;
        self.sketch.dim_edit = None;
    }

    /// Give dimension `i` a new value; the shapes follow.
    pub fn set_dimension(&mut self, i: usize, v: f64) -> bool {
        let Some(sk) = self.active_sketch() else { return false };
        let id = sk.id;
        let Some(c) = sk.constraints.get(i) else { return false };
        if v <= 0.0 && !matches!(c, Constraint::DistU { .. } | Constraint::DistV { .. }) {
            self.notify("A dimension must be larger than zero");
            return false;
        }
        if c.value().is_some_and(|old| (old - v.abs()).abs() < 1e-9) {
            return true;
        }
        let mut cons = sk.constraints.clone();
        cons[i].set_value(v);
        let mut shapes = sk.shapes.clone();
        if !constraints::solve(&mut shapes, &cons, &HashSet::new()) {
            self.notify("That value conflicts with the other constraints");
            return false;
        }
        let label = "Edit Dimension";
        if self.history.undo.last().is_none_or(|s| s.label != label) || !self.history.redo.is_empty() {
            self.checkpoint(label);
        }
        self.dirty = true;
        if let Some(s) = self.doc.sketch_mut(id) {
            s.shapes = shapes;
            s.constraints = cons;
        }
        true
    }

    /// Switch a point-to-point dimension between straight, first-axis and
    /// second-axis distance (measured from the current geometry).
    pub fn cycle_dimension(&mut self, i: usize) {
        let Some(sk) = self.active_sketch() else { return };
        let id = sk.id;
        let Some(c) = sk.constraints.get(i).copied() else { return };
        let pos = |r: constraints::PointRef| sk.shapes.get(r.shape).and_then(|s| constraints::point(s, r.pt)).unwrap_or_default();
        let next = match c {
            Constraint::Distance { a, b, .. } => Constraint::DistU { a, b, d: pos(b).x - pos(a).x },
            Constraint::DistU { a, b, .. } => Constraint::DistV { a, b, d: pos(b).y - pos(a).y },
            Constraint::DistV { a, b, .. } => Constraint::Distance { a, b, d: (pos(b) - pos(a)).length() },
            _ => return,
        };
        let mut cons = sk.constraints.clone();
        cons[i] = next;
        let mut shapes = sk.shapes.clone();
        if !constraints::solve(&mut shapes, &cons, &HashSet::new()) {
            self.notify("That direction conflicts with the other constraints");
            return;
        }
        self.checkpoint("Change Dimension");
        if let Some(s) = self.doc.sketch_mut(id) {
            s.shapes = shapes;
            s.constraints = cons;
        }
    }

    /// Degrees of freedom of the active sketch (cached).
    pub fn sketch_dof(&mut self) -> Option<Dof> {
        let sk = self.active_sketch()?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        sk.id.hash(&mut h);
        format!("{:?}{:?}", sk.shapes, sk.constraints).hash(&mut h);
        let key = h.finish();
        if let Some((k, d)) = &self.sketch.dof {
            if *k == key {
                return Some(d.clone());
            }
        }
        let d = constraints::analyze(&sk.shapes, &sk.constraints);
        self.sketch.dof = Some((key, d.clone()));
        Some(d)
    }

    /// Parse a typed length: plain numbers are voxels; "m", "cm" and "mm"
    /// convert with the document scale.
    pub fn parse_length(&self, text: &str) -> Option<f64> {
        let t = text.trim().to_lowercase().replace(',', ".");
        let vpm = self.doc.vpm as f64;
        for (suffix, k) in [("vox", 1.0), ("mm", vpm / 1000.0), ("cm", vpm / 100.0), ("m", vpm), ("v", 1.0)] {
            if let Some(n) = t.strip_suffix(suffix) {
                return n.trim().parse::<f64>().ok().map(|v| v * k);
            }
        }
        t.parse::<f64>().ok()
    }
}

impl App {
    /// The shape the draft makes with the pointer at `cursor`, and the typed
    /// sizes (width / height, or diameter) that should become dimensions.
    pub fn draft_shape(&self, cursor: DVec2) -> Option<(Shape, [Option<f64>; 2])> {
        let d = self.sketch.draft.as_ref()?;
        let typed = |i: usize| self.parse_length(&d.fields[i]).filter(|v| *v > 0.0);
        match self.tool {
            Tool::SketchRect => {
                let (tw, th) = (typed(0), typed(1));
                let delta = cursor - d.start;
                // Typed sizes keep the side the pointer is on.
                let sx = if delta.x < 0.0 { -1.0 } else { 1.0 };
                let sy = if delta.y < 0.0 { -1.0 } else { 1.0 };
                let w = tw.map(|w| w * sx).unwrap_or(delta.x);
                let h = th.map(|h| h * sy).unwrap_or(delta.y);
                let end = d.start + DVec2::new(w, h);
                (w != 0.0 && h != 0.0).then(|| (Shape::Rect { a: d.start.min(end), b: d.start.max(end) }, [tw, th]))
            }
            Tool::SketchCircle => {
                let td = typed(0);
                let r = td.map(|v| v / 2.0).unwrap_or((cursor - d.start).length());
                (r >= 0.5).then(|| (Shape::Circle { c: d.start, r }, [td, None]))
            }
            _ => None,
        }
    }

    /// Place the draft (second click / Enter): add the shape and turn typed
    /// sizes into dimensions.
    pub fn place_draft(&mut self) {
        let Some(cursor) = self.sketch.cursor.or(self.sketch.draft.as_ref().map(|d| d.start)) else { return };
        let made = self.draft_shape(cursor);
        self.sketch.draft = None;
        let (Some((shape, typed)), Some(id)) = (made, self.sketch.active) else {
            self.notify("Too small: move the pointer or type a size");
            return;
        };
        self.checkpoint(&format!("Sketch {}", shape.kind_name()));
        let Some(s) = self.doc.sketch_mut(id) else { return };
        let i = s.shapes.len();
        let p = |pt| constraints::PointRef { shape: i, pt };
        match &shape {
            Shape::Rect { a, b } => {
                if typed[0].is_some() {
                    s.constraints.push(Constraint::DistU { a: p(constraints::Pt::Corner(0)), b: p(constraints::Pt::Corner(1)), d: b.x - a.x });
                }
                if typed[1].is_some() {
                    s.constraints.push(Constraint::DistV { a: p(constraints::Pt::Corner(0)), b: p(constraints::Pt::Corner(3)), d: b.y - a.y });
                }
            }
            Shape::Circle { r, .. } => {
                if typed[0].is_some() {
                    s.constraints.push(Constraint::Diameter { shape: i, d: r * 2.0 });
                }
            }
            Shape::Polygon { .. } => {}
        }
        s.shapes.push(shape);
        s.visible = true;
    }

    /// Keys while a draft is open: typing sizes, Tab, Enter, Esc. Every
    /// key is used (letters are units, not shortcuts).
    pub fn draft_key(&mut self, key: egui::Key) {
        use egui::Key;
        let fields = if self.tool == Tool::SketchRect { 2 } else { 1 };
        match key {
            Key::Enter => self.place_draft(),
            Key::Escape => self.sketch.draft = None,
            Key::Tab => {
                if let Some(d) = &mut self.sketch.draft {
                    d.field = (d.field + 1) % fields;
                }
            }
            Key::Backspace => {
                if let Some(d) = &mut self.sketch.draft {
                    d.fields[d.field].pop();
                }
            }
            _ => {}
        }
    }

    /// Typed characters while a draft is open go into its active field.
    pub fn draft_text(&mut self, text: &str) {
        let Some(d) = &mut self.sketch.draft else { return };
        for ch in text.chars() {
            if ch.is_ascii_digit() || matches!(ch, '.' | ',' | '-' | 'm' | 'c' | 'v' | 'o' | 'x' | ' ') {
                d.fields[d.field].push(ch);
            }
        }
    }
}

fn kind_hint(kind: Kind) -> &'static str {
    match kind {
        Kind::Lock => "Lock: pick one or more points first",
        Kind::Coincident => "Coincident: pick two points (Shift-click handles)",
        Kind::Concentric => "Concentric: select two circles or rectangles",
        Kind::Align => "Align: pick two points, a polygon edge, or two shapes",
        Kind::Dimension => "Dimension: pick an edge or two points, or select a circle or rectangle",
        Kind::Equal => "Equal: pick two edges, or select two circles",
        Kind::Parallel | Kind::Perpendicular => "Pick two edges (one may be a rectangle side)",
        Kind::Midpoint => "Midpoint: pick a point and an edge",
    }
}

/// A number without trailing zeros (up to 3 decimals).
pub fn fmt_num(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}
