// "From whom the whole body fitly joined together and compacted by that which every joint supplieth" Ephesians 4:16 (KJV)
//! True-shape nesting (C++ core/nest.*): bottom-left placement using no-fit polygons (Clipper2 Minkowski sums).

use std::collections::HashMap;
use std::f64::consts::PI;

use clipper2_rust::{
    area, difference_d, get_bounds_path, inflate_paths_d, intersect_d, is_positive, minkowski_sum_d, simplify_path, union_subjects_d, EndType, FillRule, JoinType,
    PathD, PathsD, PointD,
};

use crate::geom::Pt;

const PREC: i32 = 4; // 1e-4 in

/// Closed outer polygon of the part (inches); holes are not needed.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct NestPart {
    pub outline: Vec<Pt>,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct NestPlacement {
    pub placed: bool,
    /// radians, applied about the origin first
    pub rotation: f64,
    /// then translate by this
    pub offset: Pt,
    /// mirrored left to right (about x = 0) before the rotation
    pub mirror: bool,
}

fn to_path(pts: &[Pt]) -> PathD {
    pts.iter().map(|q| PointD::new(q.x, q.y)).collect()
}
fn map(p: &PathD, f: impl Fn(&PointD) -> PointD) -> PathD {
    p.iter().map(f).collect()
}

/// Largest path of a set (the inflated outline may come back with slivers).
fn largest(ps: &PathsD) -> PathD {
    let mut best = PathD::new();
    let mut ba = -1.0;
    for p in ps {
        let a = area(p).abs();
        if a > ba {
            ba = a;
            best = p.clone();
        }
    }
    best
}

/// rot_step_deg: 0 = no rotation, 90 = try 0/90/180/270, 45, 15 ... Parts are tried largest-area first.
/// ponytail: bottom-left heuristic over NFP vertices, with a few plans to choose from (`Nester`), not a genetic
/// optimiser. Runs to the end: with many
/// different parts that takes seconds, so an app with a window should step a `Nester` itself.
pub fn nest_shapes(parts: &[NestPart], sheet_w: f64, sheet_h: f64, gap: f64, margin: f64, rot_step_deg: i32) -> Vec<NestPlacement> {
    nest_shapes_with(parts, sheet_w, sheet_h, gap, margin, rot_step_deg, false, None)
}

/// `nest_shapes`, also trying each part mirrored when `mirror` (VCarve "Mirror parts to find best fit"), and only
/// inside the closed `boundary` when given (VCarve "Nest boundary": an offcut's outline)
#[allow(clippy::too_many_arguments)]
pub fn nest_shapes_with(parts: &[NestPart], sheet_w: f64, sheet_h: f64, gap: f64, margin: f64, rot_step_deg: i32, mirror: bool, boundary: Option<&[Pt]>) -> Vec<NestPlacement> {
    let mut n = Nester::new(parts, sheet_w, sheet_h, gap, margin, rot_step_deg, mirror, boundary);
    while !n.step() {}
    n.placements().to_vec()
}

/// One outline as it is laid down (a part turned / mirrored), its lowest-left corner (gap included) at 0, 0. Parts that
/// look the same share it.
struct Variant {
    /// the outline itself, and grown by half the gap, with few points
    raw: PathD,
    path: PathD,
    w: f64,
    h: f64,
    /// how many parts may lie like this
    users: usize,
    /// where the corner may still go, with the first `seen` placed parts taken out; None = not worked out yet
    free: Option<PathsD>,
    seen: usize,
}

struct Lie {
    variant: usize,
    rot: f64,
    mirror: bool,
    /// the turned part's own lowest-left corner, gap included
    corner: Pt,
}

/// What is laid down in one go: a part, or two of the same hooked into each other (the note, the hook, the L that fills
/// another's hollow; GBurn ticket #515). `lies` is where its ways to lie are; each member is turned, then moved.
#[derive(Clone)]
struct Job {
    lies: usize,
    members: Vec<(usize, f64, Pt)>,
    /// only these of its lies (every `.1`th from `.0` on)
    only: (usize, usize),
}

/// One way to go about it; the best of them counts.
#[derive(Clone, Copy)]
struct Plan {
    /// None = part by part; the n-th best way to hook two of the same together
    pair: Option<usize>,
    only: (usize, usize),
}

/// Two of the same part hooked together: its lies, and how the second lies to the first.
struct Hooked {
    lies: usize,
    turn: f64,
    second: Pt,
}

/// True-shape nesting in small steps, so a window can show how far it is and stop it: `while !n.step() {}`. Where parts
/// come more than once it goes about it in several ways, and keeps the one that places most, in the least height.
pub struct Nester {
    variants: Vec<Variant>,
    /// of every part, then of every hooked pair
    lies: Vec<Vec<Lie>>,
    /// the parts to place, largest first
    order: Vec<usize>,
    areas: Vec<f64>,
    rots: Vec<f64>,
    half: f64,
    /// the parts that are the same, by their first one, with the lie in which each looks like it
    same: Vec<Vec<(usize, usize)>>,
    /// by (first part of the same, n-th best); None = there is none
    hooked: HashMap<(usize, usize), Option<Hooked>>,
    plans: Vec<Plan>,
    plan: usize,
    /// how far it is, in parts; never goes back (a pair that is split up makes the list longer)
    way: f64,
    best: Option<([f64; 3], Vec<NestPlacement>)>,
    jobs: Vec<Job>,
    /// the job being placed (in `jobs`), the lie being looked at, and what is to be taken out of its free area
    at: usize,
    lie: usize,
    pending: PathsD,
    /// (variant, corner) of what is on the sheet
    placed: Vec<(usize, Pt)>,
    /// no-go areas of a pair of variants, kept where they come back
    pairs: HashMap<(usize, usize), PathsD>,
    area: [f64; 4],
    boundary: Option<PathD>,
    out: Vec<NestPlacement>,
}

