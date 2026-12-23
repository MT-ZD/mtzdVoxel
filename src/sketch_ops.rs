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
        self.sketch.con_tool = None;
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
            // The other shapes move whole if they can (a corner pulled onto
            // a point brings its rectangle along), else they reshape.
            let movers: Vec<usize> = c.shapes().into_iter().filter(|i| *i != constraints::ORIGIN && anchor.as_ref().is_none_or(|(a, _)| a != i)).collect();
            let mut with_rigid = trial_c.clone();
            for i in &movers {
                with_rigid.extend(constraints::rigid(&shapes, *i));
            }
            // Then every shape whole (the first pick moves instead); only
            // then reshaping.
            let mut all_rigid = trial_c.clone();
            for i in c.shapes().into_iter().filter(|i| *i != constraints::ORIGIN) {
                all_rigid.extend(constraints::rigid(&shapes, i));
            }
            let none = HashSet::new();
            let attempts: [(&[Constraint], &HashSet<(usize, usize)>); 4] = [(&with_rigid, &held), (&all_rigid, &none), (&trial_c, &held), (&trial_c, &none)];
            // Dimensions and locks hold already: nothing to move.
            let measures = matches!(c, Constraint::Fixed { .. } | Constraint::Diameter { .. } | Constraint::Distance { .. } | Constraint::DistU { .. } | Constraint::DistV { .. } | Constraint::LineDistance { .. } | Constraint::Angle { .. });
            let mut solved = false;
            for (cs, h) in attempts {
                if measures && cs.len() != trial_c.len() {
                    continue;
                }
                trial_s = shapes.clone();
                if constraints::solve(&mut trial_s, cs, h) {
                    solved = true;
                    break;
                }
            }
            if !solved {
                conflict = true;
                continue;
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

    /// A constraint key or button: with picks that fit, add it once;
    /// otherwise start the constraint tool (pick until it fits, Esc ends).
    pub fn constraint_command(&mut self, kind: Kind) {
        let Some(sk) = self.active_sketch() else { return };
        let picked = Picked { shapes: &sk.shapes, elems: &self.sketch.elems, selected: &self.sketch.selected };
        let state = picked.state(kind);
        if self.sketch.con_tool.is_none() && matches!(state, constraints::PickState::Ready | constraints::PickState::ReadyMore) {
            self.add_constraint(kind);
            return;
        }
        if self.sketch.con_tool == Some(kind) {
            // Pressed again: apply what's picked, else stop.
            if matches!(state, constraints::PickState::Ready | constraints::PickState::ReadyMore) && !self.sketch.elems.is_empty() {
                self.add_constraint(kind);
            } else {
                self.end_constraint_tool();
            }
            return;
        }
        if state != constraints::PickState::Partial || self.sketch.elems.is_empty() {
            self.sketch.elems.clear();
        }
        self.sketch.selected.clear();
        self.sketch.con_sel = None;
        self.sketch.con_tool = Some(kind);
        if self.tool != Tool::SketchSelect {
            self.set_tool(Tool::SketchSelect);
            self.sketch.con_tool = Some(kind);
        }
    }

    pub fn end_constraint_tool(&mut self) {
        self.sketch.con_tool = None;
        self.sketch.elems.clear();
    }

    /// The constraint tool picked `e`: add it (or take it back out), and
    /// make the constraint as soon as the picks can't mean anything else.
    pub fn constraint_tool_pick(&mut self, e: constraints::Elem) {
        let Some(kind) = self.sketch.con_tool else { return };
        if let Some(i) = self.sketch.elems.iter().position(|x| *x == e) {
            self.sketch.elems.remove(i);
            return;
        }
        self.sketch.elems.push(e);
        let state = |app: &App| app.active_sketch().map(|sk| Picked { shapes: &sk.shapes, elems: &app.sketch.elems, selected: &[] }.state(kind)).unwrap_or(constraints::PickState::Invalid);
        let mut st = state(self);
        if st == constraints::PickState::Invalid {
            // Doesn't go with the earlier picks: start over from this one.
            self.sketch.elems = vec![e];
            st = state(self);
            if st == constraints::PickState::Invalid {
                self.sketch.elems.clear();
                self.notify(format!("{} can't use that: pick {}", kind.name(), kind.prompt()));
                return;
            }
        }
        if st == constraints::PickState::Ready {
            self.add_constraint(kind);
            self.sketch.con_tool = Some(kind);
        }
    }

    /// A click on empty space with the constraint tool: apply what's
    /// picked if it makes the constraint, else clear the picks.
    pub fn constraint_tool_empty_click(&mut self) {
        if !self.apply_constraint_tool() {
            self.sketch.elems.clear();
        }
    }

    /// Enter with the constraint tool: make the constraint from the picks.
    pub fn apply_constraint_tool(&mut self) -> bool {
        let Some(kind) = self.sketch.con_tool else { return false };
        let ok = !self.sketch.elems.is_empty()
            && self.active_sketch().is_some_and(|sk| matches!(Picked { shapes: &sk.shapes, elems: &self.sketch.elems, selected: &[] }.state(kind), constraints::PickState::Ready | constraints::PickState::ReadyMore));
        if ok {
            self.add_constraint(kind);
        }
        ok
    }

    /// Constraints inferred while drawing shape `i` (its points snapped to
    /// other points, edges or circles). Ones that conflict or add nothing
    /// are skipped. Part of the drawing's undo step.
    pub fn add_inferred(&mut self, i: usize, snaps: &[(constraints::Pt, constraints::Elem)]) {
        let new: Vec<Constraint> = snaps.iter().filter_map(|(pt, e)| infer(constraints::PointRef { shape: i, pt: *pt }, *e)).collect();
        self.add_quietly(new);
    }

    /// Add constraints that hold already (or nearly), skipping conflicting
    /// and redundant ones, without asking.
    pub fn add_quietly(&mut self, new: Vec<Constraint>) {
        let Some(sk) = self.active_sketch() else { return };
        let id = sk.id;
        let mut shapes = sk.shapes.clone();
        let mut cons = sk.constraints.clone();
        let mut free = constraints::analyze(&shapes, &cons).free;
        for c in new {
            let mut ts = shapes.clone();
            let mut tc = cons.clone();
            tc.push(c);
            if !constraints::solve(&mut ts, &tc, &HashSet::new()) {
                continue;
            }
            let f = constraints::analyze(&ts, &tc).free;
            if f >= free {
                continue;
            }
            free = f;
            shapes = ts;
            cons = tc;
        }
        if let Some(sk) = self.doc.sketch_mut(id) {
            sk.shapes = shapes;
            sk.constraints = cons;
        }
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
    /// convert with the document scale. Arithmetic works, each number with
    /// its own unit: "144/3", "1m/3", "2m + 10cm", "(40 - 8) * 2".
    pub fn parse_length(&self, text: &str) -> Option<f64> {
        parse_length(text, self.doc.vpm as f64)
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
        let (start, start_snap) = self.sketch.draft.as_ref().map(|d| (d.start, d.snap)).unwrap_or_default();
        // The far corner / rim point snapped too (typed sizes move it).
        let end_snap = self.sketch.snap_to.filter(|_| self.sketch.draft.as_ref().is_some_and(|d| d.fields.iter().all(|f| f.trim().is_empty())));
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
        let made = shape.clone();
        s.push_shape(shape, self.sketch.construction);
        s.visible = true;
        // Snapped points become constraints.
        let corner = |a: DVec2, b: DVec2, q: DVec2| {
            let (lo, hi) = (a.min(b), a.max(b));
            let (x, y) = ((q.x - hi.x).abs() < (q.x - lo.x).abs(), (q.y - hi.y).abs() < (q.y - lo.y).abs());
            constraints::Pt::Corner(match (x, y) {
                (false, false) => 0,
                (true, false) => 1,
                (true, true) => 2,
                (false, true) => 3,
            })
        };
        let mut snaps = Vec::new();
        let mut extra = Vec::new();
        match made {
            Shape::Rect { a, b } => {
                snaps.extend(start_snap.map(|e| (corner(a, b, start), e)));
                snaps.extend(end_snap.map(|e| (corner(a, b, cursor), e)));
            }
            Shape::Circle { .. } => {
                snaps.extend(start_snap.map(|e| (constraints::Pt::Center, e)));
                // A rim through a point.
                if let Some(constraints::Elem::Point(p)) = end_snap {
                    extra.push(Constraint::PointOnCircle { p, c: i });
                }
            }
            Shape::Polygon { .. } => {}
        }
        self.add_inferred(i, &snaps);
        self.add_quietly(extra);
    }

    /// Selected shapes become construction (or, if all already are,
    /// ordinary again); with nothing selected, new shapes switch.
    pub fn toggle_construction(&mut self) {
        let Some(id) = self.sketch.active else { return };
        let Some(sk) = self.doc.sketch(id) else { return };
        let sel: Vec<usize> = self.sketch.selected.iter().copied().filter(|i| *i < sk.shapes.len()).collect();
        if sel.is_empty() {
            self.sketch.construction = !self.sketch.construction;
            self.notify(if self.sketch.construction { "New shapes are construction (K again: ordinary)" } else { "New shapes are ordinary" });
            return;
        }
        let on = !sel.iter().all(|i| sk.is_construction(*i));
        self.checkpoint(if on { "Construction" } else { "Not Construction" });
        if let Some(sk) = self.doc.sketch_mut(id) {
            for i in sel {
                sk.set_construction(i, on);
            }
        }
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
            if ch.is_ascii_digit() || matches!(ch, '.' | ',' | '-' | '+' | '*' | '/' | '(' | ')' | 'm' | 'c' | 'v' | 'o' | 'x' | ' ') {
                d.fields[d.field].push(ch);
            }
        }
    }
}

