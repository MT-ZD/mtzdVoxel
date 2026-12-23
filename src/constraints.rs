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

/// Shape index of the sketch's own references: its origin point
/// (`PointRef { shape: ORIGIN, pt: Pt::Center }`) and axes (`EdgeRef {
/// shape: ORIGIN, edge: 0 }` along the first axis, `edge: 1` the second).
/// They never move.
pub const ORIGIN: usize = usize::MAX;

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
    /// A circle's rim (the shape index).
    Curve(usize),
}

impl Elem {
    pub fn shape(&self) -> usize {
        match self {
            Elem::Point(p) => p.shape,
            Elem::Edge(e) => e.shape,
            Elem::Curve(c) => *c,
        }
    }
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
    /// The point lies on the edge's line.
    PointOnLine { p: PointRef, e: EdgeRef },
    /// The point lies on the circle's rim.
    PointOnCircle { p: PointRef, c: usize },
    /// The edge's line touches the circle.
    TangentLine { e: EdgeRef, c: usize },
    /// Two circles touch (one inside the other when `inner`).
    TangentCircles { a: usize, b: usize, inner: bool },
    /// The points mirror each other across the edge's line.
    Symmetric { a: PointRef, b: PointRef, axis: EdgeRef },
    /// Both edges on one line.
    Collinear { a: EdgeRef, b: EdgeRef },
    /// Signed distance of the point from the edge's line (to its left).
    LineDistance { p: PointRef, e: EdgeRef, d: f64 },
    /// Angle from edge a to edge b, in degrees.
    Angle { a: EdgeRef, b: EdgeRef, deg: f64 },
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
    Tangent,
    Symmetric,
    Collinear,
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
            Kind::Tangent => "Tangent",
            Kind::Symmetric => "Symmetric",
            Kind::Collinear => "Collinear",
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
            Kind::Tangent => "T",
            Kind::Symmetric => "S",
            Kind::Parallel | Kind::Perpendicular | Kind::Collinear => return None,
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
            Constraint::PointOnLine { .. } | Constraint::PointOnCircle { .. } => Kind::Coincident,
            Constraint::TangentLine { .. } | Constraint::TangentCircles { .. } => Kind::Tangent,
            Constraint::Symmetric { .. } => Kind::Symmetric,
            Constraint::Collinear { .. } => Kind::Collinear,
            Constraint::LineDistance { .. } | Constraint::Angle { .. } => Kind::Dimension,
        }
    }

    /// An angle (its value is in degrees, not a length).
    pub fn is_angle(&self) -> bool {
        matches!(self, Constraint::Angle { .. })
    }

    /// The driving value of a dimension (always positive for display).
    pub fn value(&self) -> Option<f64> {
        match self {
            Constraint::Distance { d, .. } | Constraint::DistU { d, .. } | Constraint::DistV { d, .. } | Constraint::Diameter { d, .. } | Constraint::LineDistance { d, .. } => Some(d.abs()),
            Constraint::Angle { deg, .. } => Some(deg.abs()),
            _ => None,
        }
    }

    /// Set a dimension's value, keeping its direction.
    pub fn set_value(&mut self, v: f64) {
        let v = v.abs();
        match self {
            Constraint::Distance { d, .. } | Constraint::Diameter { d, .. } => *d = v,
            Constraint::DistU { d, .. } | Constraint::DistV { d, .. } | Constraint::LineDistance { d, .. } => *d = if *d < 0.0 { -v } else { v },
            Constraint::Angle { deg, .. } => *deg = if *deg < 0.0 { -v } else { v },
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
            Constraint::PointOnLine { e, .. } if e.shape == ORIGIN => format!("On {} axis", if e.edge == 0 { axes.0 } else { axes.1 }),
            Constraint::PointOnLine { .. } => "Point on line".into(),
            Constraint::PointOnCircle { .. } => "Point on circle".into(),
            Constraint::TangentLine { .. } | Constraint::TangentCircles { .. } => "Tangent".into(),
            Constraint::Symmetric { .. } => "Symmetric".into(),
            Constraint::Collinear { .. } => "Collinear".into(),
            Constraint::LineDistance { .. } => "Distance to line".into(),
            Constraint::Angle { .. } => "Angle".into(),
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
            Constraint::Midpoint { p, e } | Constraint::PointOnLine { p, e } | Constraint::LineDistance { p, e, .. } => vec![p.shape, e.shape],
            Constraint::PointOnCircle { p, c } => vec![p.shape, c],
            Constraint::TangentLine { e, c } => vec![e.shape, c],
            Constraint::TangentCircles { a, b, .. } => vec![a, b],
            Constraint::Symmetric { a, b, axis } => vec![a.shape, b.shape, axis.shape],
            Constraint::Collinear { a, b } | Constraint::Angle { a, b, .. } => vec![a.shape, b.shape],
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
            Constraint::Midpoint { p, e } | Constraint::PointOnLine { p, e } | Constraint::LineDistance { p, e, .. } => vec![Point(p), Edge(e)],
            Constraint::PointOnCircle { p, c } => vec![Point(p), Elem::Curve(c)],
            Constraint::TangentLine { e, c } => vec![Edge(e), Elem::Curve(c)],
            Constraint::TangentCircles { a, b, .. } => vec![Elem::Curve(a), Elem::Curve(b)],
            Constraint::Symmetric { a, b, axis } => vec![Point(a), Point(b), Edge(axis)],
            Constraint::Collinear { a, b } | Constraint::Angle { a, b, .. } => vec![Edge(a), Edge(b)],
            Constraint::Diameter { shape, .. } => vec![Elem::Curve(shape)],
            Constraint::EqualRadius { a, b } => vec![Elem::Curve(a), Elem::Curve(b)],
        }
    }

    /// The same constraint with every shape index mapped through `f`
    /// (`None` drops it).
    pub fn remap(&self, f: &dyn Fn(usize) -> Option<usize>) -> Option<Constraint> {
        // The origin and axes stay themselves.
        let f = |i: usize| if i == ORIGIN { Some(ORIGIN) } else { f(i) };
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
            Constraint::PointOnLine { p: a, e: b } => Constraint::PointOnLine { p: p(a)?, e: e(b)? },
            Constraint::PointOnCircle { p: a, c } => Constraint::PointOnCircle { p: p(a)?, c: f(c)? },
            Constraint::TangentLine { e: a, c } => Constraint::TangentLine { e: e(a)?, c: f(c)? },
            Constraint::TangentCircles { a, b, inner } => Constraint::TangentCircles { a: f(a)?, b: f(b)?, inner },
            Constraint::Symmetric { a, b, axis } => Constraint::Symmetric { a: p(a)?, b: p(b)?, axis: e(axis)? },
            Constraint::Collinear { a, b } => Constraint::Collinear { a: e(a)?, b: e(b)? },
            Constraint::LineDistance { p: a, e: b, d } => Constraint::LineDistance { p: p(a)?, e: e(b)?, d },
            Constraint::Angle { a, b, deg } => Constraint::Angle { a: e(a)?, b: e(b)?, deg },
        })
    }

    /// Residuals (zero when satisfied); `None` if a reference is invalid.
    fn residuals(&self, s: &[Shape], out: &mut Vec<f64>) -> Option<()> {
        let pt = |r: PointRef| point_at(s, r);
        let edge = |r: EdgeRef| edge_at(s, r);
        let centre = |i: usize| match s.get(i)? {
            Shape::Circle { c, .. } => Some(*c),
            _ => None,
        };
        // Signed distance of q from the line through (a, b), to its left.
        let off = |q: DVec2, (a, b): (DVec2, DVec2)| (b - a).perp_dot(q - a) / (b - a).length().max(1e-9);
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
            Constraint::PointOnLine { p, e } => out.push(off(pt(p)?, edge(e)?)),
            Constraint::PointOnCircle { p, c } => out.push((pt(p)? - centre(c)?).length() - radius(c)?),
            Constraint::TangentLine { e, c } => out.push(off(centre(c)?, edge(e)?).abs() - radius(c)?),
            Constraint::TangentCircles { a, b, inner } => {
                let d = (centre(b)? - centre(a)?).length();
                out.push(if inner { d - (radius(a)? - radius(b)?).abs() } else { d - radius(a)? - radius(b)? });
            }
            Constraint::Symmetric { a, b, axis } => {
                let (pa, pb, l) = (pt(a)?, pt(b)?, edge(axis)?);
                let dir = (l.1 - l.0).normalize_or_zero();
                out.push(off((pa + pb) * 0.5, l));
                out.push((pb - pa).dot(dir));
            }
            Constraint::Collinear { a, b } => {
                let (la, (b0, b1)) = (edge(a)?, edge(b)?);
                out.extend([off(b0, la), off(b1, la)]);
            }
            Constraint::LineDistance { p, e, d } => out.push(off(pt(p)?, edge(e)?) - d),
            Constraint::Angle { a, b, deg } => {
                let ((a0, a1), (b0, b1)) = (edge(a)?, edge(b)?);
                let (da, db) = (a1 - a0, b1 - b0);
                let ang = da.perp_dot(db).atan2(da.dot(db));
                // Wrapped to ±π, scaled by the mean length (a distance).
                let mut r = ang - deg.to_radians();
                r = (r + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
                out.push(r * (da.length() + db.length()) * 0.5);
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

/// A point of the sketch, the origin included.
pub fn point_at(s: &[Shape], r: PointRef) -> Option<DVec2> {
    if r.shape == ORIGIN {
        return Some(DVec2::ZERO);
    }
    point(s.get(r.shape)?, r.pt)
}

/// An edge's ends; the axes are unit segments from the origin.
pub fn edge_at(s: &[Shape], r: EdgeRef) -> Option<(DVec2, DVec2)> {
    if r.shape == ORIGIN {
        return Some((DVec2::ZERO, if r.edge == 0 { DVec2::X } else { DVec2::Y }));
    }
    edge_points(s.get(r.shape)?, r.edge)
}

/// Every point of a shape.
pub fn shape_points(s: &Shape) -> Vec<Pt> {
    match s {
        Shape::Rect { .. } => vec![Pt::Corner(0), Pt::Corner(1), Pt::Corner(2), Pt::Corner(3), Pt::Center],
        Shape::Circle { .. } => vec![Pt::Center],
        Shape::Polygon { pts } => (0..pts.len()).map(Pt::Vertex).collect(),
    }
}

/// How many edges a shape has (circles: none, they have a rim).
pub fn edge_count(s: &Shape) -> usize {
    match s {
        Shape::Rect { .. } => 4,
        Shape::Circle { .. } => 0,
        Shape::Polygon { pts } => pts.len(),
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

/// Temporary constraints that keep shape `i`'s size and form (it can only
/// move): used so a new relation moves a shape instead of reshaping it.
pub fn rigid(shapes: &[Shape], i: usize) -> Vec<Constraint> {
    let p = |pt| PointRef { shape: i, pt };
    match shapes.get(i) {
        Some(Shape::Rect { a, b }) => vec![Constraint::DistU { a: p(Pt::Corner(0)), b: p(Pt::Corner(1)), d: b.x - a.x }, Constraint::DistV { a: p(Pt::Corner(0)), b: p(Pt::Corner(3)), d: b.y - a.y }],
        Some(Shape::Circle { r, .. }) => vec![Constraint::Diameter { shape: i, d: r * 2.0 }],
        Some(Shape::Polygon { pts }) => {
            // A fan of triangles from the first vertex.
            let n = pts.len();
            let mut v: Vec<Constraint> = (0..n.saturating_sub(1)).map(|k| Constraint::Distance { a: p(Pt::Vertex(k)), b: p(Pt::Vertex(k + 1)), d: (pts[k + 1] - pts[k]).length() }).collect();
            v.extend((2..n.saturating_sub(1)).map(|k| Constraint::Distance { a: p(Pt::Vertex(0)), b: p(Pt::Vertex(k)), d: (pts[k] - pts[0]).length() }));
            v
        }
        None => Vec::new(),
    }
}

/// Shapes at the (sorted) indices `removed` were deleted.
pub fn remove_shapes(cons: &mut Vec<Constraint>, removed: &[usize]) {
    let f = |i: usize| (!removed.contains(&i)).then(|| i - removed.iter().filter(|r| **r < i).count());
    *cons = cons.iter().filter_map(|c| c.remap(&f)).collect();
}

/// Constraints among the duplicated shapes, for the copies (`map`: original
/// index → copy index). Locks aren't copied: the copy is somewhere else.
pub fn copy_for(cons: &[Constraint], map: &[(usize, usize)]) -> Vec<Constraint> {
    let f = |i: usize| map.iter().find(|(o, _)| *o == i).map(|(_, n)| *n);
    cons.iter().filter(|c| !matches!(c, Constraint::Fixed { .. }) && !c.shapes().contains(&ORIGIN)).filter_map(|c| c.remap(&f)).collect()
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
            Constraint::Midpoint { p, e } | Constraint::PointOnLine { p, e } | Constraint::LineDistance { p, e, .. } => {
                fix_p(p);
                fix_e(e);
            }
            Constraint::PointOnCircle { p, .. } => fix_p(p),
            Constraint::TangentLine { e, .. } => fix_e(e),
            Constraint::Symmetric { a, b, axis } => {
                fix_p(a);
                fix_p(b);
                fix_e(axis);
            }
            Constraint::Collinear { a, b } | Constraint::Angle { a, b, .. } => {
                fix_e(a);
                fix_e(b);
            }
            Constraint::Diameter { .. } | Constraint::EqualRadius { .. } | Constraint::TangentCircles { .. } => {}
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

/// How far a set of picks is towards a constraint (tool-first picking).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickState {
    /// The picks make a constraint and nothing more could be added.
    Ready,
    /// They make one, but another pick could make a different one
    /// (Enter applies what's there).
    ReadyMore,
    /// Not yet: more picks needed.
    Partial,
    /// These picks can't make this constraint.
    Invalid,
}

impl Kind {
    /// The pick combinations that make this constraint, as counts of
    /// (points, edges, circles).
    pub fn signatures(self) -> &'static [(usize, usize, usize)] {
        match self {
            Kind::Lock => &[(1, 0, 0)],
            Kind::Coincident => &[(2, 0, 0), (1, 1, 0), (1, 0, 1), (0, 0, 2)],
            Kind::Concentric => &[(0, 0, 2), (1, 0, 1)],
            Kind::Tangent => &[(0, 1, 1), (0, 0, 2)],
            Kind::Symmetric => &[(2, 1, 0)],
            Kind::Collinear | Kind::Parallel | Kind::Perpendicular => &[(0, 2, 0)],
            Kind::Dimension => &[(0, 1, 0), (0, 0, 1), (2, 0, 0), (1, 1, 0), (1, 0, 1), (0, 0, 2), (0, 2, 0), (0, 1, 1)],
            Kind::Equal => &[(0, 2, 0), (0, 0, 2)],
            Kind::Midpoint => &[(1, 1, 0)],
            Kind::Align => &[(2, 0, 0), (0, 1, 0)],
        }
    }

    /// What to pick, for the prompt.
    pub fn prompt(self) -> &'static str {
        match self {
            Kind::Lock => "a point to lock in place",
            Kind::Coincident => "two points, a point and a line or circle, or two circles",
            Kind::Concentric => "two circles, or a circle and a point",
            Kind::Tangent => "a line and a circle, or two circles",
            Kind::Symmetric => "two points, then the line to mirror them across",
            Kind::Collinear => "two lines",
            Kind::Parallel => "two lines",
            Kind::Perpendicular => "two lines",
            Kind::Dimension => "a line, a circle, two points, a point and a line, or two lines (angle)",
            Kind::Equal => "two lines, or two circles",
            Kind::Midpoint => "a point and a line",
            Kind::Align => "two points, or a slanted line",
        }
    }
}

impl Picked<'_> {
    fn points(&self) -> Vec<PointRef> {
        self.elems.iter().filter_map(|e| if let Elem::Point(p) = e { Some(*p) } else { None }).collect()
    }
    fn edges(&self) -> Vec<EdgeRef> {
        self.elems.iter().filter_map(|e| if let Elem::Edge(p) = e { Some(*p) } else { None }).collect()
    }
    fn curves(&self) -> Vec<usize> {
        self.elems.iter().filter_map(|e| if let Elem::Curve(c) = e { Some(*c) } else { None }).collect()
    }
    fn pos(&self, p: PointRef) -> DVec2 {
        point_at(self.shapes, p).unwrap_or_default()
    }
    fn ends(&self, e: EdgeRef) -> Option<(PointRef, PointRef)> {
        let (a, b) = edge_pts(self.shapes.get(e.shape)?, e.edge)?;
        Some((PointRef { shape: e.shape, pt: a }, PointRef { shape: e.shape, pt: b }))
    }
    fn is_rect_edge(&self, e: EdgeRef) -> bool {
        matches!(self.shapes.get(e.shape), Some(Shape::Rect { .. }))
    }
    /// Always horizontal or vertical: rectangle sides and the axes.
    fn fixed_dir(&self, e: EdgeRef) -> bool {
        e.shape == ORIGIN || self.is_rect_edge(e)
    }
    fn radius(&self, c: usize) -> f64 {
        match self.shapes.get(c) {
            Some(Shape::Circle { r, .. }) => *r,
            _ => 0.0,
        }
    }
    fn dir(&self, e: EdgeRef) -> DVec2 {
        edge_at(self.shapes, e).map(|(a, b)| b - a).unwrap_or(DVec2::X)
    }
    /// The point is one of the edge's own ends.
    fn on_own_edge(&self, p: PointRef, e: EdgeRef) -> bool {
        self.ends(e).is_some_and(|(a, b)| a == p || b == p)
    }

    /// Constraints of `kind` for this selection (empty if it doesn't
    /// apply). With no picked points / edges, the selected shapes count.
    pub fn build(&self, kind: Kind) -> Vec<Constraint> {
        self.build_exact(kind)
    }

    /// How far the picks are towards `kind`.
    pub fn state(&self, kind: Kind) -> PickState {
        let n = (self.points().len(), self.edges().len(), self.curves().len());
        let sigs = kind.signatures();
        let le = |s: &(usize, usize, usize)| n.0 <= s.0 && n.1 <= s.1 && n.2 <= s.2;
        let more = sigs.iter().any(|s| le(s) && *s != n);
        if self.elems.is_empty() {
            return if !self.build_exact(kind).is_empty() { PickState::Ready } else { PickState::Partial };
        }
        if !self.build_exact(kind).is_empty() {
            return if more { PickState::ReadyMore } else { PickState::Ready };
        }
        if more { PickState::Partial } else { PickState::Invalid }
    }

    /// What should stay put when a new constraint pulls things together:
    /// the last pick (the first picks move onto it: "this point, onto
    /// that line"), else the first selected shape. (shape, its parameters
    /// to hold). The origin and axes hold themselves.
    pub fn anchor(&self) -> Option<(usize, Vec<usize>)> {
        let s = |i: usize| self.shapes.get(i);
        if self.elems.last().is_some_and(|e| e.shape() == ORIGIN) {
            return None;
        }
        match self.elems.last() {
            Some(Elem::Point(p)) => Some((p.shape, point_params(s(p.shape)?, p.pt))),
            Some(Elem::Edge(e)) => {
                let (a, b) = edge_pts(s(e.shape)?, e.edge)?;
                let mut ps = point_params(s(e.shape)?, a);
                ps.extend(point_params(s(e.shape)?, b));
                ps.sort_unstable();
                ps.dedup();
                Some((e.shape, ps))
            }
            Some(Elem::Curve(c)) => Some((*c, (0..param_count(s(*c)?)).collect())),
            None => {
                let i = *self.selected.first()?;
                Some((i, (0..param_count(s(i)?)).collect()))
            }
        }
    }

    fn build_exact(&self, kind: Kind) -> Vec<Constraint> {
        let (pts, edges, curves) = (self.points(), self.edges(), self.curves());
        let n = (pts.len(), edges.len(), curves.len());
        let sel: Vec<usize> = if self.elems.is_empty() { self.selected.iter().copied().filter(|i| *i < self.shapes.len()).collect() } else { Vec::new() };
        let circle = |i: usize| matches!(self.shapes.get(i), Some(Shape::Circle { .. }));
        let centre = |i: usize| PointRef { shape: i, pt: Pt::Center };
        // Two points to relate: two picked points, one edge's ends, or two
        // shapes' centres.
        let pair: Option<(PointRef, PointRef)> = match (n, sel.len()) {
            ((2, 0, 0), _) if pts[0] != pts[1] => Some((pts[0], pts[1])),
            ((0, 1, 0), _) => self.ends(edges[0]),
            ((0, 0, 2), _) if curves[0] != curves[1] => Some((centre(curves[0]), centre(curves[1]))),
            ((1, 0, 1), _) if pts[0] != centre(curves[0]) => Some((pts[0], centre(curves[0]))),
            ((0, 0, 0), 2) if !matches!(self.shapes[sel[0]], Shape::Polygon { .. }) && !matches!(self.shapes[sel[1]], Shape::Polygon { .. }) => Some((centre(sel[0]), centre(sel[1]))),
            _ => None,
        };
        let two_edges = n == (0, 2, 0) && edges[0] != edges[1];
        let two_curves = n == (0, 0, 2) && curves[0] != curves[1];
        let concentric = match (n, sel.len()) {
            ((0, 0, 0), 2) => pair,
            _ if two_curves || n == (1, 0, 1) => pair,
            _ => None,
        };
        match kind {
            Kind::Lock if n.0 > 0 && n.1 == 0 && n.2 == 0 => pts.iter().filter(|p| p.shape != ORIGIN).map(|p| Constraint::Fixed { p: *p, at: self.pos(*p) }).collect(),
            Kind::Coincident => match n {
                (2, 0, 0) if pts[0] != pts[1] && !(pts[0].shape == ORIGIN && pts[1].shape == ORIGIN) => vec![Constraint::Coincident { a: pts[0], b: pts[1] }],
                (1, 1, 0) if !self.on_own_edge(pts[0], edges[0]) => vec![Constraint::PointOnLine { p: pts[0], e: edges[0] }],
                (1, 0, 1) if pts[0] != centre(curves[0]) => vec![Constraint::PointOnCircle { p: pts[0], c: curves[0] }],
                (0, 0, 2) if two_curves => vec![Constraint::Coincident { a: centre(curves[0]), b: centre(curves[1]) }],
                (0, 0, 0) => concentric.map(|(a, b)| vec![Constraint::Coincident { a, b }]).unwrap_or_default(),
                _ => Vec::new(),
            },
            Kind::Concentric => concentric.map(|(a, b)| vec![Constraint::Coincident { a, b }]).unwrap_or_default(),
            Kind::Tangent => match n {
                (0, 1, 1) if edges[0].shape != curves[0] => vec![Constraint::TangentLine { e: edges[0], c: curves[0] }],
                (0, 0, 2) if two_curves => {
                    let d = (self.pos(centre(curves[1])) - self.pos(centre(curves[0]))).length();
                    let inner = d < self.radius(curves[0]).max(self.radius(curves[1]));
                    vec![Constraint::TangentCircles { a: curves[0], b: curves[1], inner }]
                }
                _ => Vec::new(),
            },
            Kind::Symmetric if n == (2, 1, 0) && pts[0] != pts[1] && !self.on_own_edge(pts[0], edges[0]) && !self.on_own_edge(pts[1], edges[0]) => {
                vec![Constraint::Symmetric { a: pts[0], b: pts[1], axis: edges[0] }]
            }
            Kind::Collinear if two_edges && !(self.fixed_dir(edges[0]) && self.fixed_dir(edges[1]) && edges[0].shape == edges[1].shape) => vec![Constraint::Collinear { a: edges[0], b: edges[1] }],
            Kind::Align => {
                let Some((a, b)) = pair else { return Vec::new() };
                if n == (0, 1, 0) && self.fixed_dir(edges[0]) || n.2 > 0 {
                    return Vec::new();
                }
                let d = self.pos(b) - self.pos(a);
                vec![if d.x.abs() >= d.y.abs() { Constraint::AlongU { a, b } } else { Constraint::AlongV { a, b } }]
            }
            Kind::Dimension => {
                if sel.len() == 1 {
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
                let line_dist = |p: PointRef, e: EdgeRef| {
                    let d = edge_at(self.shapes, e).map(|l| {
                        let (a, b) = l;
                        (b - a).perp_dot(self.pos(p) - a) / (b - a).length().max(1e-9)
                    });
                    d.filter(|d| d.abs() > 1e-6).map(|d| vec![Constraint::LineDistance { p, e, d }]).unwrap_or_default()
                };
                match n {
                    (0, 0, 1) => return vec![Constraint::Diameter { shape: curves[0], d: self.radius(curves[0]) * 2.0 }],
                    (0, 1, 0) if edges[0].shape == ORIGIN => return Vec::new(),
                    (1, 1, 0) if !self.on_own_edge(pts[0], edges[0]) => return line_dist(pts[0], edges[0]),
                    (0, 1, 1) => return line_dist(centre(curves[0]), edges[0]),
                    (0, 2, 0) if two_edges => {
                        let (da, db) = (self.dir(edges[0]), self.dir(edges[1]));
                        if da.perp_dot(db).abs() < 1e-6 * da.length() * db.length() {
                            // Parallel: the gap, from the second line's first
                            // end (the axes are always the reference).
                            let (e, other) = if edges[1].shape == ORIGIN { (edges[1], edges[0]) } else { (edges[0], edges[1]) };
                            let Some((p, _)) = self.ends(other) else { return Vec::new() };
                            return line_dist(p, e);
                        }
                        if self.fixed_dir(edges[0]) && self.fixed_dir(edges[1]) {
                            return Vec::new();
                        }
                        let deg = da.perp_dot(db).atan2(da.dot(db)).to_degrees();
                        return vec![Constraint::Angle { a: edges[0], b: edges[1], deg }];
                    }
                    _ => {}
                }
                let Some((a, b)) = pair else { return Vec::new() };
                let d = self.pos(b) - self.pos(a);
                if d.length() < 1e-9 {
                    return Vec::new();
                }
                // Rectangle edges and axis-aligned pairs get axis distances.
                let axis = n == (0, 1, 0) && self.is_rect_edge(edges[0]) || d.x.abs() < 1e-9 || d.y.abs() < 1e-9;
                if axis {
                    if d.x.abs() >= d.y.abs() { vec![Constraint::DistU { a, b, d: d.x }] } else { vec![Constraint::DistV { a, b, d: d.y }] }
                } else {
                    vec![Constraint::Distance { a, b, d: d.length() }]
                }
            }
            Kind::Equal if two_edges && edges[0].shape != ORIGIN && edges[1].shape != ORIGIN => vec![Constraint::EqualLength { a: edges[0], b: edges[1] }],
            Kind::Equal if two_curves => vec![Constraint::EqualRadius { a: curves[0], b: curves[1] }],
            Kind::Equal if n == (0, 0, 0) && sel.len() == 2 && circle(sel[0]) && circle(sel[1]) => vec![Constraint::EqualRadius { a: sel[0], b: sel[1] }],
            Kind::Parallel | Kind::Perpendicular if two_edges && !(self.fixed_dir(edges[0]) && self.fixed_dir(edges[1])) => {
                vec![if kind == Kind::Parallel { Constraint::Parallel { a: edges[0], b: edges[1] } } else { Constraint::Perpendicular { a: edges[0], b: edges[1] } }]
            }
            Kind::Midpoint if n == (1, 1, 0) && !self.on_own_edge(pts[0], edges[0]) && edges[0].shape != ORIGIN => vec![Constraint::Midpoint { p: pts[0], e: edges[0] }],
            _ => Vec::new(),
        }
    }

    /// Every kind that applies to the selection.
    pub fn available(&self) -> Vec<Kind> {
        use Kind::*;
        [Dimension, Coincident, Tangent, Symmetric, Align, Lock, Equal, Parallel, Perpendicular, Collinear, Midpoint, Concentric].into_iter().filter(|k| !self.build(*k).is_empty()).collect()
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

#[cfg(test)]
mod relation_tests {
    use super::*;

    fn solved(mut s: Vec<Shape>, cons: &[Constraint]) -> Vec<Shape> {
        assert!(solve(&mut s, cons, &HashSet::new()), "{cons:?}");
        s
    }

    #[test]
    fn new_relations_solve() {
        let line = Shape::Polygon { pts: vec![DVec2::new(0.0, 0.0), DVec2::new(10.0, 3.0), DVec2::new(5.0, 9.0)] };
        let circ = Shape::Circle { c: DVec2::new(4.0, -6.0), r: 2.0 };
        let e = EdgeRef { shape: 0, edge: 0 };
        let s = solved(vec![line.clone(), circ.clone()], &[Constraint::TangentLine { e, c: 1 }]);
        let (a, b) = edge_at(&s, e).unwrap();
        let Shape::Circle { c, r } = s[1] else { panic!() };
        assert!(((b - a).perp_dot(c - a).abs() / (b - a).length() - r).abs() < 1e-5);
        // Angle between two polygon edges.
        let s = solved(vec![line.clone()], &[Constraint::Angle { a: e, b: EdgeRef { shape: 0, edge: 1 }, deg: 90.0 }]);
        let ((a0, a1), (b0, b1)) = (edge_at(&s, e).unwrap(), edge_at(&s, EdgeRef { shape: 0, edge: 1 }).unwrap());
        assert!((a1 - a0).dot(b1 - b0).abs() < 1e-4);
        // A point on the first axis, and a distance from the second.
        let o = |edge| EdgeRef { shape: ORIGIN, edge };
        let p = PointRef { shape: 1, pt: Pt::Center };
        let s = solved(vec![line.clone(), circ.clone()], &[Constraint::PointOnLine { p, e: o(0) }, Constraint::LineDistance { p, e: o(1), d: -7.0 }]);
        assert!((point_at(&s, p).unwrap() - DVec2::new(7.0, 0.0)).length() < 1e-5, "{:?}", point_at(&s, p));
        // Circles touching, outside and inside.
        let two = vec![circ.clone(), Shape::Circle { c: DVec2::new(10.0, 0.0), r: 3.0 }];
        for inner in [false, true] {
            let s = solved(two.clone(), &[Constraint::TangentCircles { a: 0, b: 1, inner }]);
            let (Shape::Circle { c: c0, r: r0 }, Shape::Circle { c: c1, r: r1 }) = (&s[0], &s[1]) else { panic!() };
            let want = if inner { (r0 - r1).abs() } else { r0 + r1 };
            assert!(((*c1 - *c0).length() - want).abs() < 1e-5);
        }
        // The origin is never a variable.
        let dof = analyze(&[circ.clone()], &[Constraint::Coincident { a: PointRef { shape: ORIGIN, pt: Pt::Center }, b: PointRef { shape: 0, pt: Pt::Center } }]);
        assert_eq!(dof.free, 1);
    }

    #[test]
    fn picks_choose_the_relation() {
        let shapes = vec![Shape::Rect { a: DVec2::ZERO, b: DVec2::new(4.0, 2.0) }, Shape::Circle { c: DVec2::new(9.0, 9.0), r: 1.0 }, Shape::Polygon { pts: vec![DVec2::new(20.0, 0.0), DVec2::new(24.0, 1.0), DVec2::new(22.0, 5.0)] }];
        let pk = |elems: &[Elem], k| Picked { shapes: &shapes, elems, selected: &[] }.build(k);
        let pt = |shape, pt| Elem::Point(PointRef { shape, pt });
        let ed = |shape, edge| Elem::Edge(EdgeRef { shape, edge });
        assert!(matches!(pk(&[pt(1, Pt::Center), ed(0, 2)], Kind::Coincident)[..], [Constraint::PointOnLine { .. }]));
        assert!(matches!(pk(&[pt(0, Pt::Corner(1)), Elem::Curve(1)], Kind::Coincident)[..], [Constraint::PointOnCircle { .. }]));
        // A rectangle's own corner can't lie on its own edge.
        assert!(pk(&[pt(0, Pt::Corner(2)), ed(0, 2)], Kind::Coincident).is_empty());
        assert!(matches!(pk(&[pt(1, Pt::Center), ed(0, 2)], Kind::Dimension)[..], [Constraint::LineDistance { .. }]));
        assert!(matches!(pk(&[ed(2, 0), ed(2, 1)], Kind::Dimension)[..], [Constraint::Angle { .. }]));
        assert!(matches!(pk(&[Elem::Curve(1)], Kind::Dimension)[..], [Constraint::Diameter { .. }]));
        assert!(matches!(pk(&[ed(2, 0), Elem::Curve(1)], Kind::Tangent)[..], [Constraint::TangentLine { .. }]));
        assert!(matches!(pk(&[ed(2, 0), ed(0, 0)], Kind::Collinear)[..], [Constraint::Collinear { .. }]));
        // Tool-first states.
        let st = |elems: &[Elem], k| Picked { shapes: &shapes, elems, selected: &[] }.state(k);
        assert_eq!(st(&[pt(1, Pt::Center)], Kind::Coincident), PickState::Partial);
        assert_eq!(st(&[pt(1, Pt::Center), pt(0, Pt::Corner(0))], Kind::Coincident), PickState::Ready);
        assert_eq!(st(&[ed(2, 0)], Kind::Dimension), PickState::ReadyMore);
        assert_eq!(st(&[pt(0, Pt::Corner(0)), pt(1, Pt::Center)], Kind::Symmetric), PickState::Partial);
        assert_eq!(st(&[ed(2, 0), ed(2, 1), ed(0, 0)], Kind::Collinear), PickState::Invalid);
    }
}