impl Nester {
    #[allow(clippy::too_many_arguments)]
    pub fn new(parts: &[NestPart], sheet_w: f64, sheet_h: f64, gap: f64, margin: f64, rot_step_deg: i32, mirror: bool, boundary: Option<&[Pt]>) -> Self {
        let boundary: Option<PathD> = boundary.map(to_path).filter(|b| b.len() >= 3).map(|mut b| {
            if !is_positive(&b) {
                b.reverse();
            }
            b
        });
        let areas: Vec<f64> = parts.iter().map(|p| area(&to_path(&p.outline)).abs()).collect();
        let mut order: Vec<usize> = (0..parts.len()).collect();
        order.sort_by(|&a, &b| areas[b].total_cmp(&areas[a]));
        let mut rots = vec![0.0];
        if rot_step_deg > 0 {
            rots.extend((1..).map(|k| k * rot_step_deg).take_while(|&d| d < 360).map(|d| d as f64 * PI / 180.0));
        }
        let half = gap / 2.0;
        let mut variants: Vec<Variant> = Vec::new();
        let mut lies = Vec::new();
        for part in parts {
            let plain = to_path(&part.outline);
            let mut mine: Vec<Lie> = Vec::new();
            for (flip, &rot) in [false, true].into_iter().filter(|f| (!*f || mirror) && plain.len() >= 3).flat_map(|f| rots.iter().map(move |r| (f, r))) {
                let mut base = if flip { map(&plain, |q| PointD::new(-q.x, q.y)) } else { plain.clone() };
                if !is_positive(&base) {
                    base.reverse();
                }
                let (s, c) = rot.sin_cos();
                let r = map(&base, |q| PointD::new(c * q.x - s * q.y, s * q.x + c * q.y));
                let b = get_bounds_path(&r);
                let corner = Pt { x: b.left - half, y: b.top - half }; // (RectD top = min y here)
                let r = map(&r, |q| PointD::new(q.x - corner.x, q.y - corner.y));
                // the same outline again: a copy, turned or not, or a rectangle turned half round
                let variant = variants.iter().position(|v| alike(&v.raw, &r, half)).unwrap_or_else(|| {
                    variants.push(Variant { path: grown(r.clone(), half), raw: r, w: b.width() + gap, h: b.height() + gap, users: 0, free: None, seen: 0 });
                    variants.len() - 1
                });
                if mine.iter().all(|l| l.variant != variant) {
                    variants[variant].users += 1;
                    mine.push(Lie { variant, rot, mirror: flip, corner });
                }
            }
            lies.push(mine);
        }
        let area = [margin, margin, sheet_w - margin, sheet_h - margin];
        let mut n = Nester { variants, lies, order, areas, rots, half, same: Vec::new(), hooked: HashMap::new(), plans: Vec::new(), plan: 0, way: 0.0, best: None, jobs: Vec::new(), at: 0, lie: 0, pending: Vec::new(), placed: Vec::new(), pairs: HashMap::new(), area, boundary, out: vec![NestPlacement::default(); parts.len()] };
        n.start();
        n
    }

    /// the plans for the parts in `order`, and the first one
    fn start(&mut self) {
        self.same.clear();
        for &i in &self.order {
            let of = self.same.iter_mut().find_map(|g| {
                let looks = self.lies[g[0].0].first()?.variant;
                Some((self.lies[i].iter().position(|l| l.variant == looks && !l.mirror)?, g))
            });
            match of {
                Some((lie, g)) => g.push((i, lie)),
                None => self.same.push(vec![(i, 0)]),
            }
        }
        self.plans = vec![Plan { pair: None, only: (0, 1) }];
        if self.same.iter().any(|g| g.len() > 1 && !self.lies[g[0].0].is_empty()) {
            // few kinds of parts: every plan costs next to nothing; many: the best pair only
            let few = self.variants.len() <= 60;
            for pair in 0..if few { 4 } else { 1 } {
                self.plans.push(Plan { pair: Some(pair), only: (0, 1) });
                if few && self.rots.len() == 4 {
                    self.plans.extend([(0, 2), (1, 2)].map(|only| Plan { pair: Some(pair), only }));
                }
            }
        }
        (self.plan, self.way, self.best) = (0, 0.0, None);
        self.lay_out();
    }

    /// the jobs of the current plan, on an empty sheet
    fn lay_out(&mut self) {
        let plan = self.plans[self.plan];
        self.jobs.clear();
        for g in 0..self.same.len() {
            let mut singles = self.same[g].clone();
            if let Some(h) = plan.pair.filter(|_| singles.len() > 1).and_then(|n| self.hook(singles[0].0, n)) {
                let (lies, turn, second) = (h.lies, h.turn, h.second);
                let first = self.lies[singles[0].0][0].corner;
                while singles.len() > 1 {
                    let two: Vec<(usize, usize)> = singles.drain(singles.len() - 2..).collect();
                    // each part turned so it looks like the first one, its corner at 0, 0; the second then goes on from there
                    let [a, b] = [two[0], two[1]].map(|(i, l)| (i, self.lies[i][l].rot, self.lies[i][l].corner));
                    let back = turned(Pt { x: first.x - b.2.x, y: first.y - b.2.y }, turn);
                    self.jobs.push(Job { lies, members: vec![(a.0, a.1, Pt { x: -a.2.x, y: -a.2.y }), (b.0, b.1 + turn, Pt { x: back.x + second.x, y: back.y + second.y })], only: plan.only });
                }
            }
            self.jobs.extend(singles.iter().map(|&(i, _)| one(i)));
        }
        let size = |j: &Job| j.members.iter().map(|m| self.areas[m.0]).sum::<f64>();
        let sizes: Vec<f64> = self.jobs.iter().map(size).collect();
        let mut by_size: Vec<usize> = (0..self.jobs.len()).collect();
        by_size.sort_by(|&a, &b| sizes[b].total_cmp(&sizes[a]));
        self.jobs = by_size.into_iter().map(|k| self.jobs[k].clone()).collect();
        self.clear_sheet();
    }

