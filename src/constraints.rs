//! Sketch constraints: geometric relations (coincident, aligned, parallel,
//! equal, …) and driving dimensions between the points and edges of sketch
//! shapes, kept true by a small numerical solver.
//!
//! Every shape is a list of parameters (rectangle: two corners, circle:
//! centre and radius, polygon: its vertices). Each constraint is one or two
//! residuals that are zero when it holds. The solver moves the free
//! parameters as little as possible (minimum-norm Newton steps) until every
//! residual is zero; parameters being dragged or typed in are held.

use std::collections::HashSet;

use glam::DVec2;
use serde::{Deserialize, Serialize};

use crate::sketch::{Handle, Shape};

/// A point of a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Pt {
    /// Rectangle corner 0..4: (a.x, a.y), (b.x, a.y), b, (a.x, b.y).
    Corner(u8),
    /// Rectangle or circle centre.
    Center,
    /// Polygon vertex.
    Vertex(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PointRef {
    pub shape: usize,
    pub pt: Pt,
}

/// Edge `edge` of a shape: rectangle edges 0..4 (bottom, right, top, left),
/// polygon edge i from vertex i to i + 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EdgeRef {
    pub shape: usize,
    pub edge: usize,
}

/// A selectable sketch element constraints apply to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Elem {
    Point(PointRef),
    Edge(EdgeRef),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Constraint {
    /// The point stays where it is.
    Fixed { p: PointRef, at: DVec2 },
    Coincident { a: PointRef, b: PointRef },
    /// Same v: the points lie on a line along the plane's first axis.
    AlongU { a: PointRef, b: PointRef },
    /// Same u: on a line along the second axis.
    AlongV { a: PointRef, b: PointRef },
    /// Straight distance.
    Distance { a: PointRef, b: PointRef, d: f64 },
    /// Signed offset b − a along the first axis.
    DistU { a: PointRef, b: PointRef, d: f64 },
    /// Signed offset b − a along the second axis.
    DistV { a: PointRef, b: PointRef, d: f64 },
    Diameter { shape: usize, d: f64 },
    EqualLength { a: EdgeRef, b: EdgeRef },
    EqualRadius { a: usize, b: usize },
    Parallel { a: EdgeRef, b: EdgeRef },
    Perpendicular { a: EdgeRef, b: EdgeRef },
    /// The point is the middle of the edge.
    Midpoint { p: PointRef, e: EdgeRef },
}

/// Constraint families, for icons, keys and the Properties tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Lock,
    Coincident,
    Align,
    Dimension,
    Equal,
    Parallel,
    Perpendicular,
    Midpoint,
    Concentric,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Lock => "Lock",
            Kind::Coincident => "Coincident",
            Kind::Align => "Align",
            Kind::Dimension => "Dimension",
            Kind::Equal => "Equal",
            Kind::Parallel => "Parallel",
            Kind::Perpendicular => "Perpendicular",
            Kind::Midpoint => "Midpoint",
            Kind::Concentric => "Concentric",
        }
    }

    pub fn key(self) -> Option<&'static str> {
        Some(match self {
            Kind::Lock => "L",
            Kind::Coincident | Kind::Concentric => "O",
            Kind::Align => "A",
            Kind::Dimension => "D",
            Kind::Equal => "=",
            Kind::Midpoint => "M",
            Kind::Parallel | Kind::Perpendicular => return None,
        })
    }
}

impl Constraint {
    pub fn kind(&self) -> Kind {
        match self {
            Constraint::Fixed { .. } => Kind::Lock,
            Constraint::Coincident { a, b } if a.pt == Pt::Center && b.pt == Pt::Center => Kind::Concentric,
            Constraint::Coincident { .. } => Kind::Coincident,
            Constraint::AlongU { .. } | Constraint::AlongV { .. } => Kind::Align,
            Constraint::Distance { .. } | Constraint::DistU { .. } | Constraint::DistV { .. } | Constraint::Diameter { .. } => Kind::Dimension,
            Constraint::EqualLength { .. } | Constraint::EqualRadius { .. } => Kind::Equal,
            Constraint::Parallel { .. } => Kind::Parallel,
            Constraint::Perpendicular { .. } => Kind::Perpendicular,
            Constraint::Midpoint { .. } => Kind::Midpoint,
        }
    }

    /// The driving value of a dimension (always positive for display).
    pub fn value(&self) -> Option<f64> {
        match self {
            Constraint::Distance { d, .. } | Constraint::DistU { d, .. } | Constraint::DistV { d, .. } | Constraint::Diameter { d, .. } => Some(d.abs()),
            _ => None,
        }
    }

    /// Set a dimension's value, keeping its direction.
    pub fn set_value(&mut self, v: f64) {
        let v = v.abs();
        match self {
            Constraint::Distance { d, .. } | Constraint::Diameter { d, .. } => *d = v,
            Constraint::DistU { d, .. } | Constraint::DistV { d, .. } => *d = if *d < 0.0 { -v } else { v },
            _ => {}
        }
    }

