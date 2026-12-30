//! Long files in parts by time (ticket #526: a 13 hour relief, the machine switched off over night). Each part is a
//! program of its own: it starts high, comes down where the part before has cut already, and ends lifted.
//! A part never begins or ends inside a move. The places, best first: a new bit, a new toolpath, a lift; and in 3D
//! toolpaths, whose bit cuts from above everywhere, also the end of a row (a sharp turn) or of any other move. Every other
//! cut is only left where its toolpath lifts by itself: a keyhole or T-slot bit can't come up anywhere else.
use crate::cam::same_board;
use crate::job::{Job, Move, MoveType};
use crate::order::{move_minutes, Motion};

/// how far back along the cut a part starts again (inches): the bit is down and at speed when it meets new wood
const REPEAT: f64 = 0.3;
/// the estimate has no lead-in and lead-out: a little under the limit
const SPARE: f64 = 0.98;

type P3 = (f64, f64, f64);
/// before move `m` of toolpath `t` of job `j`
type At = (usize, usize, usize);

fn step(p: P3, m: &Move) -> P3 {
    (m.x.unwrap_or(p.0), m.y.unwrap_or(p.1), m.z.unwrap_or(p.2))
}

/// where the bit is when toolpath `t` begins
fn start(j: &Job, t: usize) -> P3 {
    j.toolpaths[..t].iter().flat_map(|tp| &tp.moves).fold((0.0, 0.0, 0.0), step)
}

fn lift(j: &Job) -> f64 {
    j.toolpaths.iter().flat_map(|t| &t.moves).filter_map(|m| m.z).fold(f64::MIN, f64::max)
}

/// `jobs` in parts of at most `max` minutes, each with the number of the job it comes from. `combined`: the post writes
/// all bits of a board into one file, so the limit counts for them together. `raise`: how much higher than the real cut
/// everything runs (air cut, ghost run). The texts say what could not be split.
pub fn split_jobs(jobs: Vec<Job>, combined: bool, max: f64, mo: Motion, raise: f64) -> (Vec<(usize, Job)>, Vec<String>) {
    let mut out = Vec::new();
    let mut problems = Vec::new();
    let mut at = 0;
    let groups: Vec<usize> = if combined { jobs.chunk_by(same_board).map(<[Job]>::len).collect() } else { vec![1; jobs.len()] };
    for n in groups {
        let g = &jobs[at..at + n];
        let minutes = |j: &Job| j.toolpaths.iter().map(|tp| move_minutes(tp, tp.feed_xy, tp.feed_z, mo).iter().sum::<f64>()).sum::<f64>();
        let total: f64 = g.iter().map(minutes).sum();
        let whole = total <= max || max <= 0.0;
        let odd = g.iter().any(|j| j.a_axis || j.plasma.is_some());
        if !whole && odd {
            problems.push(format!("\"{}\" is longer than the limit and stays one file: rotary and plasma jobs are not split.", g[0].filename));
        }
        let cuts = if whole || odd { Vec::new() } else { places(g, total, max * SPARE, mo, raise) };
        if cuts.is_empty() {
            out.extend(g.iter().enumerate().map(|(k, j)| (at + k, j.clone())));
        } else {
            out.extend(parts(g, &cuts, total).into_iter().map(|(k, j)| (at + k, j)));
        }
        let ends = std::iter::once(0.0).chain(cuts.iter().map(|c| c.1)).chain([total]).collect::<Vec<_>>();
        if !whole && !odd && ends.windows(2).any(|w| w[1] - w[0] > max * 1.001) {
            problems.push(format!("\"{}\": a part is longer than the limit. The bit doesn't lift in time there, and only 3D toolpaths can be split while it is down.", g[0].filename));
        }
        at += n;
    }
    (out, problems)
}

/// Where the parts end: (place, minutes from the start, the bit is up there)
fn places(g: &[Job], total: f64, max: f64, mo: Motion, raise: f64) -> Vec<(At, f64, bool)> {
    let mut cuts: Vec<(At, f64, bool)> = Vec::new();
    // the parts are about equally long; round the middle of the way there is room to look for a good place
    let window = |from: f64| {
        let left = total - from;
        let n = (left / max).ceil();
        let len = left / n;
        (n > 1.0).then_some((from + len, from + len * 0.85, from + (len * 1.15).min(max)))
    };
    let Some(mut win) = window(0.0) else { return cuts };
    let (mut now, mut from) = (0.0, 0.0);
    let mut best: Option<(u8, f64, At, f64, bool)> = None; // rank, distance to the target, place, minutes, up
    let mut last: Option<(At, f64, bool)> = None;
    for (j, job) in g.iter().enumerate() {
        let top = if job.z_zero == "Table" { job.board[2] } else { 0.0 } + raise;
        let mut p = (0.0, 0.0, f64::MAX);
        for (t, tp) in job.toolpaths.iter().enumerate() {
            let mins = move_minutes(tp, tp.feed_xy, tp.feed_z, mo);
            let mut dir: Option<(f64, f64)> = None; // of the cut that led here
            for (m, mv) in tp.moves.iter().enumerate() {
                let q = step(p, mv);
                let d = (mv.kind == MoveType::Linear && (q.0 - p.0).hypot(q.1 - p.1) > 1e-6).then(|| {
                    let l = (q.0 - p.0).hypot(q.1 - p.1);
                    ((q.0 - p.0) / l, (q.1 - p.1) / l)
                });
                if (j, t, m) != (0, 0, 0) && now > from + 1e-9 {
                    let up = p.2 > top + 1e-6;
                    let rank = match (up, m, t) {
                        (_, 0, 0) => 0,
                        (true, 0, _) => 1,
                        (true, ..) => 2,
                        _ if dir.zip(d).is_some_and(|(a, b)| a.0 * b.0 + a.1 * b.1 < 0.5) => 3,
                        _ => 4,
                    };
                    let up = up || rank == 0;
                    let here = ((j, t, m), now, up);
                    let may = up || tp.from_above;
                    if may && now > win.2 {
                        // past the window: the best place in it, else the last one before it (one very long move)
                        let c = best.take().map(|b| (b.2, b.3, b.4)).or(last.filter(|l| l.1 > from + 1e-9)).unwrap_or(here);
                        from = c.1;
                        cuts.push(c);
                        match window(from) {
                            Some(w) => win = w,
                            None => return cuts,
                        }
                    }
                    if may && now > win.1 {
                        let off = (now - win.0).abs();
                        if best.as_ref().is_none_or(|b| (rank, off) < (b.0, b.1)) {
                            best = Some((rank, off, here.0, now, up));
                        }
                    }
                    if may {
                        last = Some(here);
                    }
                }
                dir = d;
                now += mins[m];
                p = q;
            }
        }
    }
    cuts.extend(best.map(|b| (b.2, b.3, b.4)));
    cuts
}