    fn clear_sheet(&mut self) {
        (self.at, self.lie) = (0, 0);
        self.pending.clear();
        self.placed.clear();
        self.out.fill(NestPlacement::default());
        for v in &mut self.variants {
            (v.free, v.seen) = (None, 0);
        }
    }

    /// The `n`th best way to hook a second `part` into the first: the smallest box round the two. None when no way beats
    /// two boxes side by side by a tenth.
    fn hook(&mut self, part: usize, n: usize) -> Option<&Hooked> {
        if !self.hooked.contains_key(&(part, n)) {
            let a = self.lies[part][0].variant;
            let mut ways: Vec<(f64, usize, Pt)> = Vec::new();
            for (k, l) in self.lies[part].iter().enumerate().filter(|(_, l)| !l.mirror) {
                let (va, vb) = (&self.variants[a], &self.variants[l.variant]);
                // along the edge of where it may not go: the corners, and where the box round the two begins to grow
                let (xs, ys) = ([0.0, va.w - vb.w], [0.0, va.h - vb.h]);
                for p in no_go(&va.path, &vb.path) {
                    for (u, v) in (0..p.len()).map(|k| (p[k], p[(k + 1) % p.len()])) {
                        let mut at = vec![Pt { x: u.x, y: u.y }];
                        at.extend(xs.iter().filter(|x| (u.x - **x) * (v.x - **x) < 0.0).map(|x| Pt { x: *x, y: u.y + (v.y - u.y) * (x - u.x) / (v.x - u.x) }));
                        at.extend(ys.iter().filter(|y| (u.y - **y) * (v.y - **y) < 0.0).map(|y| Pt { x: u.x + (v.x - u.x) * (y - u.y) / (v.y - u.y), y: *y }));
                        for q in at {
                            let (w, h) = ((q.x + vb.w).max(va.w) - q.x.min(0.0), (q.y + vb.h).max(va.h) - q.y.min(0.0));
                            ways.push((w * h, k, q));
                        }
                    }
                }
            }
            ways.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (w, h) = (self.variants[a].w, self.variants[a].h);
            let mut kept: Vec<(f64, usize, Pt)> = Vec::new();
            for (size, k, q) in ways {
                if size > 1.8 * w * h || kept.len() > n {
                    break;
                }
                let v = self.lies[part][k].variant;
                let far = (w.max(h) * 0.05).max(1e-9);
                if kept.iter().any(|o| o.1 == k && (o.2.x - q.x).hypot(o.2.y - q.y) < far) {
                    continue;
                }
                let second = vec![map(&self.variants[v].path, |r| PointD::new(r.x + q.x, r.y + q.y))];
                if intersect_d(&vec![self.variants[a].path.clone()], &second, FillRule::NonZero, PREC).iter().all(hair) {
                    kept.push((size, k, q));
                }
            }
            let found = kept.get(n).copied().map(|(_, k, q)| self.join(part, k, q));
            self.hooked.insert((part, n), found);
        }
        self.hooked[&(part, n)].as_ref()
    }

    /// the pair as one outline, in every direction
    fn join(&mut self, part: usize, k: usize, q: Pt) -> Hooked {
        let (a, b) = (self.lies[part][0].variant, self.lies[part][k].variant);
        let two = |f: &dyn Fn(&Variant) -> PathD| -> PathsD { vec![f(&self.variants[a]), map(&f(&self.variants[b]), |r| PointD::new(r.x + q.x, r.y + q.y))] };
        let raw: PathD = two(&|v| v.raw.clone()).concat();
        let both = two(&|v| v.path.clone());
        // the two grown outlines only touch: a hair more and they are one
        let size = self.variants[a].w.max(self.variants[a].h);
        let mut eps = (self.half * 0.05).max(size * 1e-4);
        let path = loop {
            let g: PathsD = union_subjects_d(&inflate_paths_d(&both, eps, JoinType::Round, EndType::Polygon, 2.0, PREC, eps / 2.0), FillRule::NonZero, PREC).into_iter().filter(is_positive).collect();
            if g.len() == 1 || eps > size * 0.02 {
                break simplify_path(&largest(&g), eps / 4.0, true);
            }
            eps *= 2.0;
        };
        let mut lies = Vec::new();
        for &rot in &self.rots {
            let turn = |p: &PathD| map(p, |r| { let t = turned(Pt { x: r.x, y: r.y }, rot); PointD::new(t.x, t.y) });
            let r = turn(&raw);
            let bb = get_bounds_path(&r);
            let corner = Pt { x: bb.left - self.half, y: bb.top - self.half };
            let at0 = |p: PathD| map(&p, |r| PointD::new(r.x - corner.x, r.y - corner.y));
            self.variants.push(Variant { raw: at0(r), path: at0(turn(&path)), w: bb.width() + 2.0 * self.half, h: bb.height() + 2.0 * self.half, users: 2, free: None, seen: 0 });
            lies.push(Lie { variant: self.variants.len() - 1, rot, mirror: false, corner });
        }
        self.lies.push(lies);
        // raw outline of the part, turned by the lie's angle: its corner goes to `q`
        let c = self.lies[part][k].corner;
        Hooked { lies: self.lies.len() - 1, turn: self.lies[part][k].rot, second: Pt { x: q.x - c.x, y: q.y - c.y } }
    }