    /// Human label; `axes` names the plane's two axes (world X / Y / Z).
    pub fn label(&self, axes: (&str, &str)) -> String {
        match self {
            Constraint::Fixed { .. } => "Locked point".into(),
            Constraint::Coincident { .. } => self.kind().name().into(),
            Constraint::AlongU { .. } => format!("Along {}", axes.0),
            Constraint::AlongV { .. } => format!("Along {}", axes.1),
            Constraint::Distance { .. } => "Distance".into(),
            Constraint::DistU { .. } => format!("{} distance", axes.0),
            Constraint::DistV { .. } => format!("{} distance", axes.1),
            Constraint::Diameter { .. } => "Diameter".into(),
            Constraint::EqualLength { .. } => "Equal length".into(),
            Constraint::EqualRadius { .. } => "Equal radius".into(),
            Constraint::Parallel { .. } => "Parallel".into(),
            Constraint::Perpendicular { .. } => "Perpendicular".into(),
            Constraint::Midpoint { .. } => "Midpoint".into(),
        }
    }

    /// Shapes the constraint refers to.
    pub fn shapes(&self) -> Vec<usize> {
        match *self {
            Constraint::Fixed { p, .. } => vec![p.shape],
            Constraint::Coincident { a, b } | Constraint::AlongU { a, b } | Constraint::AlongV { a, b } => vec![a.shape, b.shape],
            Constraint::Distance { a, b, .. } | Constraint::DistU { a, b, .. } | Constraint::DistV { a, b, .. } => vec![a.shape, b.shape],
            Constraint::Diameter { shape, .. } => vec![shape],
            Constraint::EqualLength { a, b } | Constraint::Parallel { a, b } | Constraint::Perpendicular { a, b } => vec![a.shape, b.shape],
            Constraint::EqualRadius { a, b } => vec![a, b],
            Constraint::Midpoint { p, e } => vec![p.shape, e.shape],
        }
    }

    /// Points and edges it refers to (for highlighting).
    pub fn elems(&self) -> Vec<Elem> {
        use Elem::{Edge, Point};
        match *self {
            Constraint::Fixed { p, .. } => vec![Point(p)],
            Constraint::Coincident { a, b } | Constraint::AlongU { a, b } | Constraint::AlongV { a, b } => vec![Point(a), Point(b)],
            Constraint::Distance { a, b, .. } | Constraint::DistU { a, b, .. } | Constraint::DistV { a, b, .. } => vec![Point(a), Point(b)],
            Constraint::EqualLength { a, b } | Constraint::Parallel { a, b } | Constraint::Perpendicular { a, b } => vec![Edge(a), Edge(b)],
            Constraint::Midpoint { p, e } => vec![Point(p), Edge(e)],
            Constraint::Diameter { .. } | Constraint::EqualRadius { .. } => vec![],
        }
    }

    /// The same constraint with every shape index mapped through `f`
    /// (`None` drops it).
    pub fn remap(&self, f: &dyn Fn(usize) -> Option<usize>) -> Option<Constraint> {
        let p = |r: PointRef| f(r.shape).map(|shape| PointRef { shape, ..r });
        let e = |r: EdgeRef| f(r.shape).map(|shape| EdgeRef { shape, ..r });
        Some(match *self {
            Constraint::Fixed { p: a, at } => Constraint::Fixed { p: p(a)?, at },
            Constraint::Coincident { a, b } => Constraint::Coincident { a: p(a)?, b: p(b)? },
            Constraint::AlongU { a, b } => Constraint::AlongU { a: p(a)?, b: p(b)? },
            Constraint::AlongV { a, b } => Constraint::AlongV { a: p(a)?, b: p(b)? },
            Constraint::Distance { a, b, d } => Constraint::Distance { a: p(a)?, b: p(b)?, d },
            Constraint::DistU { a, b, d } => Constraint::DistU { a: p(a)?, b: p(b)?, d },
            Constraint::DistV { a, b, d } => Constraint::DistV { a: p(a)?, b: p(b)?, d },
            Constraint::Diameter { shape, d } => Constraint::Diameter { shape: f(shape)?, d },
            Constraint::EqualLength { a, b } => Constraint::EqualLength { a: e(a)?, b: e(b)? },
            Constraint::EqualRadius { a, b } => Constraint::EqualRadius { a: f(a)?, b: f(b)? },
            Constraint::Parallel { a, b } => Constraint::Parallel { a: e(a)?, b: e(b)? },
            Constraint::Perpendicular { a, b } => Constraint::Perpendicular { a: e(a)?, b: e(b)? },
            Constraint::Midpoint { p: a, e: b } => Constraint::Midpoint { p: p(a)?, e: e(b)? },
        })
    }