fn parts(g: &[Job], cuts: &[(At, f64, bool)], total: f64) -> Vec<(usize, Job)> {
    let mut out: Vec<(usize, Job)> = Vec::new();
    let n = cuts.len() + 1;
    let end = (g.len(), 0, 0);
    for k in 0..n {
        let from = if k == 0 { ((0, 0, 0), 0.0, true) } else { cuts[k - 1] };
        let to = cuts.get(k).map_or((end, total, true), |c| *c);
        let ((j0, t0, m0), (j1, t1, m1)) = (from.0, to.0);
        for (j, job) in g.iter().enumerate().skip(j0).take_while(|(j, _)| *j < j1 || *j == j1 && (t1, m1) != (0, 0)) {
            let high = lift(job);
            let mut part = Job { toolpaths: Vec::new(), ..job.clone() };
            for (t, tp) in job.toolpaths.iter().enumerate() {
                let a = if j == j0 && t < t0 { continue } else if j == j0 && t == t0 { m0 } else { 0 };
                let b = if j == j1 && t > t1 { break } else if j == j1 && t == t1 { m1 } else { tp.moves.len() };
                if a >= b {
                    continue;
                }
                let mut moves = Vec::with_capacity(b - a + 4);
                if j == j0 && t == t0 && (t0, m0) != (0, 0) {
                    // back along the cut a little, over that place, down into what is cut already
                    let mut ends = vec![start(job, t)]; // where the bit is before each move
                    for m in &tp.moves[..m0] {
                        ends.push(step(ends[ends.len() - 1], m));
                    }
                    let (mut s, mut back) = (m0, 0.0);
                    let mut q = ends[s];
                    while !from.2 && s > 1 && back < REPEAT && tp.moves[s - 1].kind != MoveType::Rapid {
                        let (a, b) = (ends[s - 1], ends[s]);
                        let l = (b.0 - a.0).hypot(b.1 - a.1);
                        // of a long straight move only its end
                        let f = if tp.moves[s - 1].kind == MoveType::Linear && back + l > REPEAT { (REPEAT - back) / l } else { 1.0 };
                        q = (b.0 + (a.0 - b.0) * f, b.1 + (a.1 - b.1) * f, b.2 + (a.2 - b.2) * f);
                        back += l;
                        s -= 1;
                    }
                    moves.push(Move::rapid(Some(q.0), Some(q.1), Some(high)));
                    if !from.2 {
                        moves.push(Move::linear(Some(q.0), Some(q.1), Some(q.2)));
                    }
                    moves.extend_from_slice(&tp.moves[s..b]);
                } else {
                    moves.extend_from_slice(&tp.moves[a..b]);
                }
                part.toolpaths.push(crate::job::Toolpath { moves, ..tp.clone() });
            }
            if part.toolpaths.is_empty() {
                continue;
            }
            if j == j1 {
                part.toolpaths.last_mut().unwrap().moves.push(Move::rapid(None, None, Some(high)));
            }
            part.board_id[4] = k as i32 + 1;
            part.filename += &format!("_PART{}of{n}", k + 1);
            let hours = |m: f64| if m < 90.0 { format!("{m:.0} min") } else { format!("{:.1} h", m / 60.0) };
            part.notes.push(format!("PART {} OF {n}, ABOUT {}: RUN THE PARTS IN THIS ORDER", k + 1, hours(to.1 - from.1).to_uppercase()));
            if k == 0 {
                part.notes.push("Leave the board clamped until the last part is done".into());
            } else {
                part.notes.push("If the machine was off: home it, then check X, Y and Z zero".into());
                part.notes.push("No home switches: set X and Y zero at the same place as before".into());
                if job.z_zero == "Table" {
                    part.notes.push("Z zero is the table: touch off there".into());
                } else {
                    part.notes.push("Z zero is the TOP of the board: touch off where nothing was cut".into());
                    part.notes.push("On the table Z is minus the board thickness, not zero".into());
                }
                let same_bit = j > 0 && j == j0 && (t0, m0) == (0, 0) && g[j - 1].tool == job.tool || (t0, m0) != (0, 0);
                part.notes.push(if j == j0 && same_bit { "It goes on with the same bit: leave it in".into() } else { format!("New bit: {}. Set Z zero for it", job.tool) });
            }
            out.push((j, part));
        }
    }
    out
}