    /// parts looked at, and how many there are (a plan is a part of the way)
    pub fn progress(&self) -> (usize, usize) {
        (self.way.floor() as usize, self.order.len())
    }
    /// after `step` said done: the best that was found
    pub fn placements(&self) -> &[NestPlacement] {
        self.best.as_ref().map_or(&self.out, |b| &b.1)
    }
    /// does the part fit an empty sheet in any direction?
    pub fn fits(&self, part: usize) -> bool {
        self.lies[part].iter().any(|l| self.on_sheet(l.variant))
    }
    fn on_sheet(&self, v: usize) -> bool {
        let ([x0, y0, x1, y1], v) = (self.area, &self.variants[v]);
        !v.path.is_empty() && v.w <= x1 - x0 + 1e-9 && v.h <= y1 - y0 + 1e-9
    }
    /// The parts that found no place, on an empty sheet of the same size (`placements` then speaks of that one).
    pub fn next_sheet(&mut self) {
        let out = self.placements().to_vec();
        self.order.retain(|&i| !out[i].placed);
        self.start();
    }

    /// A little of the work (a few milliseconds); true = done.
    pub fn step(&mut self) -> bool {
        if self.plan >= self.plans.len() {
            return true;
        }
        let Some(job) = self.jobs.get(self.at) else { return self.next_plan() };
        let (lies, (from, every)) = (job.lies, job.only);
        if let Some(l) = self.lies[lies].get(self.lie) {
            let v = l.variant;
            if self.lie % every != from || !self.on_sheet(v) {
                self.lie += 1;
                return false;
            }
            if self.variants[v].free.is_none() {
                self.variants[v].free = Some(self.whole(v));
                return false;
            }
            let var = &self.variants[v];
            let full = var.free.as_ref().is_some_and(|f| f.is_empty());
            if !full && var.seen < self.placed.len() && self.pending.len() < 24 {
                let (a, at) = self.placed[var.seen];
                let no = match self.pairs.get(&(a, v)) {
                    Some(no) => no.clone(),
                    None => {
                        let no = no_go(&self.variants[a].path, &var.path);
                        if self.variants[a].users > 1 || self.plans.len() > 1 && self.variants.len() < 400 {
                            self.pairs.insert((a, v), no.clone());
                        }
                        no
                    }
                };
                self.pending.extend(no.iter().map(|p| map(p, |q| PointD::new(q.x + at.x, q.y + at.y))));
                self.variants[v].seen += 1;
                return false;
            }
            if !self.pending.is_empty() {
                let no = std::mem::take(&mut self.pending);
                if let Some(f) = &mut self.variants[v].free {
                    *f = difference_d(f, &no, FillRule::NonZero, PREC).into_iter().filter(|p| !hair(p)).collect();
                }
                return false;
            }
            self.lie += 1;
            return false;
        }
        // every lie is worked out: the lowest, then the leftmost place of them all
        let mut free: Vec<(Pt, &Lie)> = self.lies[lies].iter().skip(from).step_by(every).filter(|l| self.on_sheet(l.variant)).flat_map(|l| self.variants[l.variant].free.iter().flatten().flatten().map(move |q| (Pt { x: q.x, y: q.y }, l))).collect();
        free.sort_by(|(a, _), (b, _)| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
        // (looked at once more before it is taken: a part on top of another is ruined material)
        let best = free.into_iter().find(|(p, l)| self.clear(l.variant, *p));
        let members = self.jobs[self.at].members.clone();
        if let Some((p, l)) = best {
            for &(part, turn, off) in &members {
                let o = turned(off, l.rot);
                self.out[part] = NestPlacement { placed: true, rotation: (l.rot + turn) % (2.0 * PI), offset: Pt { x: p.x - l.corner.x + o.x, y: p.y - l.corner.y + o.y }, mirror: l.mirror };
            }
            self.placed.push((l.variant, p));
        } else if members.len() > 1 {
            // no room for the two together: each by itself, at the end
            self.jobs.extend(members.iter().map(|m| one(m.0)));
        }
        (self.at, self.lie) = (self.at + 1, 0);
        let now = self.plan as f64 + self.at as f64 / self.jobs.len() as f64;
        self.way = self.way.max(self.order.len() as f64 * now / self.plans.len() as f64);
        false
    }

    /// this plan is through: is it the best so far? true = there are no more
    fn next_plan(&mut self) -> bool {
        let put: f64 = self.out.iter().zip(&self.areas).filter(|(p, _)| p.placed).map(|(_, a)| a).sum();
        let end = |f: &dyn Fn(&Variant, Pt) -> f64| self.placed.iter().map(|&(v, p)| f(&self.variants[v], p)).fold(0.0, f64::max);
        let score = [put, -end(&|v, p| p.y + v.h), -end(&|v, p| p.x + v.w)];
        let better = self.best.as_ref().is_none_or(|(b, _)| {
            let near = b[0].abs().max(1e-9) * 1e-6;
            if (score[0] - b[0]).abs() > near { score[0] > b[0] } else { score[1..] > b[1..] }
        });
        if better {
            self.best = Some((score, self.out.clone()));
        }
        self.plan += 1;
        if self.plan < self.plans.len() {
            self.lay_out();
            return false;
        }
        true
    }

    /// nothing already placed lies under `v` there, and it lies inside the boundary (a part was put across an offcut's
    /// edge: with no gap a rounding slit in the no-go area looked like a free place)
    fn clear(&self, v: usize, at: Pt) -> bool {
        let new = &self.variants[v];
        if let Some(bp) = &self.boundary {
            let shifted = vec![map(&new.path, |q| PointD::new(q.x + at.x, q.y + at.y))];
            if !difference_d(&shifted, &vec![bp.clone()], FillRule::NonZero, PREC).iter().all(hair) {
                return false;
            }
        }
        self.placed.iter().all(|&(o, p)| {
            let old = &self.variants[o];
            if at.x >= p.x + old.w || p.x >= at.x + new.w || at.y >= p.y + old.h || p.y >= at.y + new.h {
                return true;
            }
            let shifted = vec![map(&new.path, |q| PointD::new(q.x + at.x - p.x, q.y + at.y - p.y))];
            intersect_d(&vec![old.path.clone()], &shifted, FillRule::NonZero, PREC).iter().all(hair)
        })
    }

    /// where the corner of `v` may go on the empty sheet
    fn whole(&self, v: usize) -> PathsD {
        let ([x0, y0, x1, y1], v) = (self.area, &self.variants[v]);
        let (x2, y2) = ((x1 - v.w).max(x0), (y1 - v.h).max(y0));
        let sheet: PathsD = vec![vec![PointD::new(x0, y0), PointD::new(x2, y0), PointD::new(x2, y2), PointD::new(x0, y2)]];
        let Some(bp) = &self.boundary else { return sheet };
        // inside the boundary: the reference point's own spot inside it, and the part crossing none of its edge
        let neg = map(&v.path, |q| PointD::new(-q.x, -q.y));
        let within = vec![map(bp, |q| PointD::new(q.x - v.path[0].x, q.y - v.path[0].y))];
        let crossing = union_subjects_d(&minkowski_sum_d(&neg, bp, true, PREC), FillRule::NonZero, PREC);
        intersect_d(&sheet, &difference_d(&within, &crossing, FillRule::NonZero, PREC), FillRule::NonZero, PREC)
    }
}

fn one(part: usize) -> Job {
    Job { lies: part, members: vec![(part, 0.0, Pt::default())], only: (0, 1) }
}
fn turned(p: Pt, a: f64) -> Pt {
    let (s, c) = a.sin_cos();
    Pt { x: c * p.x - s * p.y, y: s * p.x + c * p.y }
}
/// The same outline but for rounding, whatever point it starts at (a copy turned by an import differs in the last digits).
fn alike(a: &PathD, b: &PathD, half: f64) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let far = a.iter().map(|p| p.x.max(p.y)).fold(0.0, f64::max);
    let tol = half * 0.02 + far * 1e-5;
    let near = |p: &PointD, q: &PointD| (p.x - q.x).abs() <= tol && (p.y - q.y).abs() <= tol;
    (0..a.len()).filter(|&k| near(&a[k], &b[0])).any(|k| (0..b.len()).all(|i| near(&a[(k + i) % a.len()], &b[i])))
}