    /// Residuals (zero when satisfied); `None` if a reference is invalid.
    fn residuals(&self, s: &[Shape], out: &mut Vec<f64>) -> Option<()> {
        let pt = |r: PointRef| point(s.get(r.shape)?, r.pt);
        let edge = |r: EdgeRef| {
            let sh = s.get(r.shape)?;
            let (a, b) = edge_pts(sh, r.edge)?;
            Some((point(sh, a)?, point(sh, b)?))
        };
        let radius = |i: usize| match s.get(i)? {
            Shape::Circle { r, .. } => Some(*r),
            _ => None,
        };
        match *self {
            Constraint::Fixed { p, at } => {
                let q = pt(p)? - at;
                out.extend([q.x, q.y]);
            }
            Constraint::Coincident { a, b } => {
                let q = pt(b)? - pt(a)?;
                out.extend([q.x, q.y]);
            }
            Constraint::AlongU { a, b } => out.push(pt(b)?.y - pt(a)?.y),
            Constraint::AlongV { a, b } => out.push(pt(b)?.x - pt(a)?.x),
            Constraint::Distance { a, b, d } => out.push((pt(b)? - pt(a)?).length() - d),
            Constraint::DistU { a, b, d } => out.push(pt(b)?.x - pt(a)?.x - d),
            Constraint::DistV { a, b, d } => out.push(pt(b)?.y - pt(a)?.y - d),
            Constraint::Diameter { shape, d } => out.push(radius(shape)? * 2.0 - d),
            Constraint::EqualLength { a, b } => {
                let ((a0, a1), (b0, b1)) = (edge(a)?, edge(b)?);
                out.push((a1 - a0).length() - (b1 - b0).length());
            }
            Constraint::EqualRadius { a, b } => out.push(radius(a)? - radius(b)?),
            Constraint::Parallel { a, b } | Constraint::Perpendicular { a, b } => {
                let ((a0, a1), (b0, b1)) = (edge(a)?, edge(b)?);
                let (da, db) = (a1 - a0, b1 - b0);
                let (la, lb) = (da.length().max(1e-9), db.length().max(1e-9));
                // Scaled by the mean length so the residual is a distance.
                let m = (la + lb) * 0.5;
                let v = if matches!(self, Constraint::Parallel { .. }) { da.perp_dot(db) } else { da.dot(db) };
                out.push(v / (la * lb) * m);
            }
            Constraint::Midpoint { p, e } => {
                let (e0, e1) = edge(e)?;
                let q = pt(p)? - (e0 + e1) * 0.5;
                out.extend([q.x, q.y]);
            }
        }
        Some(())
    }
}

// ---------------------------------------------------------------------------
// Shape parameters, points and edges
// ---------------------------------------------------------------------------

pub fn params(s: &Shape) -> Vec<f64> {
    match s {
        Shape::Rect { a, b } => vec![a.x, a.y, b.x, b.y],
        Shape::Circle { c, r } => vec![c.x, c.y, *r],
        Shape::Polygon { pts } => pts.iter().flat_map(|p| [p.x, p.y]).collect(),
    }
}

pub fn param_count(s: &Shape) -> usize {
    match s {
        Shape::Rect { .. } => 4,
        Shape::Circle { .. } => 3,
        Shape::Polygon { pts } => pts.len() * 2,
    }
}

pub fn set_param(s: &mut Shape, i: usize, v: f64) {
    match s {
        Shape::Rect { a, b } => match i {
            0 => a.x = v,
            1 => a.y = v,
            2 => b.x = v,
            _ => b.y = v,
        },
        Shape::Circle { c, r } => match i {
            0 => c.x = v,
            1 => c.y = v,
            _ => *r = v,
        },
        Shape::Polygon { pts } => {
            if let Some(p) = pts.get_mut(i / 2) {
                if i % 2 == 0 {
                    p.x = v
                } else {
                    p.y = v
                }
            }
        }
    }
}

fn get_param(s: &Shape, i: usize) -> f64 {
    match s {
        Shape::Rect { a, b } => [a.x, a.y, b.x, b.y][i.min(3)],
        Shape::Circle { c, r } => [c.x, c.y, *r][i.min(2)],
        Shape::Polygon { pts } => pts.get(i / 2).map(|p| if i % 2 == 0 { p.x } else { p.y }).unwrap_or(0.0),
    }
}

pub fn point(s: &Shape, pt: Pt) -> Option<DVec2> {
    match (s, pt) {
        (Shape::Rect { a, b }, Pt::Corner(i)) => Some(match i {
            0 => *a,
            1 => DVec2::new(b.x, a.y),
            2 => *b,
            3 => DVec2::new(a.x, b.y),
            _ => return None,
        }),
        (Shape::Rect { a, b }, Pt::Center) => Some((*a + *b) * 0.5),
        (Shape::Circle { c, .. }, Pt::Center) => Some(*c),
        (Shape::Polygon { pts }, Pt::Vertex(i)) => pts.get(i).copied(),
        _ => None,
    }
}

pub fn edge_pts(s: &Shape, e: usize) -> Option<(Pt, Pt)> {
    match s {
        Shape::Rect { .. } if e < 4 => Some((Pt::Corner(e as u8), Pt::Corner(((e + 1) % 4) as u8))),
        Shape::Polygon { pts } if e < pts.len() => Some((Pt::Vertex(e), Pt::Vertex((e + 1) % pts.len()))),
        _ => None,
    }
}