/// A length in voxels from `text` (see [`App::parse_length`]); `vpm`
/// voxels per metre.
pub fn parse_length(text: &str, vpm: f64) -> Option<f64> {
    let t = text.trim().to_lowercase().replace(',', ".").replace('×', "*").replace('÷', "/");
    // Each number with its unit becomes "(number * voxels per unit)".
    let c: Vec<char> = t.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i].is_ascii_digit() || (c[i] == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let st = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            let num: f64 = c[st..i].iter().collect::<String>().parse().ok()?;
            let mut j = i;
            while j < c.len() && c[j] == ' ' {
                j += 1;
            }
            let us = j;
            while j < c.len() && c[j].is_ascii_alphabetic() {
                j += 1;
            }
            let unit: String = c[us..j].iter().collect();
            let k = match unit.as_str() {
                "" => 1.0,
                "vox" | "v" => 1.0,
                "mm" => vpm / 1000.0,
                "cm" => vpm / 100.0,
                "m" => vpm,
                _ => return None,
            };
            if !unit.is_empty() {
                i = j;
            }
            out.push_str(&format!("({num}*{k})"));
        } else if c[i].is_ascii_alphabetic() {
            // A unit with no number before it.
            return None;
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    crate::ui::widgets::eval_expr(&out).filter(|v| v.is_finite())
}