/// Where the corner of `b` may not go with `a` lying at 0, 0: the places where the two share a point, which is the
/// Minkowski sum of `a` and `b` turned half round. Not swept edge by edge (every edge of one times every edge of the
/// other: thousands of quads, 30 ms a pair), but as the convolution of the two outlines, a few hundred edges: it winds
/// round a place once for every piece the two have in common there (Guibas, Ramshaw, Stolfi 1983), so everything it
/// winds round is taken, also where one lies wholly inside the other.
fn no_go(a: &PathD, b: &PathD) -> PathsD {
    let whole = |p: &PathD, s: f64| {
        let mut v: Vec<(i64, i64)> = p.iter().map(|q| ((q.x * s).round() as i64, (q.y * s).round() as i64)).collect();
        v.dedup();
        while v.len() > 1 && v.first() == v.last() {
            v.pop();
        }
        v
    };
    let (p, q) = (whole(a, 1e4), whole(b, -1e4));
    if p.len() < 3 || q.len() < 3 {
        return PathsD::new();
    }
    type V = (i64, i64);
    let cross = |a: V, b: V| a.0 as i128 * b.1 as i128 - a.1 as i128 * b.0 as i128;
    let dot = |a: V, b: V| a.0 as i128 * b.0 as i128 + a.1 as i128 * b.1 as i128;
    let edges = |v: &[V]| (0..v.len()).map(|k| { let (s, e) = (v[k], v[(k + 1) % v.len()]); (e.0 - s.0, e.1 - s.1) }).collect::<Vec<V>>();
    let (dp, dq) = (edges(&p), edges(&q));
    // is direction d passed when turning left from u to v? Where d is u itself it counts with `first`, at v without
    let passed = |u: V, d: V, v: V, first: bool| {
        let same = |a: V, b: V| cross(a, b) == 0 && dot(a, b) > 0;
        if same(u, v) {
            false
        } else if same(d, u) {
            first
        } else if same(d, v) {
            !first
        } else if cross(u, v) > 0 {
            cross(u, d) > 0 && cross(d, v) > 0
        } else {
            cross(u, d) > 0 || cross(d, v) > 0
        }
    };
    // the edges of the convolution between pairs of corners, by the pair they start from. A left turn passes the other
    // outline's edges forwards, a right turn backwards
    let (n, m) = (p.len(), q.len());
    let mut from: HashMap<(usize, usize), Vec<(usize, usize)>> = HashMap::new();
    for i in 0..n {
        let (u, v) = (dp[(i + n - 1) % n], dp[i]);
        let left = cross(u, v) >= 0;
        for (k, &d) in dq.iter().enumerate() {
            let (s, e) = ((i, k), (i, (k + 1) % m));
            if left && passed(u, d, v, true) {
                from.entry(s).or_default().push(e);
            } else if !left && passed(v, d, u, true) {
                from.entry(e).or_default().push(s);
            }
        }
    }
    for k in 0..m {
        let (u, v) = (dq[(k + m - 1) % m], dq[k]);
        let left = cross(u, v) >= 0;
        for (i, &d) in dp.iter().enumerate() {
            let (s, e) = ((i, k), ((i + 1) % n, k));
            if left && passed(u, d, v, false) {
                from.entry(s).or_default().push(e);
            } else if !left && passed(v, d, u, false) {
                from.entry(e).or_default().push(s);
            }
        }
    }
    // as many edges leave a pair as come to it: following them from one pair always ends there
    let mut starts: Vec<(usize, usize)> = from.keys().copied().collect();
    starts.sort_unstable();
    let mut loops = PathsD::new();
    for s in starts {
        while let Some(mut at) = from.get_mut(&s).and_then(|v| v.pop()) {
            let place = |(i, k): (usize, usize)| PointD::new((p[i].0 + q[k].0) as f64 * 1e-4, (p[i].1 + q[k].1) as f64 * 1e-4);
            let mut path = vec![place(s)];
            while at != s {
                path.push(place(at));
                let Some(next) = from.get_mut(&at).and_then(|v| v.pop()) else { break };
                at = next;
            }
            loops.push(path);
        }
    }
    union_subjects_d(&loops, FillRule::Positive, PREC).into_iter().filter(|p| !hair(p)).collect()
}