pub fn edge_points(s: &Shape, e: usize) -> Option<(DVec2, DVec2)> {
    let (a, b) = edge_pts(s, e)?;
    Some((point(s, a)?, point(s, b)?))
}

/// Parameters a handle drag moves directly (held while solving).
pub fn handle_params(s: &Shape, h: Handle) -> Vec<usize> {
    match (s, h) {
        (Shape::Rect { .. }, Handle::Corner(i)) => match i {
            0 => vec![0, 1],
            1 => vec![2, 1],
            2 => vec![2, 3],
            _ => vec![0, 3],
        },
        (Shape::Rect { .. }, Handle::Edge(i)) => vec![[1, 2, 3, 0][i as usize % 4]],
        (Shape::Rect { .. }, Handle::Center) => vec![0, 1, 2, 3],
        (Shape::Circle { .. }, Handle::Center) => vec![0, 1],
        (Shape::Circle { .. }, Handle::Radius) => vec![2],
        (Shape::Polygon { .. }, Handle::Vertex(i)) => vec![i * 2, i * 2 + 1],
        _ => Vec::new(),
    }
}

/// Parameters a point depends on.
pub fn point_params(s: &Shape, pt: Pt) -> Vec<usize> {
    match (s, pt) {
        (Shape::Rect { .. }, Pt::Corner(i)) => handle_params(s, Handle::Corner(i)),
        (Shape::Rect { .. }, Pt::Center) => vec![0, 1, 2, 3],
        (Shape::Circle { .. }, Pt::Center) => vec![0, 1],
        (Shape::Polygon { .. }, Pt::Vertex(i)) => vec![i * 2, i * 2 + 1],
        _ => Vec::new(),
    }
}

/// The element a handle stands for when clicked.
pub fn handle_elem(shape: usize, s: &Shape, h: Handle) -> Option<Elem> {
    let p = |pt| Some(Elem::Point(PointRef { shape, pt }));
    match (s, h) {
        (Shape::Rect { .. }, Handle::Corner(i)) => p(Pt::Corner(i)),
        (Shape::Rect { .. }, Handle::Edge(i)) => Some(Elem::Edge(EdgeRef { shape, edge: i as usize })),
        (_, Handle::Center) => p(Pt::Center),
        (Shape::Polygon { .. }, Handle::Vertex(i)) => p(Pt::Vertex(i)),
        (Shape::Polygon { .. }, Handle::Mid(i)) => Some(Elem::Edge(EdgeRef { shape, edge: i })),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Solver
// ---------------------------------------------------------------------------

const TOL: f64 = 1e-6;

fn residuals(shapes: &[Shape], cons: &[Constraint]) -> Vec<f64> {
    let mut out = Vec::new();
    for c in cons {
        let n = out.len();
        if c.residuals(shapes, &mut out).is_none() {
            out.truncate(n);
        }
    }
    out
}

/// Parameters touched by any constraint: (shape, local index).
fn involved(shapes: &[Shape], cons: &[Constraint]) -> Vec<(usize, usize)> {
    let mut set: Vec<usize> = cons.iter().flat_map(|c| c.shapes()).filter(|i| *i < shapes.len()).collect();
    set.sort_unstable();
    set.dedup();
    set.into_iter().flat_map(|i| (0..param_count(&shapes[i])).map(move |p| (i, p))).collect()
}

/// Numerical Jacobian (rows: residuals, columns: `vars`).
fn jacobian(shapes: &mut [Shape], cons: &[Constraint], vars: &[(usize, usize)], m: usize) -> Vec<Vec<f64>> {
    let mut j = vec![vec![0.0; vars.len()]; m];
    for (k, &(s, p)) in vars.iter().enumerate() {
        let x = get_param(&shapes[s], p);
        let h = 1e-6 * x.abs().max(1.0);
        set_param(&mut shapes[s], p, x + h);
        let fp = residuals(shapes, cons);
        set_param(&mut shapes[s], p, x - h);
        let fm = residuals(shapes, cons);
        set_param(&mut shapes[s], p, x);
        if fp.len() != m || fm.len() != m {
            continue;
        }
        for r in 0..m {
            j[r][k] = (fp[r] - fm[r]) / (2.0 * h);
        }
    }
    j
}

/// Solve the dense system `a x = b` (Gaussian elimination, partial pivoting).
fn lin_solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for c in 0..n {
        let piv = (c..n).max_by(|x, y| a[*x][c].abs().total_cmp(&a[*y][c].abs()))?;
        if a[piv][c].abs() < 1e-14 {
            return None;
        }
        a.swap(c, piv);
        b.swap(c, piv);
        for r in c + 1..n {
            let f = a[r][c] / a[c][c];
            if f != 0.0 {
                for k in c..n {
                    a[r][k] -= f * a[c][k];
                }
                b[r] -= f * b[c];
            }
        }
    }
    let mut x = vec![0.0; n];
    for c in (0..n).rev() {
        let s: f64 = (c + 1..n).map(|k| a[c][k] * x[k]).sum();
        x[c] = (b[c] - s) / a[c][c];
    }
    Some(x)
}

fn norm(f: &[f64]) -> f64 {
    f.iter().map(|v| v * v).sum::<f64>().sqrt()
}

/// Make `shapes` satisfy `cons`, changing parameters not in `held` as
/// little as possible. Returns false (and leaves `shapes` untouched) when
/// the constraints can't all hold.
pub fn solve(shapes: &mut [Shape], cons: &[Constraint], held: &HashSet<(usize, usize)>) -> bool {
    if cons.is_empty() {
        return true;
    }
    let vars: Vec<(usize, usize)> = involved(shapes, cons).into_iter().filter(|v| !held.contains(v)).collect();
    let mut work: Vec<Shape> = shapes.to_vec();
    let mut f = residuals(&work, cons);
    for _ in 0..60 {
        let err = f.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        if err < TOL {
            // Clean up solver noise (14.9999999 → 15) when it stays solved.
            let mut clean = work.clone();
            for &(s, p) in &vars {
                let x = get_param(&clean[s], p);
                let r = (x * 1000.0).round() / 1000.0;
                if (x - r).abs() < 1e-5 {
                    set_param(&mut clean[s], p, r);
                }
            }
            let ok = residuals(&clean, cons).iter().all(|v| v.abs() < TOL * 10.0);
            shapes.clone_from_slice(if ok { &clean } else { &work });
            return true;
        }
        if vars.is_empty() {
            break;
        }
        let m = f.len();
        let j = jacobian(&mut work, cons, &vars, m);
        // Minimum-norm step: dx = Jᵀ (J Jᵀ + λI)⁻¹ (−f).
        let mut a = vec![vec![0.0; m]; m];
        for r in 0..m {
            for c in r..m {
                let v: f64 = (0..vars.len()).map(|k| j[r][k] * j[c][k]).sum();
                a[r][c] = v;
                a[c][r] = v;
            }
            a[r][r] += 1e-9;
        }
        let Some(y) = lin_solve(a, f.iter().map(|v| -v).collect()) else { break };
        let dx: Vec<f64> = (0..vars.len()).map(|k| (0..m).map(|r| j[r][k] * y[r]).sum()).collect();
        // Backtrack until the error drops.
        let base = norm(&f);
        let mut step = 1.0;
        let mut improved = false;
        for _ in 0..12 {
            let mut trial = work.clone();
            for (k, &(s, p)) in vars.iter().enumerate() {
                let v = get_param(&trial[s], p) + dx[k] * step;
                set_param(&mut trial[s], p, v);
            }
            let ft = residuals(&trial, cons);
            if ft.len() == m && norm(&ft) < base {
                work = trial;
                f = ft;
                improved = true;
                break;
            }
            step *= 0.5;
        }
        if !improved {
            break;
        }
    }
    false
}

/// Degrees of freedom of a sketch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dof {
    /// Free parameters left (0 = fully constrained).
    pub free: usize,
    /// Per shape: every parameter is fixed by the constraints.
    pub defined: Vec<bool>,
}