/// The constraint a snap implies: the point on what it snapped to.
pub fn infer(p: constraints::PointRef, e: constraints::Elem) -> Option<Constraint> {
    use constraints::Elem;
    match e {
        Elem::Point(q) if q.shape != p.shape => Some(Constraint::Coincident { a: q, b: p }),
        Elem::Edge(l) if l.shape != p.shape => Some(Constraint::PointOnLine { p, e: l }),
        Elem::Curve(c) if c != p.shape => Some(Constraint::PointOnCircle { p, c }),
        _ => None,
    }
}

fn kind_hint(kind: Kind) -> String {
    format!("{}: pick {}", kind.name(), kind.prompt())
}

/// A number without trailing zeros (up to 3 decimals).
pub fn fmt_num(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod length_tests {
    use super::parse_length;

    #[test]
    fn lengths_with_units_and_arithmetic() {
        let p = |t: &str| parse_length(t, 16.0);
        assert_eq!(p("12"), Some(12.0));
        assert_eq!(p("1m"), Some(16.0));
        assert_eq!(p("50 cm"), Some(8.0));
        assert_eq!(p("1,5m"), Some(24.0));
        assert_eq!(p("144/3"), Some(48.0));
        assert_eq!(p("1m/4"), Some(4.0));
        assert_eq!(p("2m + 50cm"), Some(40.0));
        assert_eq!(p("(40 - 8) * 2"), Some(64.0));
        assert_eq!(p("3 × 4vox"), Some(12.0));
        assert_eq!(p("-2"), Some(-2.0));
        assert_eq!(p("1km"), None);
        assert_eq!(p("m"), None);
        assert_eq!(p("4/0"), None);
        assert_eq!(p("2+"), None);
    }
}