/// Nothing but rounding: a slit between two edges that are parallel but for the last digit. The lowest free place was
/// looked for in there too, and a part put on top of another.
fn hair(p: &PathD) -> bool {
    let round: f64 = (0..p.len()).map(|k| (p[k], p[(k + 1) % p.len()])).map(|(a, b)| (a.x - b.x).hypot(a.y - b.y)).sum();
    area(p).abs() < round * 5e-4
}

/// The outline grown by at least `half` with as few points as that allows: the work goes with the points of one part
/// times the points of the other, and every rounded corner came with dozens (a few curved parts took minutes).
fn grown(r: PathD, half: f64) -> PathD {
    let b = get_bounds_path(&r);
    let size = b.width().max(b.height());
    let mut eps = half * 0.1;
    // an outline that crosses itself (an 8): its loops turn opposite ways, and growing it shrank every other one
    let simple = |v: PathsD| union_subjects_d(&v, FillRule::NonZero, PREC).into_iter().filter(is_positive).collect::<PathsD>();
    let pieces = simple(vec![r.clone()]);
    let r = if pieces.is_empty() { vec![r] } else { pieces }; // (a flat box, for an open line, has no inside)
    loop {
        // at most eps / 2 is lost on the round corners and eps / 2 on the points left out
        let d = half + eps;
        let g = if d > 0.0 { inflate_paths_d(&r, d, JoinType::Round, EndType::Polygon, 2.0, PREC, eps / 2.0) } else { r.clone() };
        // `no_go` needs an outline that doesn't cross itself, and leaving points out can do that
        let all = if eps > 0.0 { simple(g.iter().map(|p| simplify_path(p, eps / 2.0, true)).collect()) } else { g };
        let g = largest(&all);
        // (in pieces that hang together by a point, with no gap: grown a little more they are one)
        let split = all.iter().filter(|p| is_positive(p)).map(area).sum::<f64>() > area(&g) * 1.001;
        if !split && g.len() <= 80 || eps > size * 0.02 {
            return g;
        }
        eps = (eps * 1.6).max(size * 0.001);
    }
}

#[cfg(test)]
mod overlap_tests {
    use super::*;

    #[test]
    fn parts_nest_only_inside_the_boundary() {
        use crate::geom::pt;
        // a triangular offcut on a 20 x 10 sheet: squares must stay inside it
        let tri = [pt(0.0, 0.0), pt(10.0, 0.0), pt(0.0, 10.0)];
        let sq = vec![pt(0.0, 0.0), pt(1.0, 0.0), pt(1.0, 1.0), pt(0.0, 1.0)];
        let parts: Vec<NestPart> = (0..12).map(|_| NestPart { outline: sq.clone() }).collect();
        let places = nest_shapes_with(&parts, 20.0, 10.0, 0.0, 0.0, 0, false, Some(&tri));
        let n = places.iter().filter(|p| p.placed).count();
        assert!(n >= 8, "{n} placed");
        for p in places.iter().filter(|p| p.placed) {
            for q in &sq {
                let (x, y) = (q.x + p.offset.x, q.y + p.offset.y);
                assert!(x >= -1e-6 && y >= -1e-6 && x + y <= 10.0 + 1e-6, "({x}, {y}) is outside the offcut");
            }
        }
    }

    #[test]
    fn mirrored_placements_stay_on_the_sheet_and_apart() {
        use crate::geom::pt;
        // an L-shaped (handed) part, eight of them on a sheet just big enough
        let l = vec![pt(0.0, 0.0), pt(3.0, 0.0), pt(3.0, 1.0), pt(1.0, 1.0), pt(1.0, 2.0), pt(0.0, 2.0)];
        let parts: Vec<NestPart> = (0..8).map(|_| NestPart { outline: l.clone() }).collect();
        let places = nest_shapes_with(&parts, 10.0, 6.0, 0.1, 0.1, 90, true, None);
        let placed: Vec<Vec<Pt>> = places.iter().zip(&parts).filter(|(p, _)| p.placed).map(|(p, part)| {
            let (s, c) = p.rotation.sin_cos();
            part.outline.iter().map(|q| { let x = if p.mirror { -q.x } else { q.x }; pt(c * x - s * q.y + p.offset.x, s * x + c * q.y + p.offset.y) }).collect()
        }).collect();
        assert_eq!(placed.len(), 8);
        for o in &placed {
            assert!(o.iter().all(|q| q.x > 0.0 && q.x < 10.0 && q.y > 0.0 && q.y < 6.0), "{o:?}");
        }
        let paths: Vec<PathD> = placed.iter().map(|o| to_path(o)).collect();
        for a in 0..paths.len() {
            for b in a + 1..paths.len() {
                let both = clipper2_rust::intersect_d(&vec![paths[a].clone()], &vec![paths[b].clone()], FillRule::NonZero, PREC);
                assert!(both.iter().map(|p| area(p).abs()).sum::<f64>() < 1e-6, "parts {a} and {b} overlap");
            }
        }
    }