/// Count the free degrees of freedom (rank of the constraint Jacobian) and
/// find which shapes are fully defined.
pub fn analyze(shapes: &[Shape], cons: &[Constraint]) -> Dof {
    let total: usize = shapes.iter().map(param_count).sum();
    let mut defined = vec![false; shapes.len()];
    let vars = involved(shapes, cons);
    if vars.is_empty() {
        return Dof { free: total, defined };
    }
    let mut work = shapes.to_vec();
    let m = residuals(&work, cons).len();
    let mut j = jacobian(&mut work, cons, &vars, m);
    // Reduced row echelon form.
    let n = vars.len();
    let mut pivots: Vec<usize> = Vec::new();
    let mut row = 0;
    for c in 0..n {
        if row >= m {
            break;
        }
        let Some(piv) = (row..m).max_by(|a, b| j[*a][c].abs().total_cmp(&j[*b][c].abs())) else { break };
        if j[piv][c].abs() < 1e-7 {
            continue;
        }
        j.swap(row, piv);
        let d = j[row][c];
        for k in 0..n {
            j[row][k] /= d;
        }
        for r in 0..m {
            if r != row && j[r][c] != 0.0 {
                let f = j[r][c];
                for k in 0..n {
                    j[r][k] -= f * j[row][k];
                }
            }
        }
        pivots.push(c);
        row += 1;
    }
    let rank = pivots.len();
    let is_pivot: HashSet<usize> = pivots.iter().copied().collect();
    // A pivot parameter is determined when its row has no free-column terms.
    let mut determined = vec![false; n];
    for (r, &c) in pivots.iter().enumerate() {
        determined[c] = (0..n).filter(|k| !is_pivot.contains(k)).all(|k| j[r][k].abs() < 1e-7);
    }
    for (i, d) in defined.iter_mut().enumerate() {
        let mine: Vec<usize> = vars.iter().enumerate().filter(|(_, v)| v.0 == i).map(|(k, _)| k).collect();
        *d = !mine.is_empty() && mine.iter().all(|k| determined[*k]);
    }
    Dof { free: total - rank, defined }
}

