//! Parametric element -> triangle mesh, plus clash detection (BVH broadphase over
//! element AABBs, exact plan-polygon x height narrowphase).
//! Walls are oriented prisms split around door and window openings (no CSG needed), mitred
//! where two walls meet end to end (`wall_joints`); doors are a frame, leaves and, when the
//! swing is known, a swing arc on the floor; windows are a frame and a pane; beams follow
//! start -> end including slope; stairs are stepped; ramps are wedges. Units: metres, Y up.
//! Functions take any `Lookup`: a `Project` for one-off calls, a `ProjectIndex` for passes
//! over every element (hashed host/opening lookups instead of scans).
use bim_core::*;
use glam::{vec2, vec3, Mat3, Vec2, Vec3};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mesh {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn append(&mut self, other: Mesh) {
        let base = self.positions.len() as u32;
        self.positions.extend(other.positions);
        self.normals.extend(other.normals);
        self.indices
            .extend(other.indices.into_iter().map(|i| i + base));
    }
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
    pub fn aabb(&self) -> Option<Aabb> {
        let first = *self.positions.first()?;
        Some(self.positions.iter().fold(
            Aabb {
                min: first,
                max: first,
            },
            |a, p| Aabb {
                min: a.min.min(*p),
                max: a.max.max(*p),
            },
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}
impl Aabb {
    pub fn intersects(&self, o: &Aabb) -> bool {
        self.min.x < o.max.x
            && self.max.x > o.min.x
            && self.min.y < o.max.y
            && self.max.y > o.min.y
            && self.min.z < o.max.z
            && self.max.z > o.min.z
    }
    pub fn volume(&self) -> f32 {
        let d = (self.max - self.min).max(Vec3::ZERO);
        d.x * d.y * d.z
    }
    pub fn intersection(&self, o: &Aabb) -> Aabb {
        Aabb {
            min: self.min.max(o.min),
            max: self.max.min(o.max),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum GeomError {
    #[error("element {0:?} has no intrinsic geometry (external mesh asset)")]
    NoGeometry(ElementId),
    #[error("door {0:?} host is not a wall")]
    DoorHostNotWall(ElementId),
    #[error(transparent)]
    Project(#[from] ProjectError),
}

/// Axis-aligned box mesh (12 triangles, flat normals, CCW).
pub fn box_mesh(b: &Aabb) -> Mesh {
    let (n, x) = (b.min, b.max);
    let faces: [(Vec3, [Vec3; 4]); 6] = [
        (
            Vec3::X,
            [
                vec3(x.x, n.y, n.z),
                vec3(x.x, x.y, n.z),
                vec3(x.x, x.y, x.z),
                vec3(x.x, n.y, x.z),
            ],
        ),
        (
            Vec3::NEG_X,
            [
                vec3(n.x, n.y, x.z),
                vec3(n.x, x.y, x.z),
                vec3(n.x, x.y, n.z),
                vec3(n.x, n.y, n.z),
            ],
        ),
        (
            Vec3::Y,
            [
                vec3(n.x, x.y, n.z),
                vec3(n.x, x.y, x.z),
                vec3(x.x, x.y, x.z),
                vec3(x.x, x.y, n.z),
            ],
        ),
        (
            Vec3::NEG_Y,
            [
                vec3(n.x, n.y, x.z),
                vec3(n.x, n.y, n.z),
                vec3(x.x, n.y, n.z),
                vec3(x.x, n.y, x.z),
            ],
        ),
        (
            Vec3::Z,
            [
                vec3(x.x, n.y, x.z),
                vec3(x.x, x.y, x.z),
                vec3(n.x, x.y, x.z),
                vec3(n.x, n.y, x.z),
            ],
        ),
        (
            Vec3::NEG_Z,
            [
                vec3(n.x, n.y, n.z),
                vec3(n.x, x.y, n.z),
                vec3(x.x, x.y, n.z),
                vec3(x.x, n.y, n.z),
            ],
        ),
    ];
    let mut m = Mesh::default();
    for (i, (nrm, quad)) in faces.iter().enumerate() {
        let base = (i * 4) as u32;
        m.positions.extend_from_slice(quad);
        m.normals.extend_from_slice(&[*nrm; 4]);
        m.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    m
}

/// Adds a convex polygon as a triangle fan, wound counter-clockwise as seen from outside
/// (along `n`), so it renders with front-face culling whichever order the corners come in.
fn face(m: &mut Mesh, verts: &[Vec3], n: Vec3) {
    if verts.len() < 3 {
        return;
    }
    let mut v = verts.to_vec();
    let mut area = Vec3::ZERO;
    for k in 1..v.len() - 1 {
        area += (v[k] - v[0]).cross(v[k + 1] - v[0]);
    }
    if area.dot(n) < 0.0 {
        v.reverse();
    }
    let base = m.positions.len() as u32;
    m.positions.extend_from_slice(&v);
    m.normals.resize(m.normals.len() + v.len(), n);
    for k in 1..v.len() as u32 - 1 {
        m.indices.extend_from_slice(&[base, base + k, base + k + 1]);
    }
}

/// Convex plan outline (x, z), any winding, extruded from `y0` up to `y1`.
fn extrude(poly: &[Vec2], y0: f32, y1: f32) -> Mesh {
    let mut m = Mesh::default();
    let c = poly.iter().copied().sum::<Vec2>() / poly.len().max(1) as f32;
    let at = |p: Vec2, y: f32| vec3(p.x, y, p.y);
    face(
        &mut m,
        &poly.iter().map(|p| at(*p, y1)).collect::<Vec<_>>(),
        Vec3::Y,
    );
    face(
        &mut m,
        &poly.iter().map(|p| at(*p, y0)).collect::<Vec<_>>(),
        Vec3::NEG_Y,
    );
    for (k, a) in poly.iter().enumerate() {
        let b = poly[(k + 1) % poly.len()];
        let e = b - *a;
        if e.length_squared() < 1e-12 {
            continue;
        }
        let mut n = vec2(e.y, -e.x).normalize();
        if n.dot((*a + b) / 2.0 - c) < 0.0 {
            n = -n;
        }
        face(
            &mut m,
            &[at(*a, y0), at(b, y0), at(b, y1), at(*a, y1)],
            vec3(n.x, 0.0, n.y),
        );
    }
    m
}

/// A wall's plan frame: `u` metres along it from its start, `v` metres to its left (walking
/// from start to end, seen from above).
#[derive(Debug, Clone, Copy)]
struct WallFrame {
    origin: Vec2,
    along: Vec2,
    left: Vec2,
}

impl WallFrame {
    fn new(start: Vec3, end: Vec3) -> Self {
        let along = vec2(end.x - start.x, end.z - start.z).normalize_or_zero();
        WallFrame {
            origin: vec2(start.x, start.z),
            along,
            // Y up, right-handed: seen from above with +x to the right, -z is "up" the page
            left: vec2(along.y, -along.x),
        }
    }
    fn at(&self, u: f32, v: f32) -> Vec2 {
        self.origin + self.along * u + self.left * v
    }
    /// Box spanning `u0..u1` along the wall and `v0..v1` across it.
    #[allow(clippy::too_many_arguments)]
    fn block(&self, u0: f32, u1: f32, v0: f32, v1: f32, y0: f32, y1: f32) -> Mesh {
        extrude(
            &[
                self.at(u0, v0),
                self.at(u1, v0),
                self.at(u1, v1),
                self.at(u0, v1),
            ],
            y0,
            y1,
        )
    }
}

/// Box whose local +X axis runs from `start` toward `end` in plan (yaw), spanning
/// [u0,u1] (plan metres) along that axis, centred laterally with `thickness`, from
/// `y0` to `y1` vertically, sheared up by `slope` (rise per plan metre; vertical
/// edges stay plumb). Used for walls (slope 0) and beams.
#[allow(clippy::too_many_arguments)]
fn oriented_segment(
    start: Vec3,
    end: Vec3,
    u0: f32,
    u1: f32,
    thickness: f32,
    y0: f32,
    y1: f32,
    slope: f32,
) -> Mesh {
    let d = end - start;
    let yaw = (-d.z).atan2(d.x);
    let rot = Mat3::from_rotation_y(yaw);
    let local = box_mesh(&Aabb {
        min: vec3(u0, y0, -thickness / 2.0),
        max: vec3(u1, y1, thickness / 2.0),
    });
    let origin = vec3(start.x, 0.0, start.z);
    let (xf, nf) = if slope == 0.0 {
        (rot, rot)
    } else {
        let m = Mat3::from_cols(rot.x_axis + Vec3::Y * slope, rot.y_axis, rot.z_axis);
        (m, m.inverse().transpose())
    };
    Mesh {
        positions: local.positions.iter().map(|p| xf * *p + origin).collect(),
        normals: local
            .normals
            .iter()
            .map(|n| (nf * *n).normalize_or_zero())
            .collect(),
        indices: local.indices,
    }
}

/// Wedge along +X: full height at x=run, zero at x=0.
fn wedge_mesh(base: Vec3, run: f32, rise: f32, width: f32) -> Mesh {
    let b = base;
    let p = [
        b,
        b + vec3(run, 0.0, 0.0),
        b + vec3(run, rise, 0.0),
        b + vec3(0.0, 0.0, width),
        b + vec3(run, 0.0, width),
        b + vec3(run, rise, width),
    ];
    let slope_n = vec3(-rise, run, 0.0).normalize_or_zero();
    let mut m = Mesh::default();
    let mut face = |verts: &[Vec3], n: Vec3| {
        let base = m.positions.len() as u32;
        m.positions.extend_from_slice(verts);
        m.normals.resize(m.normals.len() + verts.len(), n);
        for k in 1..verts.len() as u32 - 1 {
            m.indices.extend_from_slice(&[base, base + k, base + k + 1]);
        }
    };
    face(&[p[0], p[2], p[1]], Vec3::NEG_Z);
    face(&[p[3], p[4], p[5]], Vec3::Z);
    face(&[p[0], p[1], p[4], p[3]], Vec3::NEG_Y);
    face(&[p[1], p[2], p[5], p[4]], Vec3::X);
    face(&[p[0], p[3], p[5], p[2]], slope_n);
    m
}

/// Plan symbol of a door leaf on the floor: the open leaf as a line from the hinge out from the
/// wall face (`side` +1 left, -1 right) and the quarter arc its edge sweeps back to the closed
/// position (`dir` +1 or -1 along the wall from the hinge at `hinge_u`).
fn swing_arc(
    f: &WallFrame,
    hinge_u: f32,
    dir: f32,
    side: f32,
    r: f32,
    half: f32,
    floor: f32,
) -> Mesh {
    let (y0, y1) = (floor + 0.001, floor + 0.001 + ARC_THICK);
    let w = ARC_WIDTH / 2.0;
    let face_v = side * half;
    let point = |t: f32| (hinge_u + dir * r * t.cos(), face_v + side * r * t.sin());
    let radial = |t: f32| vec2(dir * t.cos(), side * t.sin());
    let mut m = Mesh::default();
    for k in 0..ARC_SEGMENTS {
        let (ta, tb) = (
            std::f32::consts::FRAC_PI_2 * k as f32 / ARC_SEGMENTS as f32,
            std::f32::consts::FRAC_PI_2 * (k + 1) as f32 / ARC_SEGMENTS as f32,
        );
        let (pa, pb) = (point(ta), point(tb));
        let (ra, rb) = (radial(ta) * w, radial(tb) * w);
        let quad = [
            f.at(pa.0 - ra.x, pa.1 - ra.y),
            f.at(pb.0 - rb.x, pb.1 - rb.y),
            f.at(pb.0 + rb.x, pb.1 + rb.y),
            f.at(pa.0 + ra.x, pa.1 + ra.y),
        ];
        m.append(extrude(&quad, y0, y1));
    }
    let (v0, v1) = (face_v, face_v + side * r);
    m.append(f.block(hinge_u - w, hinge_u + w, v0.min(v1), v0.max(v1), y0, y1));
    m
}

/// Where a wall's faces stop at each end, in metres along it from its start: `[left, right]`
/// at its start and at its end. Square ends are `[0, 0]` and `[len, len]`; a mitred end has
/// one face longer than the axis and the other shorter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WallEnds {
    pub start: [f32; 2],
    pub end: [f32; 2],
}

/// Mitred ends of walls that meet end to end, from `wall_joints`.
#[derive(Debug, Clone, Default)]
pub struct WallJoints(HashMap<ElementId, WallEnds>);

impl WallJoints {
    pub fn get(&self, wall: ElementId) -> Option<WallEnds> {
        self.0.get(&wall).copied()
    }
    /// Walls with at least one mitred end.
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Wall ends closer than this in plan meet.
const JOINT_TOL: f32 = 0.01;
/// Two walls meeting at less than about 15 degrees (or nearly in line) keep square ends: the
/// mitre would run far past the corner, or there is nothing to fill.
const MIN_JOINT_SIN: f32 = 0.26;

/// Corners where exactly two walls meet end to end (ends within 1 cm in plan, overlapping in
/// height) get mitred so the outer corner is filled and the inner one not doubled. T-junctions,
/// three or more walls at a point, and walls on different storeys keep square ends. Only the
/// render mesh changes: quantities and clashes still use the centreline rectangles, which give
/// the same wall volume as the mitred pair. Grid-hashed, so linear in the number of walls.
pub fn wall_joints(project: &Project) -> WallJoints {
    struct Run {
        id: ElementId,
        frame: WallFrame,
        len: f32,
        half: f32,
        y0: f32,
        y1: f32,
    }
    struct End {
        run: usize,
        at_end: bool,
        p: Vec2,
        away: Vec2,
    }
    let mut runs = Vec::new();
    for e in &project.elements {
        if let ElementKind::Wall {
            start,
            end,
            height,
            thickness,
        } = &e.kind
        {
            let len = vec2(end.x - start.x, end.z - start.z).length();
            if len > 1e-6 && *thickness > 0.0 && *height > 0.0 {
                runs.push(Run {
                    id: e.id,
                    frame: WallFrame::new(*start, *end),
                    len,
                    half: thickness / 2.0,
                    y0: start.y,
                    y1: start.y + height,
                });
            }
        }
    }
    let ends: Vec<End> = runs
        .iter()
        .enumerate()
        .flat_map(|(k, r)| {
            [
                End {
                    run: k,
                    at_end: false,
                    p: r.frame.at(0.0, 0.0),
                    away: r.frame.along,
                },
                End {
                    run: k,
                    at_end: true,
                    p: r.frame.at(r.len, 0.0),
                    away: -r.frame.along,
                },
            ]
        })
        .collect();
    const CELL: f32 = 0.05;
    let cell = |p: Vec2| ((p.x / CELL).floor() as i64, (p.y / CELL).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, e) in ends.iter().enumerate() {
        grid.entry(cell(e.p)).or_default().push(i);
    }
    let meets = |i: usize| -> Vec<usize> {
        let (a, (cx, cz)) = (&ends[i], cell(ends[i].p));
        let ra = &runs[a.run];
        let mut out = Vec::new();
        for dx in -1..=1 {
            for dz in -1..=1 {
                for &j in grid.get(&(cx + dx, cz + dz)).into_iter().flatten() {
                    let (b, rb) = (&ends[j], &runs[ends[j].run]);
                    if b.run != a.run
                        && a.p.distance(b.p) <= JOINT_TOL
                        && ra.y1.min(rb.y1) - ra.y0.max(rb.y0) > 0.05
                    {
                        out.push(j);
                    }
                }
            }
        }
        out
    };
    let met: Vec<Vec<usize>> = (0..ends.len()).map(meets).collect();
    let mut out: HashMap<ElementId, WallEnds> = HashMap::new();
    for i in 0..ends.len() {
        let [j] = met[i][..] else { continue };
        if j < i || met[j][..] != [i] {
            continue;
        }
        let (x, y) = (&ends[i], &ends[j]);
        let (rx, ry) = (&runs[x.run], &runs[y.run]);
        let cross = x.away.perp_dot(y.away);
        if cross.abs() < MIN_JOINT_SIN {
            continue;
        }
        let p = (x.p + y.p) / 2.0;
        let perp = |w: Vec2| vec2(-w.y, w.x);
        // where a face of one wall meets the facing face of the other
        let corner = |sx: f32, sy: f32| {
            let a = p + perp(x.away) * sx;
            let b = p + perp(y.away) * sy;
            a + x.away * ((b - a).perp_dot(y.away) / cross)
        };
        let corners = [corner(rx.half, -ry.half), corner(-rx.half, ry.half)];
        let reach = 4.0 * rx.half.max(ry.half);
        let mut faces = Vec::new();
        for (end, run) in [(x, rx), (y, ry)] {
            let at = if end.at_end { run.len } else { 0.0 };
            let mut ends_uv = [at; 2];
            for c in corners {
                let side = if (c - p).dot(run.frame.left) > 0.0 {
                    0
                } else {
                    1
                };
                ends_uv[side] = (c - run.frame.origin).dot(run.frame.along);
            }
            faces.push((end.at_end, run, ends_uv));
        }
        if faces.iter().any(|(at_end, run, uv)| {
            uv.iter()
                .any(|u| (u - if *at_end { run.len } else { 0.0 }).abs() > reach)
        }) {
            continue;
        }
        for (at_end, run, uv) in faces {
            let w = out.entry(run.id).or_insert(WallEnds {
                start: [0.0; 2],
                end: [run.len; 2],
            });
            if at_end {
                w.end = uv;
            } else {
                w.start = uv;
            }
        }
    }
    WallJoints(out)
}

/// World-space bounds without building a mesh (fast path for clash/broadphase).
pub fn aabb<L: Lookup + ?Sized>(project: &L, e: &Element) -> Result<Aabb, GeomError> {
    Ok(match &e.kind {
        ElementKind::Wall {
            start,
            end,
            height,
            thickness,
        } => {
            let t = *thickness / 2.0;
            let (lo, hi) = (start.min(*end), start.max(*end));
            Aabb {
                min: vec3(lo.x - t, lo.y, lo.z - t),
                max: vec3(hi.x + t, hi.y + height, hi.z + t),
            }
        }
        ElementKind::Slab {
            origin,
            size_x,
            size_z,
            thickness,
        } => Aabb {
            min: *origin,
            max: *origin + vec3(*size_x, *thickness, *size_z),
        },
        ElementKind::Column {
            base,
            width,
            depth,
            height,
        } => {
            let h = vec3(width / 2.0, 0.0, depth / 2.0);
            Aabb {
                min: *base - h,
                max: *base + h + vec3(0.0, *height, 0.0),
            }
        }
        ElementKind::Beam {
            start,
            end,
            width,
            depth,
        } => {
            let h = vec3(width / 2.0, 0.0, width / 2.0);
            Aabb {
                min: start.min(*end) - h,
                max: start.max(*end) + h + vec3(0.0, *depth, 0.0),
            }
        }
        ElementKind::Stair {
            base,
            run_length,
            total_rise,
            width,
            along_z,
            ..
        } => Aabb {
            min: *base,
            max: *base
                + if *along_z {
                    vec3(*width, *total_rise, *run_length)
                } else {
                    vec3(*run_length, *total_rise, *width)
                },
        },
        ElementKind::Ramp {
            base,
            run_length,
            rise,
            width,
        } => Aabb {
            min: *base,
            max: *base + vec3(*run_length, *rise, *width),
        },
        ElementKind::Door { .. } | ElementKind::Window { .. } => {
            let (host, (offset, width, height, sill)) = e.kind.opening().expect("door or window");
            let hw = project.get(host)?;
            let ElementKind::Wall {
                start,
                end,
                thickness,
                ..
            } = &hw.kind
            else {
                return Err(GeomError::DoorHostNotWall(e.id));
            };
            let dir = (*end - *start).normalize_or_zero();
            let a = *start + dir * offset;
            let b = a + dir * width;
            let t = thickness / 2.0 + 0.01;
            Aabb {
                min: vec3(a.min(b).x - t, a.y + sill, a.min(b).z - t),
                max: vec3(a.max(b).x + t, a.y + sill + height, a.max(b).z + t),
            }
        }
        ElementKind::Mesh { .. } => return Err(GeomError::NoGeometry(e.id)),
    })
}

/// Door and window frame width (along the wall) and head depth.
const FRAME: f32 = 0.05;
/// Door leaf thickness.
const LEAF: f32 = 0.04;
/// Window pane thickness.
const PANE: f32 = 0.012;
/// Swing arc: line width, thickness on the floor, and segments per quarter turn.
const ARC_WIDTH: f32 = 0.012;
const ARC_THICK: f32 = 0.006;
const ARC_SEGMENTS: usize = 12;

/// Render mesh with square wall ends; see `mesh_with` for mitred corners.
pub fn mesh_for<L: Lookup + ?Sized>(project: &L, e: &Element) -> Result<Mesh, GeomError> {
    mesh_with(project, e, &WallJoints::default())
}

/// Render mesh. Walls take their mitred ends from `joints` (see `wall_joints`); doors are a
/// frame, their leaves (closed) and, when the swing is known, a swing arc and the open leaf's
/// line on the floor; windows are a frame and a pane.
pub fn mesh_with<L: Lookup + ?Sized>(
    project: &L,
    e: &Element,
    joints: &WallJoints,
) -> Result<Mesh, GeomError> {
    Ok(match &e.kind {
        ElementKind::Wall {
            start,
            end,
            height,
            thickness,
        } => {
            let len = vec2(end.x - start.x, end.z - start.z).length();
            let y0 = start.y;
            let y1 = y0 + height;
            let f = WallFrame::new(*start, *end);
            let h = thickness / 2.0;
            let ends = joints.get(e.id);
            // a solid piece from a to b along the wall; the pieces touching the wall's ends take
            // the mitre when it leaves them at least 1 cm long on both faces
            let piece = |a: f32, b: f32, ya: f32, yb: f32| {
                let (mut l0, mut r0, mut l1, mut r1) = (a, a, b, b);
                if let Some(w) = ends {
                    if a <= 1e-6 && w.start.iter().all(|u| *u < b - 0.01) {
                        [l0, r0] = w.start;
                    }
                    if b >= len - 1e-6 && w.end.iter().all(|u| *u > l0.max(r0) + 0.01) {
                        [l1, r1] = w.end;
                    }
                }
                extrude(
                    &[f.at(l0, h), f.at(l1, h), f.at(r1, -h), f.at(r0, -h)],
                    ya,
                    yb,
                )
            };
            let mut m = Mesh::default();
            let mut cursor = 0.0;
            for &(off, w, oh, sill) in project.openings(e.id).iter() {
                let (off, w) = (off.clamp(0.0, len), w.min(len - off.clamp(0.0, len)));
                if off > cursor {
                    m.append(piece(cursor, off, y0, y1));
                }
                // wall below a window's sill and above the opening's head
                if sill > 0.0 && off + w > cursor {
                    m.append(piece(off.max(cursor), off + w, y0, y0 + sill.min(*height)));
                }
                if sill + oh < *height && off + w > cursor {
                    m.append(piece(off.max(cursor), off + w, y0 + sill + oh, y1));
                }
                // overlapping openings must never move the cursor backwards over a gap
                cursor = cursor.max(off + w);
            }
            if cursor < len {
                m.append(piece(cursor, len, y0, y1));
            }
            m
        }
        ElementKind::Beam {
            start,
            end,
            width,
            depth,
        } => {
            // plan run with plumb-cut section [y, y + depth] along the slope (matches aabb());
            // a vertical member has no plan direction, so it is drawn as its bounds
            let run = Vec2::new(end.x - start.x, end.z - start.z).length();
            if run < 1e-6 {
                return Ok(box_mesh(&aabb(project, e)?));
            }
            let slope = (end.y - start.y) / run;
            oriented_segment(
                *start,
                *end,
                0.0,
                run,
                *width,
                start.y,
                start.y + depth,
                slope,
            )
        }
        ElementKind::Stair {
            base,
            run_length,
            total_rise,
            width,
            riser_count,
            along_z,
        } => {
            // n risers climb n-1 treads; the top riser lands on the floor above
            // (same convention as the stair geometry rule)
            let n = (*riser_count).max(1);
            let riser = total_rise / n as f32;
            let treads = (n - 1).max(1);
            let tread = run_length / treads as f32;
            let mut m = Mesh::default();
            for i in 0..treads {
                let a = tread * i as f32;
                let top = base.y + riser * (i + 1) as f32;
                let (min, max) = if *along_z {
                    (
                        vec3(base.x, base.y, base.z + a),
                        vec3(base.x + width, top, base.z + a + tread),
                    )
                } else {
                    (
                        vec3(base.x + a, base.y, base.z),
                        vec3(base.x + a + tread, top, base.z + width),
                    )
                };
                m.append(box_mesh(&Aabb { min, max }));
            }
            m
        }
        ElementKind::Ramp {
            base,
            run_length,
            rise,
            width,
        } => wedge_mesh(*base, *run_length, *rise, *width),
        ElementKind::Door { .. } | ElementKind::Window { .. } => {
            let (host, (offset, width, height, sill)) = e.kind.opening().expect("door or window");
            let hw = project.get(host)?;
            let ElementKind::Wall {
                start,
                end,
                thickness,
                ..
            } = &hw.kind
            else {
                return Err(GeomError::DoorHostNotWall(e.id));
            };
            let f = WallFrame::new(*start, *end);
            let h = thickness / 2.0;
            let (u0, u1) = (offset, offset + width);
            let (y0, y1) = (start.y + sill, start.y + sill + height);
            // frame through the wall's thickness: jambs and head (and a sill under a window)
            let fr = FRAME.min(width / 4.0).min(height / 4.0);
            let mut m = Mesh::default();
            m.append(f.block(u0, u0 + fr, -h, h, y0, y1));
            m.append(f.block(u1 - fr, u1, -h, h, y0, y1));
            m.append(f.block(u0 + fr, u1 - fr, -h, h, y1 - fr, y1));
            let (c0, c1) = (u0 + fr, u1 - fr);
            match &e.kind {
                ElementKind::Window { .. } => {
                    m.append(f.block(c0, c1, -h, h, y0, y0 + fr));
                    m.append(f.block(c0, c1, -PANE / 2.0, PANE / 2.0, y0 + fr, y1 - fr));
                }
                ElementKind::Door { leaves, swing, .. } => {
                    let n = (*leaves).min(2);
                    if n > 0 {
                        let leaf = (c1 - c0) / n as f32;
                        for k in 0..n {
                            let a = c0 + leaf * k as f32;
                            m.append(f.block(a, a + leaf, -LEAF / 2.0, LEAF / 2.0, y0, y1 - fr));
                        }
                        if let Some(sw) = swing {
                            // (hinge position, direction the closed leaf runs from it)
                            let hinges: &[(f32, f32)] = match (n, sw.hinge) {
                                (2, _) => &[(c0, 1.0), (c1, -1.0)],
                                (_, OpeningEnd::Start) => &[(c0, 1.0)],
                                (_, OpeningEnd::End) => &[(c1, -1.0)],
                            };
                            let faces: &[f32] = match sw.toward {
                                WallFace::Left => &[1.0],
                                WallFace::Right => &[-1.0],
                                WallFace::Both => &[1.0, -1.0],
                            };
                            for &(hu, dir) in hinges {
                                for &side in faces {
                                    m.append(swing_arc(&f, hu, dir, side, leaf, h, start.y));
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            m
        }
        ElementKind::Slab { .. } | ElementKind::Column { .. } => box_mesh(&aabb(project, e)?),
        ElementKind::Mesh { .. } => return Err(GeomError::NoGeometry(e.id)),
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Clash {
    pub a: ElementId,
    pub b: ElementId,
    pub overlap_m3: f32,
    /// Bounds of the actual overlap region (not of the two elements' AABBs).
    pub region: Aabb,
}

/// Element as a vertical prism: convex plan footprint (XZ) plus [y0, y1].
/// Walls and beams are rotated rectangles, so diagonal members are not
/// inflated to their AABB. Ramps/stairs use their bounding box (conservative).
fn prism<L: Lookup + ?Sized>(project: &L, e: &Element) -> Option<(Vec<Vec2>, f32, f32)> {
    let rotated = |start: &Vec3, end: &Vec3, w: f32| {
        let (s, t) = (Vec2::new(start.x, start.z), Vec2::new(end.x, end.z));
        let n = (t - s).normalize_or_zero().perp() * (w / 2.0);
        vec![s + n, t + n, t - n, s - n]
    };
    Some(match &e.kind {
        ElementKind::Wall {
            start,
            end,
            height,
            thickness,
        } => (rotated(start, end, *thickness), start.y, start.y + height),
        ElementKind::Beam {
            start,
            end,
            width,
            depth,
        } => (rotated(start, end, *width), start.y, start.y + depth),
        ElementKind::Door { .. } | ElementKind::Window { .. } | ElementKind::Mesh { .. } => {
            return None
        }
        _ => {
            let b = aabb(project, e).ok()?;
            (
                vec![
                    Vec2::new(b.min.x, b.min.z),
                    Vec2::new(b.max.x, b.min.z),
                    Vec2::new(b.max.x, b.max.z),
                    Vec2::new(b.min.x, b.max.z),
                ],
                b.min.y,
                b.max.y,
            )
        }
    })
}

fn signed_area(poly: &[Vec2]) -> f32 {
    (0..poly.len())
        .map(|i| poly[i].perp_dot(poly[(i + 1) % poly.len()]))
        .sum::<f32>()
        / 2.0
}

/// Sutherland-Hodgman: `subject` clipped to convex `clip` (either winding).
fn clip_convex(subject: &[Vec2], clip: &[Vec2]) -> Vec<Vec2> {
    let orient = signed_area(clip).signum();
    if orient == 0.0 {
        return vec![];
    }
    let mut out = subject.to_vec();
    for i in 0..clip.len() {
        if out.is_empty() {
            break;
        }
        let (a, b) = (clip[i], clip[(i + 1) % clip.len()]);
        let side = |p: Vec2| orient * (b - a).perp_dot(p - a);
        let input = std::mem::take(&mut out);
        for j in 0..input.len() {
            let (p, q) = (input[j], input[(j + 1) % input.len()]);
            let (dp, dq) = (side(p), side(q));
            if dp >= 0.0 {
                out.push(p);
            }
            if (dp >= 0.0) != (dq >= 0.0) {
                out.push(p + (q - p) * (dp / (dp - dq)));
            }
        }
    }
    out
}

/// Exact overlap of two element prisms, or None if they do not overlap.
fn overlap<L: Lookup + ?Sized>(project: &L, a: &Element, b: &Element) -> Option<(f32, Aabb)> {
    let (pa, a0, a1) = prism(project, a)?;
    let (pb, b0, b1) = prism(project, b)?;
    let (y0, y1) = (a0.max(b0), a1.min(b1));
    if y1 <= y0 {
        return None;
    }
    let poly = clip_convex(&pa, &pb);
    let area = signed_area(&poly).abs();
    if area <= 0.0 {
        return None;
    }
    let (lo, hi) = poly
        .iter()
        .fold((poly[0], poly[0]), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
    Some((
        area * (y1 - y0),
        Aabb {
            min: vec3(lo.x, y0, lo.y),
            max: vec3(hi.x, y1, hi.y),
        },
    ))
}

/// Bounding-volume hierarchy over item boxes: median split on the longest
/// centroid axis, leaves of at most `LEAF` items. Deterministic for a given input.
struct Bvh {
    nodes: Vec<BvhNode>,
    items: Vec<u32>,
}
struct BvhNode {
    b: Aabb,
    /// Leaf: items[start..end]. Inner: children at `start` and `end` (node indices).
    start: u32,
    end: u32,
    leaf: bool,
}
impl Bvh {
    const LEAF: usize = 4;
    fn new(boxes: &[Aabb]) -> Self {
        let mut t = Bvh {
            nodes: Vec::with_capacity(boxes.len() / 2 + 1),
            items: (0..boxes.len() as u32).collect(),
        };
        if !boxes.is_empty() {
            t.build(boxes, 0, boxes.len());
        }
        t
    }
    fn build(&mut self, boxes: &[Aabb], lo: usize, hi: usize) -> u32 {
        let items = &mut self.items[lo..hi];
        let b0 = boxes[items[0] as usize];
        let (b, cmin, cmax) = items.iter().fold((b0, b0.min, b0.min), |(b, lo, hi), &i| {
            let x = boxes[i as usize];
            let c = (x.min + x.max) * 0.5;
            (
                Aabb {
                    min: b.min.min(x.min),
                    max: b.max.max(x.max),
                },
                lo.min(c),
                hi.max(c),
            )
        });
        let id = self.nodes.len() as u32;
        if items.len() <= Self::LEAF {
            self.nodes.push(BvhNode {
                b,
                start: lo as u32,
                end: hi as u32,
                leaf: true,
            });
            return id;
        }
        let ext = cmax - cmin;
        let axis = if ext.x >= ext.y && ext.x >= ext.z {
            0
        } else if ext.y >= ext.z {
            1
        } else {
            2
        };
        let key = |i: &u32| {
            let x = boxes[*i as usize];
            x.min[axis] + x.max[axis]
        };
        let mid = items.len() / 2;
        items.select_nth_unstable_by(mid, |a, b| key(a).total_cmp(&key(b)));
        self.nodes.push(BvhNode {
            b,
            start: 0,
            end: 0,
            leaf: false,
        });
        let l = self.build(boxes, lo, lo + mid);
        let r = self.build(boxes, lo + mid, hi);
        let n = &mut self.nodes[id as usize];
        (n.start, n.end) = (l, r);
        id
    }
    /// Every item j whose box strictly intersects `q`.
    fn query(&self, boxes: &[Aabb], q: &Aabb, stack: &mut Vec<u32>, mut hit: impl FnMut(usize)) {
        if self.nodes.is_empty() {
            return;
        }
        stack.clear();
        stack.push(0);
        while let Some(n) = stack.pop() {
            let n = &self.nodes[n as usize];
            if !n.b.intersects(q) {
                continue;
            }
            if n.leaf {
                for &j in &self.items[n.start as usize..n.end as usize] {
                    if boxes[j as usize].intersects(q) {
                        hit(j as usize);
                    }
                }
            } else {
                stack.extend([n.end, n.start]);
            }
        }
    }
}

/// Cross-discipline clashes: BVH over element AABBs, then exact prism overlap.
/// Output order is fixed: pairs ordered by the elements' AABB min.x rank (stable, so
/// ties keep model order), first by `a` then by `b`; `a` is the lower-ranked element.
/// Doors excluded (they live inside their host). Same-discipline contact (beam
/// on column, wall on slab) is intentional framing, so it is not reported.
/// `tolerance_m3`: ignore overlaps smaller than this (touching faces, minor penetration).
pub fn clashes(project: &Project, tolerance_m3: f32) -> Vec<Clash> {
    let ix = ProjectIndex::new(project);
    let mut items: Vec<(&Element, Aabb)> = project
        .elements
        .iter()
        .filter(|e| {
            !matches!(
                e.kind,
                ElementKind::Door { .. } | ElementKind::Window { .. }
            )
        })
        .filter_map(|e| aabb(&ix, e).ok().map(|b| (e, b)))
        .collect();
    items.sort_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x));
    // after the sort an item's index is its rank
    let boxes: Vec<Aabb> = items.iter().map(|x| x.1).collect();
    let bvh = Bvh::new(&boxes);
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    let mut stack = Vec::new();
    for (i, (ea, ba)) in items.iter().enumerate() {
        bvh.query(&boxes, ba, &mut stack, |j| {
            if j > i && ea.discipline != items[j].0.discipline {
                pairs.push((i as u32, j as u32));
            }
        });
    }
    pairs.sort_unstable();
    pairs
        .into_iter()
        .filter_map(|(i, j)| {
            let (ea, eb) = (items[i as usize].0, items[j as usize].0);
            let (v, region) = overlap(&ix, ea, eb)?;
            (v > tolerance_m3).then_some(Clash {
                a: ea.id,
                b: eb.id,
                overlap_m3: v,
                region,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn by_name<'a>(p: &'a Project, n: &str) -> &'a Element {
        p.elements.iter().find(|e| e.name == n).unwrap()
    }
    #[test]
    fn box_has_36_indices() {
        let m = box_mesh(&Aabb {
            min: Vec3::ZERO,
            max: Vec3::ONE,
        });
        assert_eq!(m.indices.len(), 36);
        assert_eq!(m.positions.len(), 24);
    }
    #[test]
    fn wall_with_door_is_three_boxes() {
        let p = Project::sample();
        let m = mesh_for(&p, by_name(&p, "South wall")).unwrap();
        assert_eq!(m.triangle_count(), 36);
        let b = m.aabb().unwrap();
        assert!(
            (b.max.x - 12.0).abs() < 1e-3
                && (b.max.y - 3.2).abs() < 1e-3
                && (b.max.z - 0.125).abs() < 1e-3,
            "{b:?}"
        );
    }
    #[test]
    fn angled_wall_orientation() {
        let mut p = Project::new("x", "IBC-2024");
        p.phases.push(Phase {
            id: PhaseId(0),
            name: "p".into(),
            duration_days: 1,
            depends_on: vec![],
        });
        let e = Element::new(
            "diag",
            ElementKind::Wall {
                start: Vec3::ZERO,
                end: vec3(4.0, 0.0, 4.0),
                height: 2.0,
                thickness: 0.2,
            },
            Discipline::Architectural,
            PhaseId(0),
        );
        let m = mesh_for(&p, &e).unwrap();
        let b = m.aabb().unwrap();
        // corner of the oriented box lands near the far end, not at (4,0,0)
        assert!(
            (b.max.x - (4.0 + 0.1 * std::f32::consts::FRAC_1_SQRT_2)).abs() < 1e-3
                && (b.max.z - (4.0 + 0.1 * std::f32::consts::FRAC_1_SQRT_2)).abs() < 1e-3,
            "{b:?}"
        );
    }
    #[test]
    fn nested_door_does_not_refill_opening() {
        let mut p = Project::sample();
        let wall = by_name(&p, "South wall").id;
        // inside the 5.0..5.75 main entry: cursor must stay at 5.75
        p.add(Element::new(
            "inner",
            ElementKind::Door {
                host: wall,
                offset: 5.1,
                width: 0.3,
                height: 2.1,
                is_egress: false,
                leaves: 1,
                swing: None,
            },
            Discipline::Architectural,
            PhaseId(3),
        ));
        let m = mesh_for(&p, by_name(&p, "South wall")).unwrap();
        // no wall vertex strictly inside the opening below the door head
        assert!(
            !m.positions
                .iter()
                .any(|v| v.x > 5.0 + 1e-3 && v.x < 5.75 - 1e-3 && v.y < 0.2 + 2.1 - 1e-3),
            "{:?}",
            m.positions
        );
    }
    #[test]
    fn stair_step_count() {
        let p = Project::sample();
        assert_eq!(
            mesh_for(&p, by_name(&p, "Stair to mezzanine"))
                .unwrap()
                .triangle_count(),
            16 * 12
        );
    }
    #[test]
    fn ramp_is_wedge() {
        let m = wedge_mesh(Vec3::ZERO, 2.0, 0.2, 1.0);
        assert_eq!(m.triangle_count(), 8);
        assert!(m.normals.iter().any(|n| n.y > 0.9));
    }
    #[test]
    fn sample_clashes() {
        let p = Project::sample();
        let c = clashes(&p, 0.0);
        // wall vs corner columns (4) + beam vs walls (2) — structural/architectural overlaps by design
        assert!(c.len() >= 4 && c.len() <= 6, "{c:?}");
        assert!(clashes(&p, 1.0).len() < c.len());
    }
    #[test]
    fn sample_clash_volume_is_exact() {
        // 0.4x0.4 column centred on the wall end overlaps 0.2 (x) * 0.25 (z) * 3.0 (y);
        // the old AABB test also counted the wall's phantom end-cap (0.244 m3)
        let p = Project::sample();
        for c in clashes(&p, 0.0) {
            assert!((c.overlap_m3 - 0.15).abs() < 1e-4, "{c:?}");
            assert!((c.region.volume() - 0.15).abs() < 1e-4, "{c:?}");
        }
    }
    #[test]
    fn diagonal_wall_no_false_clash() {
        let mut p = Project::new("x", "IBC-2024");
        p.add(Element::new(
            "diag",
            ElementKind::Wall {
                start: Vec3::ZERO,
                end: vec3(10.0, 0.0, 10.0),
                height: 3.0,
                thickness: 0.2,
            },
            Discipline::Architectural,
            PhaseId(0),
        ));
        // inside the wall's AABB but 5.6 m from the wall line
        p.add(Element::new(
            "corner col",
            ElementKind::Column {
                base: vec3(9.0, 0.0, 1.0),
                width: 0.4,
                depth: 0.4,
                height: 3.0,
            },
            Discipline::Structural,
            PhaseId(0),
        ));
        assert!(clashes(&p, 0.0).is_empty());
        // on the wall line it does clash
        if let ElementKind::Column { base, .. } = &mut p.elements[1].kind {
            *base = vec3(5.0, 0.0, 5.0);
        }
        let c = clashes(&p, 0.0);
        assert_eq!(c.len(), 1, "{c:?}");
    }
    #[test]
    fn clip_rotated_squares() {
        let sq = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(2.0, 0.0),
            Vec2::new(2.0, 2.0),
            Vec2::new(0.0, 2.0),
        ];
        let shifted: Vec<Vec2> = sq.iter().rev().map(|p| *p + Vec2::ONE).collect();
        assert!((signed_area(&clip_convex(&sq, &shifted)).abs() - 1.0).abs() < 1e-5);
        let far: Vec<Vec2> = sq.iter().map(|p| *p + Vec2::splat(5.0)).collect();
        assert!(clip_convex(&sq, &far).len() < 3);
    }
    /// Reference: every pair, same ordering contract as `clashes`.
    fn clashes_brute(project: &Project, tol: f32) -> Vec<Clash> {
        let mut items: Vec<(&Element, Aabb)> = project
            .elements
            .iter()
            .filter(|e| {
                !matches!(
                    e.kind,
                    ElementKind::Door { .. } | ElementKind::Window { .. }
                )
            })
            .filter_map(|e| aabb(project, e).ok().map(|b| (e, b)))
            .collect();
        items.sort_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x));
        let mut out = Vec::new();
        for i in 0..items.len() {
            for j in i + 1..items.len() {
                let ((ea, ba), (eb, bb)) = (items[i], items[j]);
                if ea.discipline == eb.discipline || !ba.intersects(&bb) {
                    continue;
                }
                if let Some((v, region)) = overlap(project, ea, eb) {
                    if v > tol {
                        out.push(Clash {
                            a: ea.id,
                            b: eb.id,
                            overlap_m3: v,
                            region,
                        });
                    }
                }
            }
        }
        out
    }
    #[test]
    fn bvh_matches_brute_force_on_random_project() {
        let mut seed: u64 = 0x5eed_b111;
        let mut rnd = || {
            // Numerical Recipes LCG, top bits
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 40) as f32 / (1u64 << 24) as f32
        };
        let mut p = Project::new("random", "IBC-2024");
        let discs = [
            Discipline::Architectural,
            Discipline::Structural,
            Discipline::Mechanical,
            Discipline::Plumbing,
        ];
        for i in 0..2000 {
            let at = vec3(rnd() * 60.0, rnd() * 12.0, rnd() * 60.0);
            let kind = match i % 4 {
                0 => ElementKind::Wall {
                    start: at,
                    end: at + vec3(rnd() * 8.0 - 4.0, 0.0, rnd() * 8.0 - 4.0),
                    height: 1.0 + rnd() * 3.0,
                    thickness: 0.1 + rnd() * 0.3,
                },
                1 => ElementKind::Column {
                    base: at,
                    width: 0.2 + rnd() * 0.6,
                    depth: 0.2 + rnd() * 0.6,
                    height: 1.0 + rnd() * 4.0,
                },
                2 => ElementKind::Beam {
                    start: at,
                    end: at + vec3(rnd() * 10.0 - 5.0, rnd() * 2.0 - 1.0, rnd() * 10.0 - 5.0),
                    width: 0.2 + rnd() * 0.3,
                    depth: 0.2 + rnd() * 0.6,
                },
                _ => ElementKind::Slab {
                    origin: at,
                    size_x: 1.0 + rnd() * 6.0,
                    size_z: 1.0 + rnd() * 6.0,
                    thickness: 0.1 + rnd() * 0.3,
                },
            };
            let d = discs[(rnd() * 4.0) as usize % 4];
            p.add(Element::new(format!("e{i}"), kind, d, PhaseId(0)));
        }
        let fast = clashes(&p, 0.0);
        let slow = clashes_brute(&p, 0.0);
        assert!(
            fast.len() > 100,
            "test should exercise many clashes: {}",
            fast.len()
        );
        assert_eq!(fast, slow);
        assert_eq!(clashes(&p, 0.05), clashes_brute(&p, 0.05));
        assert!(clashes(&Project::new("e", "x"), 0.0).is_empty());
    }
    #[test]
    fn sloped_beam_mesh_follows_its_axis() {
        let p = Project::new("x", "IBC-2024");
        let e = Element::new(
            "rafter",
            ElementKind::Beam {
                start: vec3(1.0, 3.0, 2.0),
                end: vec3(7.0, 5.0, 2.0),
                width: 0.2,
                depth: 0.4,
            },
            Discipline::Structural,
            PhaseId(0),
        );
        let m = mesh_for(&p, &e).unwrap();
        let (mb, ab) = (m.aabb().unwrap(), aabb(&p, &e).unwrap());
        // the AABB pads both plan axes by width/2 (conservative); Y must match exactly
        assert!(
            mb.min.cmpge(ab.min - 1e-4).all() && mb.max.cmple(ab.max + 1e-4).all(),
            "{mb:?} vs {ab:?}"
        );
        assert!((mb.min.y - 3.0).abs() < 1e-4 && (mb.max.y - 5.4).abs() < 1e-4);
        assert!((mb.min.x - 1.0).abs() < 1e-4 && (mb.max.x - 7.0).abs() < 1e-4);
        // every vertex sits on the section band above the axis at its x
        for v in &m.positions {
            let y_axis = 3.0 + (v.x - 1.0) / 6.0 * 2.0;
            assert!(v.y > y_axis - 1e-4 && v.y < y_axis + 0.4 + 1e-4, "{v:?}");
        }
        // top face normal tilts back against the slope, unit length
        assert!(m
            .normals
            .iter()
            .any(|n| n.y > 0.9 && n.x < -0.1 && (n.length() - 1.0).abs() < 1e-4));
        // a vertical member falls back to its bounds; horizontal beams are unchanged
        let mut v = e.clone();
        v.kind = ElementKind::Beam {
            start: vec3(0.0, 0.0, 0.0),
            end: vec3(0.0, 3.0, 0.0),
            width: 0.2,
            depth: 0.2,
        };
        assert_eq!(mesh_for(&p, &v).unwrap().aabb(), aabb(&p, &v).ok());
        let sp = Project::sample();
        let roof = by_name(&sp, "Roof beam");
        assert_eq!(mesh_for(&sp, roof).unwrap().triangle_count(), 12);
    }
    #[test]
    fn index_and_project_meshes_agree() {
        let p = Project::sample();
        let ix = ProjectIndex::new(&p);
        for e in &p.elements {
            assert_eq!(mesh_for(&p, e).ok(), mesh_for(&ix, e).ok());
            assert_eq!(aabb(&p, e).ok(), aabb(&ix, e).ok());
        }
    }
    #[test]
    fn mesh_element_has_no_geometry() {
        let p = Project::sample();
        let e = Element::new(
            "ext",
            ElementKind::Mesh {
                asset: "x.glb".into(),
                origin: Vec3::ZERO,
            },
            Discipline::Site,
            PhaseId(0),
        );
        assert!(matches!(aabb(&p, &e), Err(GeomError::NoGeometry(_))));
    }

    /// Signed volume by the divergence theorem: right only for a closed mesh wound outward.
    fn volume(m: &Mesh) -> f32 {
        m.indices
            .chunks(3)
            .map(|t| {
                let [a, b, c] = [0, 1, 2].map(|k| m.positions[t[k] as usize]);
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }

    /// Every triangle faces the way its normal says (what front-face culling needs).
    fn wound_outward(m: &Mesh) -> bool {
        m.indices.chunks(3).all(|t| {
            let [a, b, c] = [0, 1, 2].map(|k| m.positions[t[k] as usize]);
            let geo = (b - a).cross(c - a);
            geo.length() < 1e-9 || geo.dot(m.normals[t[0] as usize]) > 0.0
        })
    }

    fn plan_project() -> Project {
        let mut p = Project::new("x", "IBC-2024");
        p.phases.push(Phase {
            id: PhaseId(0),
            name: "p".into(),
            duration_days: 1,
            depends_on: vec![],
        });
        p
    }

    fn add_wall(p: &mut Project, name: &str, a: (f32, f32), b: (f32, f32), y: f32) -> ElementId {
        p.add(Element::new(
            name,
            ElementKind::Wall {
                start: vec3(a.0, y, a.1),
                end: vec3(b.0, y, b.1),
                height: 2.0,
                thickness: 0.2,
            },
            Discipline::Architectural,
            PhaseId(0),
        ))
    }

    fn add_door(
        p: &mut Project,
        host: ElementId,
        leaves: u32,
        swing: Option<DoorSwing>,
    ) -> ElementId {
        p.add(Element::new(
            "door",
            ElementKind::Door {
                host,
                offset: 1.0,
                width: 0.9,
                height: 2.1,
                is_egress: false,
                leaves,
                swing,
            },
            Discipline::Architectural,
            PhaseId(0),
        ))
    }

    fn mesh(p: &Project, id: ElementId, j: &WallJoints) -> Mesh {
        mesh_with(p, p.element(id).unwrap(), j).unwrap()
    }

    #[test]
    fn l_corner_is_mitred_and_keeps_the_centreline_volume() {
        let mut p = plan_project();
        // along +x, then turning to +z: the inside of the L is x < 4, z > 0
        let a = add_wall(&mut p, "A", (0.0, 0.0), (4.0, 0.0), 0.0);
        let b = add_wall(&mut p, "B", (4.0, 0.0), (4.0, 3.0), 0.0);
        let j = wall_joints(&p);
        let near =
            |x: [f32; 2], y: [f32; 2]| (x[0] - y[0]).abs() < 1e-4 && (x[1] - y[1]).abs() < 1e-4;
        // A's left face (-z, outside) runs on to the outer corner x = 4.1, its right stops at 3.9
        let ea = j.get(a).unwrap();
        assert!(
            near(ea.start, [0.0, 0.0]) && near(ea.end, [4.1, 3.9]),
            "{ea:?}"
        );
        // B's left face is +x (outside): it starts 0.1 before B's start, its right 0.1 after
        let eb = j.get(b).unwrap();
        assert!(
            near(eb.start, [-0.1, 0.1]) && near(eb.end, [3.0, 3.0]),
            "{eb:?}"
        );
        let (ma, mb) = (mesh(&p, a, &j), mesh(&p, b, &j));
        assert!(wound_outward(&ma) && wound_outward(&mb));
        // a mitred pair holds exactly the centreline volume: 4 x 0.2 x 2 and 3 x 0.2 x 2
        assert!((volume(&ma) - 1.6).abs() < 1e-4, "{}", volume(&ma));
        assert!((volume(&mb) - 1.2).abs() < 1e-4, "{}", volume(&mb));
        // the outer corner is filled: A now reaches x = 4.1 on its outer face
        let bb = ma.aabb().unwrap();
        assert!(
            (bb.max.x - 4.1).abs() < 1e-4 && (bb.min.z + 0.1).abs() < 1e-4,
            "{bb:?}"
        );
        // without joints the ends stay square, as before
        assert!(
            (mesh_for(&p, p.element(a).unwrap())
                .unwrap()
                .aabb()
                .unwrap()
                .max
                .x
                - 4.0)
                .abs()
                < 1e-4
        );
    }

    #[test]
    fn closed_rectangle_mitres_every_corner() {
        let mut p = plan_project();
        let pts = [(0.0, 0.0), (6.0, 0.0), (6.0, 4.0), (0.0, 4.0)];
        let ids: Vec<_> = (0..4)
            .map(|k| add_wall(&mut p, "w", pts[k], pts[(k + 1) % 4], 0.0))
            .collect();
        let j = wall_joints(&p);
        assert_eq!(j.len(), 4);
        let total: f32 = ids.iter().map(|id| volume(&mesh(&p, *id, &j))).sum();
        // perimeter centreline 20 m x 0.2 x 2
        assert!((total - 8.0).abs() < 1e-3, "{total}");
        assert!(ids.iter().all(|id| wound_outward(&mesh(&p, *id, &j))));
    }

    #[test]
    fn square_ends_where_a_mitre_does_not_belong() {
        // T-junction: three ends at one point
        let mut p = plan_project();
        add_wall(&mut p, "a", (0.0, 0.0), (2.0, 0.0), 0.0);
        add_wall(&mut p, "b", (2.0, 0.0), (4.0, 0.0), 0.0);
        add_wall(&mut p, "c", (2.0, 0.0), (2.0, 3.0), 0.0);
        assert!(wall_joints(&p).is_empty(), "three walls at a point");
        // in line: nothing to fill
        let mut p = plan_project();
        add_wall(&mut p, "a", (0.0, 0.0), (2.0, 0.0), 0.0);
        add_wall(&mut p, "b", (2.0, 0.0), (4.0, 0.0), 0.0);
        assert!(wall_joints(&p).is_empty(), "collinear");
        // a 10 degree corner would throw the mitre far out
        let mut p = plan_project();
        add_wall(&mut p, "a", (0.0, 0.0), (4.0, 0.0), 0.0);
        let t = 10f32.to_radians();
        add_wall(
            &mut p,
            "b",
            (4.0, 0.0),
            (4.0 - 4.0 * t.cos(), 4.0 * t.sin()),
            0.0,
        );
        assert!(wall_joints(&p).is_empty(), "acute");
        // same plan corner, different storeys
        let mut p = plan_project();
        add_wall(&mut p, "a", (0.0, 0.0), (4.0, 0.0), 0.0);
        add_wall(&mut p, "b", (4.0, 0.0), (4.0, 3.0), 3.0);
        assert!(wall_joints(&p).is_empty(), "stacked");
        // ends 5 cm apart do not meet
        let mut p = plan_project();
        add_wall(&mut p, "a", (0.0, 0.0), (4.0, 0.0), 0.0);
        add_wall(&mut p, "b", (4.05, 0.0), (4.05, 3.0), 0.0);
        assert!(wall_joints(&p).is_empty(), "gap");
    }

    #[test]
    fn opening_at_a_corner_keeps_that_end_square() {
        let mut p = plan_project();
        let a = add_wall(&mut p, "A", (0.0, 0.0), (4.0, 0.0), 0.0);
        add_wall(&mut p, "B", (4.0, 0.0), (4.0, 3.0), 0.0);
        // a door filling A's last 0.9 m right up to the corner
        p.add(Element::new(
            "corner door",
            ElementKind::Door {
                host: a,
                offset: 3.1,
                width: 0.9,
                height: 2.0,
                is_egress: false,
                leaves: 1,
                swing: None,
            },
            Discipline::Architectural,
            PhaseId(0),
        ));
        let j = wall_joints(&p);
        let m = mesh(&p, a, &j);
        assert!(wound_outward(&m));
        // the wall is solid only up to the door: its pieces never reach past it
        assert!(
            m.positions.iter().all(|v| v.x <= 4.0 + 1e-4),
            "{:?}",
            m.aabb()
        );
    }

    #[test]
    fn door_frame_leaves_and_swing() {
        let mut p = plan_project();
        // along +x: left is -z, right is +z
        let w = add_wall(&mut p, "w", (0.0, 0.0), (4.0, 0.0), 0.0);
        let j = WallJoints::default();
        let sw = |hinge, toward| Some(DoorSwing { hinge, toward });
        // frame (2 jambs + head) and one leaf; with the swing unknown nothing leaves the wall
        let d = add_door(&mut p, w, 1, None);
        let m = mesh(&p, d, &j);
        assert!(wound_outward(&m));
        assert_eq!(m.triangle_count(), 4 * 12);
        let bb = m.aabb().unwrap();
        assert!(bb.min.z >= -0.1 - 1e-4 && bb.max.z <= 0.1 + 1e-4, "{bb:?}");
        // the leaf is the clear width between the jambs: 0.9 - 2 x 0.05
        let leaf = 0.8;
        // opening to the left (-z): the arc reaches one leaf width beyond the wall face
        let d = add_door(&mut p, w, 1, sw(OpeningEnd::Start, WallFace::Left));
        let bb = mesh(&p, d, &j).aabb().unwrap();
        assert!(
            (bb.min.z - (-0.1 - leaf - ARC_WIDTH / 2.0)).abs() < 1e-3,
            "{bb:?}"
        );
        assert!(bb.max.z <= 0.1 + 1e-4, "nothing on the right: {bb:?}");
        // the open leaf stands at the hinge: far out from the wall, x is at the hinge jamb
        let far_x = |m: &Mesh| -> Vec<f32> {
            // the points farthest from the wall: the arc's end and the open leaf's tip
            let far = m.positions.iter().map(|v| v.z).fold(f32::MAX, f32::min);
            m.positions
                .iter()
                .filter(|v| v.z < far + 1e-3)
                .map(|v| v.x)
                .collect()
        };
        let at_start = far_x(&mesh(&p, d, &j));
        assert!(
            !at_start.is_empty() && at_start.iter().all(|x| (x - 1.05).abs() < 0.02),
            "{at_start:?}"
        );
        let d_end = add_door(&mut p, w, 1, sw(OpeningEnd::End, WallFace::Left));
        let at_end = far_x(&mesh(&p, d_end, &j));
        assert!(
            !at_end.is_empty() && at_end.iter().all(|x| (x - 1.85).abs() < 0.02),
            "{at_end:?}"
        );
        // opening to the right (+z)
        let d = add_door(&mut p, w, 1, sw(OpeningEnd::Start, WallFace::Right));
        let bb = mesh(&p, d, &j).aabb().unwrap();
        assert!(
            bb.min.z >= -0.1 - 1e-4 && (bb.max.z - (0.1 + leaf + ARC_WIDTH / 2.0)).abs() < 1e-3
        );
        // double-acting: both sides
        let d = add_door(&mut p, w, 1, sw(OpeningEnd::Start, WallFace::Both));
        let bb = mesh(&p, d, &j).aabb().unwrap();
        assert!(bb.min.z < -0.8 && bb.max.z > 0.8, "{bb:?}");
        // a pair: two leaves of half the clear width, hinged at both jambs
        let d = add_door(&mut p, w, 2, sw(OpeningEnd::Start, WallFace::Left));
        let m = mesh(&p, d, &j);
        assert!(wound_outward(&m));
        let bb = m.aabb().unwrap();
        assert!(
            (bb.min.z - (-0.1 - leaf / 2.0 - ARC_WIDTH / 2.0)).abs() < 1e-3,
            "{bb:?}"
        );
        let far: Vec<f32> = m
            .positions
            .iter()
            .filter(|v| v.z < -0.1 - leaf / 2.0 + 0.05)
            .map(|v| v.x)
            .collect();
        assert!(
            far.iter().any(|x| (x - 1.05).abs() < 0.02)
                && far.iter().any(|x| (x - 1.85).abs() < 0.02)
        );
        // a cased opening: the frame only
        let d = add_door(&mut p, w, 0, sw(OpeningEnd::Start, WallFace::Left));
        assert_eq!(mesh(&p, d, &j).triangle_count(), 3 * 12);
        // every piece is a closed prism: volume adds up (frame + leaf, no swing)
        let d = add_door(&mut p, w, 1, None);
        let fr = 2.0 * (0.05 * 0.2 * 2.1) + 0.8 * 0.2 * 0.05;
        let lf = 0.8 * LEAF * (2.1 - 0.05);
        assert!((volume(&mesh(&p, d, &j)) - (fr + lf)).abs() < 1e-4);
    }

    #[test]
    fn window_is_frame_sill_and_pane() {
        let mut p = plan_project();
        let w = add_wall(&mut p, "w", (0.0, 0.0), (4.0, 0.0), 0.0);
        let win = p.add(Element::new(
            "win",
            ElementKind::Window {
                host: w,
                offset: 1.0,
                width: 1.2,
                height: 1.0,
                sill: 0.9,
                operable: Some(true),
            },
            Discipline::Architectural,
            PhaseId(0),
        ));
        let m = mesh(&p, win, &WallJoints::default());
        assert!(wound_outward(&m));
        assert_eq!(m.triangle_count(), 5 * 12);
        let bb = m.aabb().unwrap();
        assert!(
            (bb.min.y - 0.9).abs() < 1e-4 && (bb.max.y - 1.9).abs() < 1e-4,
            "{bb:?}"
        );
        assert!(bb.min.z >= -0.1 - 1e-4 && bb.max.z <= 0.1 + 1e-4);
    }

    #[test]
    fn every_sample_mesh_is_closed_and_outward() {
        let p = Project::sample();
        let j = wall_joints(&p);
        for e in &p.elements {
            if let Ok(m) = mesh_with(&p, e, &j) {
                assert!(wound_outward(&m), "{}", e.name);
                assert!(volume(&m) > 0.0, "{}", e.name);
            }
        }
    }
}