    /// placed outline of part i
    fn placed(parts: &[NestPart], out: &[NestPlacement], i: usize) -> Vec<Pt> {
        let (s, c) = out[i].rotation.sin_cos();
        parts[i].outline.iter().map(|q| Pt { x: c * q.x - s * q.y + out[i].offset.x, y: s * q.x + c * q.y + out[i].offset.y }).collect()
    }

    #[test]
    fn a_small_part_is_never_nested_on_top_of_a_bigger_one() {
        // a 16 x 14 rectangle, a pentagon that would fit inside it, and a small square: all must end up apart
        let rect = vec![Pt { x: 0.0, y: 0.0 }, Pt { x: 16.0, y: 0.0 }, Pt { x: 16.0, y: 14.0 }, Pt { x: 0.0, y: 14.0 }];
        let pent: Vec<Pt> = (0..5).map(|k| { let a = k as f64 * std::f64::consts::TAU / 5.0 + 0.3; Pt { x: 40.0 + 6.5 * a.cos(), y: 40.0 + 6.5 * a.sin() } }).collect();
        let small = vec![Pt { x: 0.0, y: 0.0 }, Pt { x: 3.0, y: 0.0 }, Pt { x: 3.0, y: 3.0 }, Pt { x: 0.0, y: 3.0 }];
        let parts = [NestPart { outline: rect }, NestPart { outline: pent }, NestPart { outline: small }];
        for rot in [0, 90] {
            let out = nest_shapes(&parts, 48.0, 48.0, 0.25, 0.5, rot);
            assert!(out.iter().all(|p| p.placed));
            let shapes: Vec<PathD> = (0..3).map(|i| placed(&parts, &out, i).iter().map(|q| PointD::new(q.x, q.y)).collect()).collect();
            for i in 0..3 {
                for j in i + 1..3 {
                    let both = clipper2_rust::intersect_d(&vec![shapes[i].clone()], &vec![shapes[j].clone()], FillRule::NonZero, PREC);
                    let overlap: f64 = both.iter().map(|p| area(p).abs()).sum();
                    assert!(overlap < 1e-6, "rotation step {rot}: parts {i} and {j} overlap by {overlap:.3} sq in");
                }
            }
        }
    }

    fn blobs(n: usize) -> Vec<NestPart> {
        let blob = |i: usize| (0..120).map(|k| { let t = k as f64 * std::f64::consts::TAU / 120.0; let r = 9.0 + i as f64 * 0.05 + 2.0 * (t * (3 + i % 4) as f64).sin(); Pt { x: r * t.cos(), y: r * t.sin() } }).collect();
        (0..n).map(|i| NestPart { outline: blob(i) }).collect()
    }