// ---------------------------------------------------------------------------
// Keeping references valid when shapes change
// ---------------------------------------------------------------------------

/// Shapes at the (sorted) indices `removed` were deleted.
pub fn remove_shapes(cons: &mut Vec<Constraint>, removed: &[usize]) {
    let f = |i: usize| (!removed.contains(&i)).then(|| i - removed.iter().filter(|r| **r < i).count());
    *cons = cons.iter().filter_map(|c| c.remap(&f)).collect();
}

/// Constraints among the duplicated shapes, for the copies (`map`: original
/// index → copy index). Locks aren't copied: the copy is somewhere else.
pub fn copy_for(cons: &[Constraint], map: &[(usize, usize)]) -> Vec<Constraint> {
    let f = |i: usize| map.iter().find(|(o, _)| *o == i).map(|(_, n)| *n);
    cons.iter().filter(|c| !matches!(c, Constraint::Fixed { .. })).filter_map(|c| c.remap(&f)).collect()
}

/// A vertex was inserted into polygon `shape` at index `at`.
pub fn insert_vertex(cons: &mut [Constraint], shape: usize, at: usize) {
    let fix_p = |r: &mut PointRef| {
        if let (true, Pt::Vertex(v)) = (r.shape == shape, r.pt) {
            if v >= at {
                r.pt = Pt::Vertex(v + 1);
            }
        }
    };
    let fix_e = |r: &mut EdgeRef| {
        if r.shape == shape && r.edge >= at {
            r.edge += 1;
        }
    };
    for c in cons.iter_mut() {
        match c {
            Constraint::Fixed { p, .. } => fix_p(p),
            Constraint::Coincident { a, b } | Constraint::AlongU { a, b } | Constraint::AlongV { a, b } => {
                fix_p(a);
                fix_p(b);
            }
            Constraint::Distance { a, b, .. } | Constraint::DistU { a, b, .. } | Constraint::DistV { a, b, .. } => {
                fix_p(a);
                fix_p(b);
            }
            Constraint::EqualLength { a, b } | Constraint::Parallel { a, b } | Constraint::Perpendicular { a, b } => {
                fix_e(a);
                fix_e(b);
            }
            Constraint::Midpoint { p, e } => {
                fix_p(p);
                fix_e(e);
            }
            Constraint::Diameter { .. } | Constraint::EqualRadius { .. } => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Building constraints from a selection
// ---------------------------------------------------------------------------

/// What the user picked: points / edges, or (with none) whole shapes.
#[derive(Clone, Copy)]
pub struct Picked<'a> {
    pub shapes: &'a [Shape],
    pub elems: &'a [Elem],
    pub selected: &'a [usize],
}

impl Picked<'_> {
    fn points(&self) -> Vec<PointRef> {
        self.elems.iter().filter_map(|e| if let Elem::Point(p) = e { Some(*p) } else { None }).collect()
    }
    fn edges(&self) -> Vec<EdgeRef> {
        self.elems.iter().filter_map(|e| if let Elem::Edge(p) = e { Some(*p) } else { None }).collect()
    }
    fn pos(&self, p: PointRef) -> DVec2 {
        self.shapes.get(p.shape).and_then(|s| point(s, p.pt)).unwrap_or_default()
    }
    fn ends(&self, e: EdgeRef) -> Option<(PointRef, PointRef)> {
        let (a, b) = edge_pts(self.shapes.get(e.shape)?, e.edge)?;
        Some((PointRef { shape: e.shape, pt: a }, PointRef { shape: e.shape, pt: b }))
    }
    fn is_rect_edge(&self, e: EdgeRef) -> bool {
        matches!(self.shapes.get(e.shape), Some(Shape::Rect { .. }))
    }

    /// Constraints of `kind` for this selection (empty if it doesn't
    /// apply). Picks that don't fit fall back to the selected shapes.
    pub fn build(&self, kind: Kind) -> Vec<Constraint> {
        let v = self.build_exact(kind);
        if v.is_empty() && !self.elems.is_empty() {
            return Picked { elems: &[], ..*self }.build_exact(kind);
        }
        v
    }

    /// What should stay put when a new constraint pulls things together:
    /// the first picked point (an edge's first end), else the first
    /// selected shape. (shape, its parameters to hold).
    pub fn anchor(&self) -> Option<(usize, Vec<usize>)> {
        let s = |i: usize| self.shapes.get(i);
        match self.elems.first() {
            Some(Elem::Point(p)) => Some((p.shape, point_params(s(p.shape)?, p.pt))),
            Some(Elem::Edge(e)) => {
                let (a, _) = edge_pts(s(e.shape)?, e.edge)?;
                Some((e.shape, point_params(s(e.shape)?, a)))
            }
            None => {
                let i = *self.selected.first()?;
                Some((i, (0..param_count(s(i)?)).collect()))
            }
        }
    }

    fn build_exact(&self, kind: Kind) -> Vec<Constraint> {
        let (pts, edges) = (self.points(), self.edges());
        let sel: Vec<usize> = if self.elems.is_empty() { self.selected.iter().copied().filter(|i| *i < self.shapes.len()).collect() } else { Vec::new() };
        let circle = |i: usize| matches!(self.shapes[i], Shape::Circle { .. });
        let centre = |i: usize| PointRef { shape: i, pt: Pt::Center };
        // Two points to relate: two picked points, one edge's ends, or two
        // shapes' centres.
        let pair: Option<(PointRef, PointRef)> = match (pts.len(), edges.len(), sel.len()) {
            (2, 0, _) => Some((pts[0], pts[1])),
            (0, 1, _) => self.ends(edges[0]),
            (0, 0, 2) if !matches!(self.shapes[sel[0]], Shape::Polygon { .. }) && !matches!(self.shapes[sel[1]], Shape::Polygon { .. }) => Some((centre(sel[0]), centre(sel[1]))),
            _ => None,
        };
        match kind {
            Kind::Lock => pts.iter().map(|p| Constraint::Fixed { p: *p, at: self.pos(*p) }).collect(),
            Kind::Coincident if pts.len() == 2 => vec![Constraint::Coincident { a: pts[0], b: pts[1] }],
            Kind::Concentric if sel.len() == 2 && pair.is_some() => vec![Constraint::Coincident { a: centre(sel[0]), b: centre(sel[1]) }],
            Kind::Align => {
                let Some((a, b)) = pair else { return Vec::new() };
                if edges.len() == 1 && self.is_rect_edge(edges[0]) {
                    return Vec::new();
                }
                let d = self.pos(b) - self.pos(a);
                vec![if d.x.abs() >= d.y.abs() { Constraint::AlongU { a, b } } else { Constraint::AlongV { a, b } }]
            }
            Kind::Dimension => {
                if sel.len() == 1 && self.elems.is_empty() {
                    let i = sel[0];
                    return match &self.shapes[i] {
                        Shape::Circle { r, .. } => vec![Constraint::Diameter { shape: i, d: r * 2.0 }],
                        Shape::Rect { a, b } => {
                            let (c0, c1, c3) = (PointRef { shape: i, pt: Pt::Corner(0) }, PointRef { shape: i, pt: Pt::Corner(1) }, PointRef { shape: i, pt: Pt::Corner(3) });
                            vec![Constraint::DistU { a: c0, b: c1, d: b.x - a.x }, Constraint::DistV { a: c0, b: c3, d: b.y - a.y }]
                        }
                        Shape::Polygon { .. } => Vec::new(),
                    };
                }
                let Some((a, b)) = pair else { return Vec::new() };
                let d = self.pos(b) - self.pos(a);
                // Rectangle edges and axis-aligned pairs get axis distances.
                let axis = edges.len() == 1 && self.is_rect_edge(edges[0]) || d.x.abs() < 1e-9 || d.y.abs() < 1e-9;
                if axis {
                    if d.x.abs() >= d.y.abs() { vec![Constraint::DistU { a, b, d: d.x }] } else { vec![Constraint::DistV { a, b, d: d.y }] }
                } else {
                    vec![Constraint::Distance { a, b, d: d.length() }]
                }
            }
            Kind::Equal if edges.len() == 2 && pts.is_empty() => vec![Constraint::EqualLength { a: edges[0], b: edges[1] }],
            Kind::Equal if sel.len() == 2 && circle(sel[0]) && circle(sel[1]) => vec![Constraint::EqualRadius { a: sel[0], b: sel[1] }],
            Kind::Parallel if edges.len() == 2 && pts.is_empty() && !(self.is_rect_edge(edges[0]) && self.is_rect_edge(edges[1])) => vec![Constraint::Parallel { a: edges[0], b: edges[1] }],
            Kind::Perpendicular if edges.len() == 2 && pts.is_empty() && !(self.is_rect_edge(edges[0]) && self.is_rect_edge(edges[1])) => vec![Constraint::Perpendicular { a: edges[0], b: edges[1] }],
            Kind::Midpoint if pts.len() == 1 && edges.len() == 1 => vec![Constraint::Midpoint { p: pts[0], e: edges[0] }],
            _ => Vec::new(),
        }
    }

    /// Every kind that applies to the selection.
    pub fn available(&self) -> Vec<Kind> {
        use Kind::*;
        [Dimension, Coincident, Concentric, Align, Lock, Equal, Parallel, Perpendicular, Midpoint].into_iter().filter(|k| !self.build(*k).is_empty()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Shape {
        Shape::Rect { a: DVec2::new(x, y), b: DVec2::new(x + w, y + h) }
    }

    #[test]
    fn dimension_drives_size() {
        let mut s = vec![rect(0.0, 0.0, 4.0, 3.0)];
        let p = |pt| PointRef { shape: 0, pt };
        let cons = vec![Constraint::Fixed { p: p(Pt::Corner(0)), at: DVec2::ZERO }, Constraint::DistU { a: p(Pt::Corner(0)), b: p(Pt::Corner(1)), d: 10.0 }];
        assert!(solve(&mut s, &cons, &HashSet::new()));
        assert_eq!(point(&s[0], Pt::Corner(2)).unwrap().round(), DVec2::new(10.0, 3.0));
        let dof = analyze(&s, &cons);
        assert_eq!(dof.free, 1);
        assert!(!dof.defined[0]);
        let mut all = cons.clone();
        all.push(Constraint::DistV { a: p(Pt::Corner(0)), b: p(Pt::Corner(3)), d: 3.0 });
        let dof = analyze(&s, &all);
        assert_eq!(dof.free, 0);
        assert!(dof.defined[0]);
    }

    #[test]
    fn conflicting_constraints_fail_and_leave_shapes() {
        let mut s = vec![rect(0.0, 0.0, 4.0, 3.0)];
        let p = |pt| PointRef { shape: 0, pt };
        let cons = vec![Constraint::DistU { a: p(Pt::Corner(0)), b: p(Pt::Corner(1)), d: 10.0 }, Constraint::DistU { a: p(Pt::Corner(0)), b: p(Pt::Corner(1)), d: 5.0 }];
        let before = s.clone();
        assert!(!solve(&mut s, &cons, &HashSet::new()));
        assert_eq!(s, before);
    }

    #[test]
    fn held_parameters_stay_and_others_follow() {
        // Two circles, concentric and equal: drag the first, the second follows.
        let mut s = vec![Shape::Circle { c: DVec2::new(0.0, 0.0), r: 2.0 }, Shape::Circle { c: DVec2::new(5.0, 5.0), r: 3.0 }];
        let cons = vec![Constraint::Coincident { a: PointRef { shape: 0, pt: Pt::Center }, b: PointRef { shape: 1, pt: Pt::Center } }, Constraint::EqualRadius { a: 0, b: 1 }];
        assert!(solve(&mut s, &cons, &HashSet::new()));
        set_param(&mut s[0], 0, 20.0);
        let held: HashSet<(usize, usize)> = [(0, 0), (0, 1)].into();
        assert!(solve(&mut s, &cons, &held));
        assert!((point(&s[1], Pt::Center).unwrap() - point(&s[0], Pt::Center).unwrap()).length() < 1e-5);
        assert!((get_param(&s[0], 0) - 20.0).abs() < 1e-9);
    }

    #[test]
    fn polygon_parallel_perpendicular_and_align() {
        let mut s = vec![Shape::Polygon { pts: vec![DVec2::new(0.0, 0.0), DVec2::new(10.0, 1.0), DVec2::new(9.0, 8.0), DVec2::new(1.0, 7.0)] }];
        let e = |edge| EdgeRef { shape: 0, edge };
        let v = |i| PointRef { shape: 0, pt: Pt::Vertex(i) };
        let cons = vec![Constraint::AlongU { a: v(0), b: v(1) }, Constraint::Parallel { a: e(0), b: e(2) }, Constraint::Perpendicular { a: e(0), b: e(1) }, Constraint::EqualLength { a: e(0), b: e(1) }];
        assert!(solve(&mut s, &cons, &HashSet::new()));
        let Shape::Polygon { pts } = &s[0] else { unreachable!() };
        assert!((pts[1].y - pts[0].y).abs() < 1e-5);
        assert!((pts[2] - pts[1]).dot(pts[1] - pts[0]).abs() < 1e-3);
        assert!(((pts[2] - pts[1]).length() - (pts[1] - pts[0]).length()).abs() < 1e-5);
    }

    #[test]
    fn remapping_follows_deletes_and_inserts() {
        let p = |shape, pt| PointRef { shape, pt };
        let mut cons = vec![Constraint::Coincident { a: p(0, Pt::Center), b: p(2, Pt::Center) }, Constraint::Coincident { a: p(1, Pt::Vertex(2)), b: p(2, Pt::Center) }];
        remove_shapes(&mut cons, &[0]);
        assert_eq!(cons, vec![Constraint::Coincident { a: p(0, Pt::Vertex(2)), b: p(1, Pt::Center) }]);
        insert_vertex(&mut cons, 0, 1);
        assert_eq!(cons, vec![Constraint::Coincident { a: p(0, Pt::Vertex(3)), b: p(1, Pt::Center) }]);
    }

    #[test]
    fn selection_builds_constraints() {
        let shapes = vec![rect(0.0, 0.0, 4.0, 3.0), Shape::Circle { c: DVec2::new(10.0, 1.0), r: 2.0 }];
        let pk = Picked { shapes: &shapes, elems: &[], selected: &[0] };
        assert_eq!(pk.build(Kind::Dimension).len(), 2);
        let pk = Picked { shapes: &shapes, elems: &[], selected: &[0, 1] };
        assert!(matches!(pk.build(Kind::Align)[..], [Constraint::AlongU { .. }]));
        let el = [Elem::Point(PointRef { shape: 0, pt: Pt::Corner(2) }), Elem::Point(PointRef { shape: 1, pt: Pt::Center })];
        let pk = Picked { shapes: &shapes, elems: &el, selected: &[] };
        assert!(pk.available().contains(&Kind::Coincident));
        assert!(!pk.available().contains(&Kind::Equal));
    }
}