    /// GBurn ticket #515: five curved parts took 24 s, a dozen many minutes; the work must not grow back
    #[test]
    fn curved_parts_nest_apart_on_few_points() {
        let parts = blobs(12);
        let n = Nester::new(&parts, 150.0, 100.0, 3.0, 3.0, 90, false, None);
        assert!(n.variants.iter().all(|v| v.path.len() <= 80), "{:?}", n.variants.iter().map(|v| v.path.len()).max());
        let out = nest_shapes(&parts, 150.0, 100.0, 3.0, 3.0, 90);
        assert!(out.iter().all(|p| p.placed), "{out:?}");
        let all: Vec<Vec<Pt>> = (0..parts.len()).map(|i| placed(&parts, &out, i)).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(a.iter().all(|q| q.x > 4.49 && q.y > 4.49 && q.x < 145.51 && q.y < 95.51), "part {i} is over the edge");
            for b in &all[..i] {
                // outline points 0.5 apart: the gap of 3 less what that leaves out
                let near = a.iter().flat_map(|p| b.iter().map(move |q| (p.x - q.x).hypot(p.y - q.y))).fold(f64::MAX, f64::min);
                assert!(near > 2.95, "{near}");
            }
        }
    }

    #[test]
    fn copies_are_worked_out_once_and_the_rest_goes_on_the_next_sheet() {
        let sq = |s: f64, x: f64| NestPart { outline: vec![Pt { x, y: 0.0 }, Pt { x: x + s, y: 0.0 }, Pt { x: x + s, y: s }, Pt { x, y: s }] };
        let mut parts: Vec<NestPart> = (0..7).map(|k| sq(40.0, k as f64 * 400.0)).collect();
        parts.push(sq(200.0, 0.0));
        let mut n = Nester::new(&parts, 100.0, 100.0, 3.0, 3.0, 90, false, None);
        assert_eq!(n.variants.len(), 2, "a square is the same turned, and so are its copies");
        assert!(n.fits(0) && !n.fits(7));
        let mut sheets = Vec::new();
        for _ in 0..3 {
            while !n.step() {}
            sheets.push(n.placements().iter().filter(|p| p.placed).count());
            n.next_sheet();
        }
        assert_eq!(sheets, [4, 3, 0]);
    }

    /// any mix of shapes, sizes and gaps: nothing overlaps, nothing leaves the sheet
    #[test]
    fn random_parts_never_overlap() {
        let mut seed = 7u64;
        let mut rnd = move |lo: f64, hi: f64| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); lo + (hi - lo) * ((seed >> 33) as f64 / (1u64 << 31) as f64) };
        for round in 0..30 {
            let same = rnd(0.0, 1.0) < 0.4; // nearly equal parts now and then
            let parts: Vec<NestPart> = (0..9).map(|_| {
                let (m, size, x) = (rnd(3.0, 14.0) as usize, if same { 9.0 + rnd(0.0, 0.01) } else { rnd(3.0, 25.0) }, rnd(-300.0, 300.0));
                let m = if same { 8 } else { m };
                NestPart { outline: (0..m).map(|k| { let (t, r) = (k as f64 * std::f64::consts::TAU / m as f64, if same { size } else { size * rnd(0.3, 1.0) }); Pt { x: x + r * t.cos(), y: r * t.sin() } }).collect() }
            }).collect();
            let (gap, turn) = ([0.0, 0.5, 3.0][round % 3], [0, 90, 45][round / 3 % 3]);
            let out = nest_shapes_with(&parts, 90.0, 80.0, gap, 2.0, turn, false, None);
            assert!(out.iter().filter(|p| p.placed).count() > 2, "round {round}");
            let all: Vec<(usize, PathD)> = (0..parts.len()).filter(|&i| out[i].placed).map(|i| (i, to_path(&placed(&parts, &out, i)))).collect();
            for (k, (i, a)) in all.iter().enumerate() {
                assert!(a.iter().all(|q| q.x > 1.99 && q.y > 1.99 && q.x < 88.01 && q.y < 78.01), "round {round}: {i} over the edge");
                for (j, b) in &all[..k] {
                    let both = intersect_d(&vec![a.clone()], &vec![b.clone()], FillRule::NonZero, PREC);
                    let o: f64 = both.iter().map(|p| area(p).abs()).sum();
                    assert!(o < 0.02, "round {round} gap {gap} turn {turn} same {same}: {i} on {j} by {o}");
                }
            }
        }
    }

    /// the convolution against the plain way: every edge of one swept along every edge of the other, and one inside the other
    #[test]
    fn no_go_areas_match_the_swept_ones() {
        let swept = |a: &PathD, b: &PathD| {
            let neg = map(b, |q| PointD::new(-q.x, -q.y));
            let mut v = minkowski_sum_d(&neg, a, true, PREC);
            for p in b { v.push(map(a, |r| PointD::new(r.x - p.x, r.y - p.y))); }
            for q in a { v.push(map(&neg, |r| PointD::new(r.x + q.x, r.y + q.y))); }
            union_subjects_d(&v, FillRule::NonZero, PREC)
        };
        let mut seed = 11u64;
        let mut rnd = move |lo: f64, hi: f64| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); lo + (hi - lo) * ((seed >> 33) as f64 / (1u64 << 31) as f64) };
        // stars, combs on a grid (parallel edges everywhere), a C with a narrow mouth
        let mut shape = |k: usize| -> PathD {
            let r: PathD = match k % 4 {
                0 | 1 => { let n = rnd(3.0, 30.0) as usize; (0..n).map(|k| { let (t, r) = (k as f64 * std::f64::consts::TAU / n as f64, rnd(2.0, 12.0)); PointD::new(r * t.cos(), r * t.sin()) }).collect() }
                2 => { let n = rnd(1.0, 6.0) as usize; let mut v = vec![PointD::new(0.0, 0.0), PointD::new(2.0 * n as f64, 0.0)]; for k in (0..n).rev() { let (x, h) = (2.0 * k as f64, 2.0 + rnd(0.0, 5.0).floor()); v.extend([PointD::new(x + 2.0, h), PointD::new(x + 1.0, h), PointD::new(x + 1.0, 1.0), PointD::new(x, 1.0)]); } v }
                _ => { let s = rnd(1.0, 1.6); [(0.0, 0.0), (10.0, 0.0), (10.0, 4.5), (8.0, 4.5), (8.0, 2.0), (2.0, 2.0), (2.0, 8.0), (8.0, 8.0), (8.0, 5.5), (10.0, 5.5), (10.0, 10.0), (0.0, 10.0)].iter().map(|&(x, y)| PointD::new(x * s, y * s)).collect() }
            };
            let r = largest(&union_subjects_d(&vec![r], FillRule::NonZero, PREC));
            if is_positive(&r) { r } else { r.into_iter().rev().collect() }
        };
        for round in 0..2000 {
            let (a, b) = (shape(round), shape(round / 4));
            let (got, want) = (no_go(&a, &b), swept(&a, &b));
            // (signed: the hair between two equal outlines comes back as a ring, its hole negative)
            let off = [difference_d(&got, &want, FillRule::NonZero, PREC), difference_d(&want, &got, FillRule::NonZero, PREC)].iter().map(|v| v.iter().map(area).sum::<f64>().abs()).fold(0.0, f64::max);
            assert!(off < 0.05, "round {round}: {off} apart, {a:?} {b:?}");
        }
    }

    #[test]
    fn an_outline_that_crosses_itself_keeps_its_place_to_itself() {
        let eight = |s: f64| NestPart { outline: vec![Pt { x: 0.0, y: 0.0 }, Pt { x: 20.0 * s, y: 20.0 }, Pt { x: 20.0 * s, y: 0.0 }, Pt { x: 0.0, y: 20.0 }] };
        let parts: Vec<NestPart> = (0..6).map(|k| eight(1.0 + k as f64 * 0.1)).collect();
        for gap in [0.0, 1.0] {
            let out = nest_shapes(&parts, 70.0, 60.0, gap, 1.0, 90);
            assert!(out.iter().filter(|p| p.placed).count() >= 4);
            // each 8 as its two triangles
            let tri: Vec<(usize, PathsD)> = (0..6).filter(|&i| out[i].placed).map(|i| { let q = to_path(&placed(&parts, &out, i)); let c = PointD::new((q[0].x + q[1].x) / 2.0, (q[0].y + q[1].y) / 2.0); (i, vec![vec![q[0], c, q[3]], vec![c, q[2], q[1]]]) }).collect();
            for (k, (i, a)) in tri.iter().enumerate() {
                for (j, b) in &tri[..k] {
                    let up = |v: &PathsD| v.iter().map(|p| if is_positive(p) { p.clone() } else { p.iter().rev().copied().collect() }).collect::<PathsD>();
                    let o: f64 = intersect_d(&up(a), &up(b), FillRule::NonZero, PREC).iter().map(area).sum();
                    assert!(o.abs() < 0.02, "gap {gap}: {i} on {j} by {o}");
                }
            }
        }
    }
}
