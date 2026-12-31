//! Document -> toolpaths -> G-code files, the way the Qt app's Canvas did it (regenerate / buildAllJobs / exportGcode),
//! shared by the desktop and web apps. Pure: no file system, no UI.

use crate::cam::{self, effective_tool, preset_for};
use crate::document::{Document, OpType, Tool};
use crate::feeds::{assess_feeds_range, chip_groups, chip_load_range, classify_material, suggest_feeds, ChipRange, Cutter, MaterialClass, FeedAssessment, FeedSuggestion};
use crate::job::{Job, Toolpath};
use crate::postdef::{find_post, post_jobs, PostDef, PostOutput};
use crate::relief::generate_relief_rest;

fn cutter(t: &Tool) -> Cutter {
    Cutter { vbit: t.kind == crate::document::ToolType::VBit, diameter: t.cut_diameter(), flutes: t.flutes }
}

/// The bit maker's chip load for the board material, when the tool came from the bit database.
pub fn maker_chip(t: &Tool, material: &str) -> Option<ChipRange> {
    chip_groups(classify_material(material)).iter().find_map(|g| t.chip_loads.get(*g)).map(|r| ChipRange { lo: r[0], hi: r[1] })
}

/// Maker charts and GCarve's own table assume a rigid industrial router. Lighter machines flex and chatter at those
/// chip loads, so suggestions scale by the machine's class: (chip load factor, pass depth factor).
/// ponytail: two numbers per class from Carbide 3D / Sienci starting feeds vs the Amana / Onsrud charts; per-machine
/// rigidity data would be better if makers published it.
pub fn class_factor(class: &str) -> (f64, f64) {
    match class {
        "prosumer" => (0.6, 0.75),
        "hobby" => (0.35, 0.5),
        "desktop" | "handheld" => (0.3, 0.4),
        _ => (1.0, 1.0), // industrial, or no machine picked
    }
}

/// GCarve's own chip loads for this bit and material, for a rigid machine.
fn table_chip(t: &Tool, c: MaterialClass) -> ChipRange {
    chip_load_range(c, if t.kind == crate::document::ToolType::VBit { t.diameter.min(0.125) } else { t.cut_diameter() })
}

/// The chip loads for this bit in `material` on a machine of `class`, and how far the class lowered them (1 = not).
/// The makers of light machines publish wood figures close to `class_factor`, but take plastic (which melts) and
/// aluminum (which rubs) much nearer the full chip load. A bit maker's figure that is already gentle is never brought
/// below our own table for the class, nor raised above what the maker says (docs/CHIP-LOADS-BY-MACHINE-2026-12.md).
fn class_chip(t: &Tool, material: &str, class: &str) -> (ChipRange, f64) {
    let c = classify_material(material);
    let kc = class_factor(class).0.max(match c {
        MaterialClass::Plastic => 0.8,
        MaterialClass::Aluminum => 0.6,
        _ => 0.0,
    });
    let table = table_chip(t, c);
    let base = maker_chip(t, material).unwrap_or(table);
    let k = (kc * ((table.lo + table.hi) / (base.lo + base.hi).max(1e-9)).max(1.0)).min(1.0);
    (ChipRange { lo: base.lo * k, hi: base.hi * k }, k)
}

/// How the job's machine moves, for time estimates: its published rapid speed (else 400 in/min) and a typical
/// acceleration for its class (makers rarely publish it).
pub fn motion(doc: &Document) -> crate::order::Motion {
    let m = doc.material.machine.as_ref();
    let accel = match m.map(|m| m.class.as_str()) {
        Some("industrial") => 100.0,
        Some("prosumer") => 40.0,
        Some("hobby") => 20.0,
        Some("desktop" | "handheld") => 12.0,
        _ => 30.0,
    };
    crate::order::Motion { rapid_ipm: m.map(|m| m.rapid_xy).filter(|&r| r > 0.0).unwrap_or(400.0), accel }
}

/// The most this bit should turn: its maker's limit, and for wide cutters the size's own (the rim gets too fast: most
/// makers allow about 12,000 from 2.5 in on). `None`: nothing known, nothing to say.
pub fn rpm_limit(t: &Tool) -> Option<i32> {
    let wide = match t.diameter {
        d if d > 3.5 => Some(10000),
        d if d >= 2.5 => Some(12000),
        _ => None,
    };
    [Some(t.max_rpm).filter(|m| *m > 0), wide].into_iter().flatten().min()
}

/// The spindle can't go as slowly as this bit needs
fn too_fast_a_spindle(doc: &Document, t: &Tool) -> Option<String> {
    let min = doc.material.machine.as_ref().map_or(0.0, |m| m.rpm_min);
    let limit = rpm_limit(t).filter(|l| f64::from(*l) < min)?;
    if t.rpm <= 0 || t.kind == crate::document::ToolType::Plasma {
        return None; // it doesn't turn
    }
    Some(if limit == t.max_rpm {
        format!("{}: this spindle can't run slowly enough for this bit: it goes no slower than {min:.0} RPM, and the maker allows {limit} at most. Don't use this bit on this machine.", t.name)
    } else {
        format!("{}: this spindle can't run slowly enough for a cutter this wide: it goes no slower than {min:.0} RPM, and a cutter of this size should not turn faster than about {limit}. Don't use this bit on this machine.", t.name)
    })
}

/// Feed suggestion within the machine's limits (spindle RPM range, max feeds) and, when known, the maker's chip load.
pub fn suggest(doc: &Document, t: &Tool) -> FeedSuggestion {
    let m = doc.material.machine.as_ref();
    let mut max_rpm = m.map(|m| m.rpm_max).filter(|&r| r > 0.0).unwrap_or(18000.0);
    if !t.catalog.is_empty() {
        max_rpm = max_rpm.min(f64::from(t.rpm.max(1000))); // the maker's recommended / max RPM for this bit
    }
    let limit = rpm_limit(t);
    max_rpm = max_rpm.min(limit.map_or(f64::MAX, f64::from));
    let max_feed = m.map(|m| m.feed_xy).filter(|&f| f > 0.0).unwrap_or(600.0);
    let mut s = suggest_feeds(&cutter(t), &doc.material.kind, max_rpm as i32, max_feed);
    let rpm_min = m.map(|m| m.rpm_min).unwrap_or(0.0);
    if f64::from(s.rpm) < rpm_min {
        // the spindle can't go slower: keep the chip load by feeding faster, but never past what the bit may turn (then
        // `too_fast_a_spindle` says that the two don't go together)
        s.rpm = limit.map_or(rpm_min as i32, |l| l.min(rpm_min as i32));
    }
    let class = m.map_or("", |m| m.class.as_str());
    let (_, kd) = class_factor(class);
    let (cr, _) = class_chip(t, &doc.material.kind, class);
    let chip = (cr.lo + cr.hi) / 2.0;
    s.stepdown = (s.stepdown * kd * 1000.0).round() / 1000.0;
    if t.cut_length > 0.0 && t.kind != crate::document::ToolType::VBit {
        s.stepdown = s.stepdown.min(t.cut_length); // a 1 in surfacing cutter has 1/4 in of edge
    } else if t.diameter > 1.0 && t.kind != crate::document::ToolType::VBit {
        s.stepdown = s.stepdown.min(0.125); // how long a wide cutter's edges are is not known: often a fraction of an inch
    }
    let flutes = f64::from(t.flutes.max(1));
    let feed = (f64::from(s.rpm) * flutes * chip).min(max_feed);
    if (feed - s.feed_xy).abs() > 0.5 {
        s.feed_z = (s.feed_z * feed / s.feed_xy.max(1.0)).round();
        s.feed_xy = feed.round();
    }
    s.chip_load = s.feed_xy / (f64::from(s.rpm) * flutes);
    if let Some(fz) = m.map(|m| m.feed_z).filter(|&f| f > 0.0) {
        s.feed_z = s.feed_z.min(fz);
    }
    s
}

/// Risk meter for typed feeds, against the maker's chip load when the tool has one.
pub fn assess(doc: &Document, t: &Tool, feed_xy: f64, feed_z: f64, rpm: i32, stepdown: f64) -> FeedAssessment {
    let mat = &doc.material.kind;
    // the meter's sweet spot follows the machine: a hobby router at an industrial chip load chatters or stalls
    let (cr, kc) = class_chip(t, mat, doc.material.machine.as_ref().map_or("", |m| m.class.as_str()));
    let mut a = assess_feeds_range(&cutter(t), cr, mat, feed_xy, feed_z, rpm, stepdown);
    if kc < 0.995 && a.meter > 0.7 {
        a.message += &format!(" The range is lowered to {:.0}% for a machine of this class.", kc * 100.0); // else a maker's own number looks refused
    }
    a
}

/// The tool as it will cut: material preset, or the suggestion (machine limits, maker chip load) when auto feeds is on.
pub fn tool_for_cut(doc: &Document, i: usize) -> Tool {
    let t = &doc.tools[i];
    if preset_for(t, &doc.material.kind).is_some() || !doc.material.auto_feeds || t.own_feeds {
        return effective_tool(t, &doc.material.kind);
    }
    if t.kind == crate::document::ToolType::Plasma {
        return effective_tool(t, &doc.material.kind); // a torch's speed comes from its cut chart, never the chip-load advice
    }
    let s = suggest(doc, t);
    let mut e = t.clone();
    e.feed_xy = s.feed_xy;
    e.feed_z = s.feed_z;
    e.rpm = s.rpm;
    e.stepdown = s.stepdown;
    e
}

/// Cutting order: a profile that cuts a part right through with no tabs, listed before a toolpath that still has
/// work inside that part, would free the part before it is finished (export check, active sheet). Also: small parts
/// (under 16 sq in) cut free with no tabs, which shift into the bit or get thrown.
pub fn order_issues(doc: &Document) -> Vec<String> {
    let rect_of = |op: &crate::document::Op| {
        let mut r = crate::geom::Rect::default();
        for c in doc.contours_of(&doc.op_shape_ids(op)) {
            r.add_rect(&crate::geom::bounds(&c));
        }
        r
    };
    let mut out = Vec::new();
    for (i, cut) in doc.ops.iter().enumerate() {
        let through = cut.kind == OpType::Profile && cut.side != crate::document::Side::Inside && !cut.tabs && cut.depth >= doc.material.t - 1e-3;
        if !through {
            continue;
        }
        let part = rect_of(cut);
        if part.is_empty() {
            continue;
        }
        let outlines: Vec<crate::geom::Rect> = doc.contours_of(&doc.op_shape_ids(cut)).iter().filter(|c| c.closed).map(crate::geom::bounds).collect();
        let small = outlines.iter().enumerate().filter(|(k, r)| r.w() * r.h() < 16.0 && !outlines.iter().enumerate().any(|(j, o)| j != *k && o.contains(r) && o.w() * o.h() > r.w() * r.h())).count();
        if small > 0 && cut.skin <= 0.0 {
            out.push(format!("\"{}\" cuts {small} small part{} free with no tabs: {} can shift into the bit or be thrown. Add tabs or an onion skin, or hold {} down.", cut.name, if small == 1 { "" } else { "s" }, if small == 1 { "it" } else { "they" }, if small == 1 { "it" } else { "them" }));
        }
        // later toolpaths that work inside the part (another cut-out of the same shapes doesn't count)
        let later: Vec<&str> = doc.ops[i + 1..].iter().filter(|o| doc.op_shape_ids(o) != doc.op_shape_ids(cut)).filter(|o| { let r = rect_of(o); !r.is_empty() && part.contains(&r) }).map(|o| o.name.as_str()).collect();
        if !later.is_empty() {
            out.push(format!("\"{}\" cuts the part free before {} {} cut: move it below {} in the toolpath list (right-click › Cut Later), or give it tabs.", cut.name, later.join(", "), if later.len() == 1 { "is" } else { "are" }, if later.len() == 1 { "it" } else { "them" }));
        }
    }
    out
}

/// What would push the chosen machine past its published limits (export check; the user can still export anyway).
pub fn machine_issues(doc: &Document, eff: &[Tool]) -> Vec<String> {
    let Some(m) = &doc.material.machine else { return Vec::new() };
    let mut out = Vec::new();
    let b = &doc.material;
    if m.travel_x > 0.0 && m.travel_y > 0.0 {
        let fits = |w: f64, h: f64| w <= m.travel_x + 1e-6 && h <= m.travel_y + 1e-6;
        if let Some([x, y]) = b.table_shift() {
            // from the zero to the board's far side, not turned: it lies where it lies
            let (ox, oy, _) = cam::origin_shift(b);
            let span = |lo: f64, len: f64| (lo + len).max(0.0) - lo.min(0.0);
            let (w, h) = (span(x + ox, b.w), span(y + oy, b.h));
            if !fits(w, h) {
                out.push(format!("The board at X {x:.2}, Y {y:.2} in on the table needs {w:.2} × {h:.2} in, more than the {} travel ({:.1} × {:.1} in).", m.name, m.travel_x, m.travel_y));
            }
        } else if !fits(b.w, b.h) && !fits(b.h, b.w) {
            out.push(format!("Board {:.2} × {:.2} in is bigger than the {} travel ({:.1} × {:.1} in).", b.w, b.h, m.name, m.travel_x, m.travel_y));
        }
    }
    if m.travel_z > 0.0 && b.t + b.safe_z > m.travel_z {
        out.push(format!("Board thickness + safe Z ({:.2} in) is more than the {} Z travel ({:.1} in).", b.t + b.safe_z, m.name, m.travel_z));
    }
    // every bit the job loads, the clearing ones too
    let loaded: std::collections::BTreeSet<usize> = doc.ops.iter().flat_map(|o| std::iter::once(o.tool).chain(o.clear_tools())).filter(|&t| t >= 0 && (t as usize) < eff.len()).map(|t| t as usize).collect();
    if m.tool_slots > 0 {
        // tool changer: each needs its own pocket in the rack
        if loaded.len() > m.tool_slots as usize {
            out.push(format!("This job uses {} bits but the {} tool changer has {} slots.", loaded.len(), m.name, m.tool_slots));
        }
        let mut seen: std::collections::BTreeMap<i32, &str> = Default::default();
        for &i in &loaded {
            let t = &eff[i];
            if t.slot <= 0 {
                out.push(format!("{}: no slot in the tool changer, so its T number may be another bit's. Set its slot in the Tool Library.", t.name));
            }
            if t.slot > m.tool_slots {
                out.push(format!("{}: slot {} is beyond the {}-slot tool changer.", t.name, t.slot, m.tool_slots));
            }
            if t.slot > 0 {
                if let Some(other) = seen.insert(t.slot, &t.name) {
                    out.push(format!("{} and {} are both in slot {}.", other, t.name, t.slot));
                }
            }
        }
    }
    for i in loaded {
        let t = &eff[i];
        if m.rpm_max > 0.0 && f64::from(t.rpm) > m.rpm_max {
            out.push(format!("{}: {} RPM is above the spindle's {} max.", t.name, t.rpm, m.rpm_max));
        }
        if let Some(w) = too_fast_a_spindle(doc, t) {
            out.push(w);
        } else if m.rpm_min > 0.0 && f64::from(t.rpm) < m.rpm_min {
            out.push(format!("{}: {} RPM is below the spindle's {} minimum.", t.name, t.rpm, m.rpm_min));
        }
        if m.feed_xy > 0.0 && t.feed_xy > m.feed_xy {
            out.push(format!("{}: feed {} in/min is above the machine's {} in/min.", t.name, t.feed_xy, m.feed_xy));
        }
        if m.feed_z > 0.0 && t.feed_z > m.feed_z {
            out.push(format!("{}: plunge {} in/min is above the machine's {} in/min.", t.name, t.feed_z, m.feed_z));
        }
    }
    out
}

pub struct Generated {
    /// per op (same index as doc.ops), empty for ops that can't run
    pub paths: Vec<Vec<Toolpath>>,
    pub warnings: Vec<String>,
    /// per op: rough cutting time in minutes at the programmed feeds (rapids at 400 in/min)
    pub minutes: Vec<f64>,
    /// app live preview: tool of an extra, not yet added toolpath at the end of `paths`
    pub draft_tool: i32,
}

/// Toolpaths for every op on the active sheet.
pub fn regenerate(doc: &Document) -> Generated {
    regenerate_some(doc, &|_| true)
}

/// Only the toolpaths `want` picks (by op index); the others come back empty with no time (the app works out just
/// what is on screen while drawing).
pub fn regenerate_some(doc: &Document, want: &dyn Fn(usize) -> bool) -> Generated {
    regenerate_beside(doc, want, 0)
}

/// `regenerate_some` when `held` moves of the same sheet's other toolpaths are kept already (the online app works them
/// out one at a time): together they stay under `cam::MOVE_LIMIT`.
pub fn regenerate_beside(doc: &Document, want: &dyn Fn(usize) -> bool, held: usize) -> Generated {
    let mut g = Generated { paths: Vec::new(), warnings: Vec::new(), minutes: Vec::new(), draft_tool: -1 };
    let mo = motion(doc);
    for (i, op) in doc.ops.iter().enumerate() {
        if !want(i) {
            g.paths.push(Vec::new());
            g.minutes.push(0.0);
            continue;
        }
        if op.sheet_scope >= 0 && op.sheet_scope != doc.active_sheet {
            // for shapes op_shape_ids says so too; a 3D model or an imported program has none
            g.paths.push(Vec::new());
            g.minutes.push(0.0);
            continue;
        }
        let tool_ok = op.tool >= 0 && (op.tool as usize) < doc.tools.len();
        if !tool_ok {
            g.paths.push(Vec::new());
            g.minutes.push(0.0);
            g.warnings.push(format!("{}: no tool", op.name));
            continue;
        }
        let tool = tool_for_cut(doc, op.tool as usize);
        for i in std::iter::once(op.tool).chain(op.clear_tools()).filter_map(|i| usize::try_from(i).ok()).filter(|i| *i < doc.tools.len()) {
            if let Some(w) = too_fast_a_spindle(doc, &tool_for_cut(doc, i)).filter(|w| !g.warnings.contains(w)) {
                g.warnings.push(w);
            }
        }
        let feeds_of = crate::feeds::unknown_material(&doc.material.kind).filter(|_| tool.rpm > 0 && !matches!(op.kind, OpType::Imported) && tool.kind != crate::document::ToolType::Plasma);
        if let Some(w) = feeds_of.filter(|w| !g.warnings.contains(w)) {
            g.warnings.push(w);
        }
        if doc.tools[op.tool as usize].own_feeds && tool.kind != crate::document::ToolType::Plasma {
            // feeds the person typed are used as they are; say so when they are far outside what the bit can take
            let a = assess(doc, &tool, tool.feed_xy, tool.feed_z, tool.rpm, cam::step_down(op.stepdown, &tool));
            let w = format!("{}: {} {}", tool.name, a.message, cam::REPORT);
            if a.level >= 2 && !g.warnings.contains(&w) {
                g.warnings.push(w);
            }
        }
        let clear = (op.clear_tool >= 0 && (op.clear_tool as usize) < doc.tools.len()).then(|| tool_for_cut(doc, op.clear_tool as usize));
        let mut r = if op.kind == OpType::Imported {
            let mut paths = crate::gimport::section_toolpaths(&op.gcode, &op.name);
            for tp in &mut paths {
                cam::enforce_safe_rapids(tp, doc.material.retract_z);
            }
            cam::CamResult { paths, warnings: Vec::new() }
        } else if op.kind == OpType::Relief {
            match crate::relief::model_for(doc, op.relief) {
                Some(rl) => {
                    let boundary = doc.contours_of(&doc.op_shape_ids(op));
                    // rest machining: the 3D finishing toolpaths above this one on the same model, with their areas
                    let all = crate::relief::ALL_MODELS;
                    let earlier: Vec<crate::relief::Earlier> = doc.ops[..i]
                        .iter()
                        .filter(|o| o.kind == OpType::Relief && (o.relief == op.relief || o.relief == all || op.relief == all))
                        // one that took the steep sides only, or the model's outline only, left the rest standing: what it
                        // did cut is cut again rather than something forgotten
                        .filter(|o| !o.waterline && (o.relief_area != 1 || op.relief_area == 1))
                        .filter(|o| (o.sheet_scope < 0 || o.sheet_scope == doc.active_sheet) && o.tool >= 0 && (o.tool as usize) < doc.tools.len())
                        .map(|o| crate::relief::Earlier { tool: tool_for_cut(doc, o.tool as usize), boundary: doc.contours_of(&doc.op_shape_ids(o)) })
                        .collect();
                    let rest = op.rest.then_some(earlier.as_slice());
                    let more: Vec<(i32, Tool)> = op.clear_more.iter().filter(|&&t| t >= 0 && (t as usize) < doc.tools.len()).map(|&t| (t, tool_for_cut(doc, t as usize))).collect();
                    let more: Vec<(i32, &Tool)> = more.iter().map(|(i, t)| (*i, t)).collect();
                    generate_relief_rest(op, &tool, if op.rough { clear.as_ref() } else { None }, &more, &rl, &doc.material, (!boundary.is_empty()).then_some(boundary.as_slice()), rest)
                }
                _ => cam::CamResult { paths: Vec::new(), warnings: vec![format!("{}: 3D model not loaded", op.name)] },
            }
        } else {
            let mut cs = doc.contours_of(&doc.op_shape_ids(op).into_iter().filter(|id| *id != op.section).collect::<Vec<_>>());
            // moulding: the cross-section rides along as the last contour (cam::generate_moulding)
            let moulding = op.kind == OpType::Flute && op.section > 0;
            match doc.find(op.section).filter(|_| moulding) {
                Some(s) if !cs.is_empty() => cs.push(s.c.clone()),
                None if moulding => cs.clear(),
                _ => {}
            }
            if cs.is_empty() {
                cam::CamResult { paths: Vec::new(), warnings: Vec::new() }
            } else {
                let more: Vec<(i32, Tool)> = op.clear_tools().filter(|&t| (t as usize) < doc.tools.len()).map(|t| (t, tool_for_cut(doc, t as usize))).collect();
                cam::generate_with(op, &tool, &cs, &doc.material, &more.iter().map(|(i, t)| (*i, t)).collect::<Vec<_>>())
            }
        };
        let len = |p: &[Toolpath]| p.iter().map(|t| t.moves.len()).sum::<usize>();
        if !cam::too_many(len(&r.paths).saturating_mul((op.array_rows.clamp(1, 500) * op.array_cols.clamp(1, 500)) as usize)) {
            cam::array_copies(op, &mut r.paths);
        }
        if let Some(rl) = (op.project_on > 0 && op.kind != OpType::Relief).then(|| crate::relief::model_for(doc, op.project_on)).flatten() {
            crate::relief::project_paths(&mut r.paths, &rl);
        }
        // the online app's memory: this toolpath alone, or with the ones before it
        let before: usize = held + g.paths.iter().map(|p| len(p)).sum::<usize>();
        cam::too_many(len(&r.paths));
        cam::too_many((before + len(&r.paths)) / 8 * 5);
        if cam::stopped() {
            r = cam::CamResult { paths: Vec::new(), warnings: vec![format!("{}: {}. Take a larger stepover or a larger bit, or open the project in the free desktop app, which has no such limit.", op.name, cam::TOO_MANY)] };
        }
        g.minutes.push(r.paths.iter().map(|tp| crate::order::estimate_minutes_with(tp, tp.feed_xy, tp.feed_z, mo)).sum::<f64>() + 0.0); // (an empty sum is -0: "about -0 min")
        g.paths.push(r.paths);
        // one line per problem, not one per shape (ticket #83: 40 open lines filled the side panel)
        for w in r.warnings {
            if !g.warnings.contains(&w) {
                g.warnings.push(w);
            }
        }
    }
    g
}

/// every bit with the feeds and speed it cuts this sheet's material at
fn cut_tools(doc: &Document) -> Vec<Tool> {
    (0..doc.tools.len()).map(|i| tool_for_cut(doc, i)).collect()
}

/// Every sheet's jobs, named "<project>_[SheetN_]NN_<tool>". `gen_active` is the active sheet's generated paths
/// (reused); other sheets are regenerated here.
pub fn all_jobs(doc: &Document, gen_active: &Generated, project: &str, timestamp: &str) -> Vec<Job> {
    all_jobs_each(doc, gen_active, project, timestamp, &Pick::default(), &mut |_, _, _| {})
}

/// Which toolpaths go into the files, and how.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pick {
    /// per toolpath of the document; one past the end counts as in, so the default is every toolpath
    pub keep: Vec<bool>,
    /// one file per toolpath, even where neighbours share a bit
    pub each: bool,
    /// a file longer than this many minutes is written in parts (`split::split_jobs`); 0 = never
    pub max_minutes: f64,
}

impl Pick {
    /// The rule wherever nobody ticks a list (Send to Control, Jobs, command line, assistants), and the ticks the
    /// export window starts with: a toolpath switched off in the list (its eye) is not cut, as in the simulation.
    pub fn shown(doc: &Document) -> Pick {
        Pick { keep: doc.ops.iter().map(|o| o.visible).collect(), ..Default::default() }
    }
    pub fn has(&self, i: usize) -> bool {
        self.keep.get(i).copied().unwrap_or(true)
    }
    /// names of the toolpaths left out
    pub fn left_out(&self, doc: &Document) -> Vec<String> {
        doc.ops.iter().enumerate().filter(|(i, _)| !self.has(*i)).map(|(_, o)| o.name.clone()).collect()
    }
    /// The document and its toolpaths with only the picked ones; None = all are in. Filter AFTER generating: a rest
    /// pass asks what the toolpaths before it cut, left out of these files or not.
    fn only(&self, doc: &Document, gen: &Generated) -> Option<(Document, Generated)> {
        if (0..doc.ops.len()).all(|i| self.has(i)) {
            return None;
        }
        fn some<T: Clone>(p: &Pick, v: &[T]) -> Vec<T> {
            v.iter().enumerate().filter(|(i, _)| p.has(*i)).map(|(_, x)| x.clone()).collect()
        }
        let mut d = doc.clone();
        d.ops = some(self, &doc.ops);
        // warnings start with their toolpath's name
        let about = |w: &str, o: &crate::document::Op| w.strip_prefix(o.name.as_str()).is_some_and(|r| r.starts_with([':', ' ']));
        let warnings = gen.warnings.iter().filter(|w| d.ops.iter().any(|o| about(w, o)) || !doc.ops.iter().any(|o| about(w, o))).cloned().collect();
        let g = Generated { paths: some(self, &gen.paths), minutes: some(self, &gen.minutes), warnings, draft_tool: -1 };
        Some((d, g))
    }
}

/// `all_jobs` of the picked toolpaths, calling `per_sheet(sheet document, its toolpaths, its jobs)` for every sheet as
/// it goes (both with only the picked ones).
fn all_jobs_each(doc: &Document, gen_active: &Generated, project: &str, timestamp: &str, pick: &Pick, per_sheet: &mut dyn FnMut(&Document, &Generated, &[Job])) -> Vec<Job> {
    let mut jobs = Vec::new();
    let sheets = doc.sheets.len().max(1);
    for si in 0..sheets {
        let other;
        let (d, g) = if si as i32 == doc.active_sheet {
            (doc, gen_active)
        } else {
            let mut d = doc.clone();
            d.set_active_sheet(si as i32);
            d.apply_bindings(); // thickness / board-w / board-h are this sheet's (Qt switchSheet): bound depths follow
            let g = regenerate(&d);
            other = (d, g);
            (&other.0, &other.1)
        };
        let only = pick.only(d, g);
        let (d, g) = only.as_ref().map_or((d, g), |o| (&o.0, &o.1));
        let eff = cut_tools(d); // this sheet's material decides the speeds
        let mut js = cam::build_jobs_with(&d.ops, &eff, &g.paths, &d.material, timestamp, pick.each);
        for j in &mut js {
            j.board_id[0] = si as i32;
            if sheets > 1 {
                j.filename = format!("Sheet{}_{}", si + 1, j.filename);
            }
            if !project.is_empty() {
                j.filename = format!("{project}_{}", j.filename);
            }
        }
        per_sheet(d, g, &js);
        jobs.extend(js);
    }
    jobs
}

/// A sheet's picture for the setup sheet: (data URI, board rect x0 y0 w h), None = no picture.
pub type SheetPicture = Option<(String, [f64; 4])>;

/// The setup sheet (printable job sheet) for an export with these settings: same jobs and file names (`names` =
/// the export dialog's, empty = the post's), one page per sheet. `picture(sheet document, its toolpaths)` gives the
/// top-down image as (data URI, board rect x0 y0 w h); the core has no image encoder.
#[allow(clippy::too_many_arguments)]
pub fn setup_sheet(
    doc: &Document, gen: &Generated, project: &str, date: &str, air_cut_raise: f64, post: &PostDef, names: &[String], picture: &mut dyn FnMut(&Document, &Generated) -> SheetPicture,
) -> String {
    setup_sheet_picked(doc, gen, project, date, air_cut_raise, post, names, &Pick::shown(doc), picture)
}

/// `setup_sheet` for an export of the picked toolpaths
#[allow(clippy::too_many_arguments)]
pub fn setup_sheet_picked(
    doc: &Document, gen: &Generated, project: &str, date: &str, air_cut_raise: f64, post: &PostDef, names: &[String], pick: &Pick, picture: &mut dyn FnMut(&Document, &Generated) -> SheetPicture,
) -> String {
    use crate::setupsheet::{setup_sheet_html, SetupPage, SetupSheet};
    let tools: Vec<Tool> = (0..doc.tools.len()).map(|i| tool_for_cut(doc, i)).collect();
    let mut pages: Vec<SetupPage> = Vec::new();
    let mut counts = Vec::new();
    let mut jobs = all_jobs_each(doc, gen, project, "", pick, &mut |d, g, js| {
        let mut p = SetupPage { board: d.material.clone(), ..Default::default() };
        for w in &g.warnings {
            if !p.warnings.contains(w) {
                p.warnings.push(w.clone()); // Qt camWarnings: duplicates removed
            }
        }
        let eff = cut_tools(d);
        p.warnings.extend(cam::safety_issues(&d.ops, &eff, &g.paths, &d.material));
        p.warnings.extend(keep_out_issues(d, &eff, &g.paths));
        if let Some((uri, rect)) = picture(d, g) {
            p.image = uri;
            p.image_rect = rect;
        }
        pages.push(p);
        counts.push(js.len());
    });
    // as in `export_picked`: what decides where the files are split
    if doc.material.merge && !pick.each {
        cam::merge_jobs(&mut jobs);
    }
    jobs.iter_mut().for_each(|j| j.a_axis = doc.material.rotary.is_some());
    let mut raise = 0.0;
    if air_cut_raise > 0.0 {
        // never less than what clears the thickest board: a smaller typed raise cut wood under a header that says
        // the bit stays above it
        raise = cam::make_air_cut(&mut jobs, air_cut_raise.max(self::air_cut_raise(doc)));
    }
    if pick.max_minutes > 0.0 {
        let mut left = counts.iter().scan(0, |a, n| { *a += n; Some(*a) }).collect::<Vec<usize>>(); // jobs up to the end of each page
        let (parts, _) = crate::split::split_jobs(jobs, !post.tool_change.is_empty(), pick.max_minutes, motion(doc), raise);
        for end in &mut left {
            *end = parts.iter().filter(|(k, _)| k < end).count();
        }
        counts = left.iter().scan(0, |a, n| Some(n - std::mem::replace(a, *n))).collect();
        jobs = parts.into_iter().map(|p| p.1).collect();
    }
    cam::start_sideways(&mut jobs);
    let files = post_files(&jobs, post);
    let numbers = crate::postdef::tool_numbers(&jobs);
    // the file each job is in (one tool-change file can hold them all)
    let file_of: Vec<usize> = (0..jobs.len()).map(|k| files.iter().position(|(_, r)| r.contains(&k)).unwrap_or(usize::MAX)).collect();
    let mut jobs = jobs.into_iter().enumerate();
    for (p, n) in pages.iter_mut().zip(counts) {
        for (k, j) in jobs.by_ref().take(n) {
            let f = files.get(file_of[k]).map(|(f, _)| clean_file_name(names.get(file_of[k]).map(String::as_str).unwrap_or(""), &f.filename));
            p.files.push(f.unwrap_or_else(|| j.filename.clone()));
            if !post.tool_change.is_empty() {
                p.tool_slots.push(numbers[k]); // TOOLNUM in the combined file
            }
            p.jobs.push(j);
        }
    }
    setup_sheet_html(&SetupSheet { project: project.to_string(), date: date.to_string(), post: post.name.clone(), mm: doc.bare_unit_in < 0.5, tools, pages, motion: motion(doc) })
}

/// The project's post: library id, or `user_posts` (id -> PostDef JSON) for uploaded ones; WinCNC when unknown.
pub fn active_post(doc: &Document, user_posts: &dyn Fn(&str) -> Option<PostDef>) -> PostDef {
    if let Some(p) = find_post(&doc.material.post) {
        return p.clone();
    }
    user_posts(&doc.material.post).unwrap_or_else(|| find_post("wincnc-single").cloned().expect("wincnc-single"))
}

/// The drawing's style isn't on this computer and `post` (from `active_post`) stands in for it: (its id, the other's name)
pub fn post_missing(doc: &Document, post: &PostDef) -> Option<(String, String)> {
    let id = &doc.material.post;
    (post.id != *id && !id.is_empty()).then(|| (id.clone(), post.name.clone()))
}

/// The posted files, each with the jobs in it. A tool-change post writes one file for all the jobs of a board: a new
/// sheet, tile or inlay plug, or another work offset (another station), starts a new file, so a running program never
/// goes on to a board that isn't there.
fn post_files(jobs: &[Job], post: &PostDef) -> Vec<(PostOutput, std::ops::Range<usize>)> {
    let same = cam::same_board;
    if post.tool_change.is_empty() || jobs.windows(2).all(|w| same(&w[0], &w[1])) {
        return post_part(jobs, post, 0);
    }
    // numbered among ALL jobs: T2 stays the same bit in every file
    let jobs: Vec<Job> = crate::postdef::tool_numbers(jobs).into_iter().zip(jobs).map(|(slot, j)| Job { slot, ..j.clone() }).collect();
    let mut at = 0;
    let mut out: Vec<(PostOutput, std::ops::Range<usize>)> = Vec::new();
    for part in jobs.chunk_by(same) {
        for (mut f, r) in post_part(part, post, at) {
            if out.iter().any(|(o, _)| o.filename == f.filename) {
                f.filename = format!("{}.{}", jobs[r.start].filename, post.extension); // with its number: "03_V-Bit"
            }
            out.push((f, r));
        }
        at += part.len();
    }
    out
}

fn post_part(jobs: &[Job], post: &PostDef, at: usize) -> Vec<(PostOutput, std::ops::Range<usize>)> {
    let files = post_jobs(jobs, post);
    let each = files.len() == jobs.len();
    files.into_iter().enumerate().map(|(i, f)| (f, if each { at + i..at + i + 1 } else { at..at + jobs.len() })).collect()
}

/// The usual height of an air cut or ghost run: over the thickest sheet, all sheets being raised alike. (`cam::make_air_cut`
/// goes higher when a move is deeper than that.)
pub fn air_cut_raise(doc: &Document) -> f64 {
    doc.sheets.iter().map(cam::air_cut_raise).fold(cam::air_cut_raise(&doc.material), f64::max)
}

pub struct ExportResult {
    pub files: Vec<PostOutput>,
    pub safety: Vec<String>,
    /// per file: (tools, toolpath names) inside it, for the export dialog (Qt Canvas::exportPlan)
    pub plan: Vec<(String, String)>,
    /// toolpaths of the document that are in none of the files (switched off in the list, or not ticked)
    pub left_out: Vec<String>,
}

/// G-code files for the whole project (all sheets), plus the safety findings for the active sheet.
pub fn export(doc: &Document, gen: &Generated, project: &str, timestamp: &str, air_cut_raise: f64, post: &PostDef) -> ExportResult {
    export_tiled(doc, gen, project, timestamp, air_cut_raise, post, None)
}

/// Height (inches above the board top) clamps and screw heads are taken to reach when the layer gives none, for the holder check.
const CLAMP_TOP: f64 = 1.0;

/// Toolpaths that come down near a clamp, screw or other no-go area (closed shapes of the active sheet on a layer
/// marked Keep out): any move below safe Z that passes within the bit's radius of one. Sampled every 0.05 in.
pub fn keep_out_issues(doc: &Document, tools: &[Tool], paths: &[Vec<Toolpath>]) -> Vec<String> {
    use crate::geom::{dist_to_segment, flatten, point_in_poly, pt, Pt, Rect};
    // clamps the layer says are taller than safe Z: a move at safe Z runs into them as well
    // (outline, its box, layer, the clamps' height for the holder check, the height the layer states or 0)
    let zones: Vec<(Vec<Pt>, Rect, &str, f64, f64)> = doc
        .shapes
        .iter()
        .filter(|s| s.sheet == doc.active_sheet && s.c.closed)
        .filter_map(|s| doc.layers.get(s.layer as usize).filter(|l| l.keep_out).map(|l| (s, l.name.as_str(), if l.clamp_height > 0.0 { l.clamp_height } else { CLAMP_TOP }, l.clamp_height)))
        .map(|(s, name, top, tall)| {
            let p = flatten(&s.c, 0.01);
            let mut r = Rect::default();
            p.iter().for_each(|q| r.add(*q));
            (p, r, name, top, tall)
        })
        .collect();
    // a rotary blank's chuck and tailstock are in the way like clamps
    let names: Vec<&str> = doc.ops.iter().map(|o| o.name.as_str()).collect();
    let radius = |i: i32| usize::try_from(i).ok().and_then(|i| tools.get(i)).map_or(0.0, |t| t.diameter / 2.0);
    let radii: Vec<f64> = doc.ops.iter().zip(paths).map(|(o, g)| g.iter().map(|tp| radius(if tp.tool >= 0 { tp.tool } else { o.tool })).fold(radius(o.tool), f64::max)).collect();
    let mut out: Vec<String> = crate::turning::holding_issues(&doc.material, &names, &radii, paths);
    if zones.is_empty() {
        return out;
    }
    let safe = doc.material.safe_z;
    let low = zones.iter().map(|z| z.4).fold(safe, f64::max) - 1e-6;
    for (op, gen) in doc.ops.iter().zip(paths) {
        for tp in gen {
            let ti = if tp.tool >= 0 { tp.tool } else { op.tool };
            let Some(t) = usize::try_from(ti).ok().and_then(|i| tools.get(i)) else { continue };
            // the holder is wider than the bit: from where it comes down to clamp height its radius counts
            let (r_bit, r_holder) = (t.diameter / 2.0, t.holder_dia.max(t.diameter) / 2.0);
            // the holder counts inside a zone when its clamps reach above the tip + stick-out
            let hit = |q: Pt, tip: f64| {
                zones.iter().filter(|z| tip < safe.max(z.4) - 1e-6).find(|(poly, b, _, top, _)| {
                    let r = if t.stick_out > 0.0 && tip + t.stick_out < *top { r_holder } else { r_bit };
                    q.x >= b.x0 - r && q.x <= b.x1 + r && q.y >= b.y0 - r && q.y <= b.y1 + r
                        && (point_in_poly(q, poly.len(), |i| (poly[i].x, poly[i].y)) || (0..poly.len()).any(|i| dist_to_segment(q, poly[i], poly[(i + 1) % poly.len()]) < r))
                })
            };
            let (mut x, mut y, mut z) = (0.0, 0.0, doc.material.safe_z);
            let mut found = None;
            for mv in &tp.moves {
                let (nx, ny, nz) = (mv.x.unwrap_or(x), mv.y.unwrap_or(y), mv.z.unwrap_or(z));
                if z.min(nz) < low {
                    let n = ((nx - x).hypot(ny - y) / 0.05).ceil().max(1.0) as usize;
                    found = (0..=n).find_map(|k| hit(pt(x + (nx - x) * k as f64 / n as f64, y + (ny - y) * k as f64 / n as f64), z.min(nz)));
                }
                (x, y, z) = (nx, ny, nz);
                if found.is_some() {
                    break;
                }
            }
            if let Some((_, _, name, _, _)) = found {
                let s = format!("{} ({}): comes down inside a keep-out area (layer \"{name}\"): clamp or screw in the way.", tp.name, t.name);
                if !out.contains(&s) {
                    out.push(s);
                }
            }
        }
    }
    out
}

/// The unbranded machines often have no home switches; a style that goes to machine zero can run the bit into the work there.
fn home_issue(doc: &Document, post: &PostDef) -> Option<String> {
    let m = doc.material.machine.as_ref()?;
    let goes_home = post.header.contains("G53") || post.tool_change.contains("G53") || post.footer.contains("G53");
    (m.id.starts_with("generic-") && goes_home).then(|| format!("The G-code style \"{}\" ends at the machine's own Z zero. Many {} machines have no home switches: raise Z all the way before you set machine zero, or choose \"Mach3 without home switches\".", post.name, m.name))
}

/// Export option: cut a board longer than the machine in sections (`cam::tile_jobs`), lengths in inches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tiling {
    pub along_x: bool,
    pub len: f64,
    pub overlap: f64,
}

/// `export`, optionally split into tiles (one set of files per tile).
pub fn export_tiled(doc: &Document, gen: &Generated, project: &str, timestamp: &str, air_cut_raise: f64, post: &PostDef, tiling: Option<Tiling>) -> ExportResult {
    export_tiled_with(doc, gen, project, timestamp, air_cut_raise, post, tiling, false)
}

/// `export_tiled`; `ghost` = the raised run with the spindle off (`cam::make_ghost`, `_GHOST` files)
#[allow(clippy::too_many_arguments)]
pub fn export_tiled_with(doc: &Document, gen: &Generated, project: &str, timestamp: &str, air_cut_raise: f64, post: &PostDef, tiling: Option<Tiling>, ghost: bool) -> ExportResult {
    export_picked(doc, gen, project, timestamp, air_cut_raise, post, tiling, ghost, &Pick::shown(doc))
}

/// `export_tiled_with` of the picked toolpaths. Every G-code file goes through here.
#[allow(clippy::too_many_arguments)]
pub fn export_picked(doc: &Document, gen: &Generated, project: &str, timestamp: &str, air_cut_raise: f64, post: &PostDef, tiling: Option<Tiling>, ghost: bool, pick: &Pick) -> ExportResult {
    // every sheet that gets files is checked, the open one first; the others' findings name their sheet
    let check = |d: &Document, g: &Generated| {
        let eff = cut_tools(d);
        let mut v = cam::safety_issues(&d.ops, &eff, &g.paths, &d.material);
        v.extend(machine_issues(d, &eff));
        v.extend(home_issue(d, post));
        v.extend(order_issues(d));
        v.extend(g.warnings.iter().filter(|w| w.contains(cam::TOO_MANY)).cloned()); // left out of the files
        v.extend(keep_out_issues(d, &eff, &g.paths));
        v
    };
    let mut safety = match pick.only(doc, gen) {
        Some((d, g)) => check(&d, &g),
        None => check(doc, gen),
    };
    let mut others = Vec::new();
    let mut jobs = all_jobs_each(doc, gen, project, timestamp, pick, &mut |d, g, js| {
        if d.active_sheet != doc.active_sheet && !js.is_empty() {
            others.extend(check(d, g).into_iter().filter(|i| !safety.contains(i)).map(|i| format!("{}: {i}", d.sheet_name(d.active_sheet as usize))));
        }
    });
    safety.extend(others);
    safety.extend(crate::plasma::post_issues(&jobs, post));
    // a style of the user's own: tried on a small job, because Simulate shows the toolpaths and not what the file says
    if post.controller == "Vectric .pp" && post.translated < crate::postdef::PP_TRANSLATION {
        safety.push(format!("The G-code style \"{}\" was made from its .pp file by an older GCarve that made mistakes (feeds, lines after arcs, comments). Upload the .pp file again before you cut.", post.name));
    } else if !crate::postdef::post_library().iter().any(|b| b.id == post.id) {
        safety.extend(crate::postdef::style_faults(post).into_iter().map(|f| format!("The G-code style \"{}\": {f}. Simulate doesn't show this. Look at the file before you cut, or choose another style.", post.name)));
    }
    let own = post.plasma.is_empty() && !crate::postdef::post_library().iter().any(|b| b.id == post.id);
    if own && !crate::postdef::starts_spindle(post) && jobs.iter().any(|j| j.rpm > 0) {
        // uploaded before 2026-12-23 the block that does it was left out; some makers' posts really have none
        safety.push(format!("The G-code style \"{}\" never switches the spindle on. Upload its .pp file again, or start the spindle by hand.", post.name));
    }
    if let Some(f) = jobs.iter().map(|j| j.fixture).find(|f| (54..=59).contains(f)).filter(|_| !crate::postdef::writes_fixture(post)) {
        safety.push(format!("The G-code style \"{}\" can't name a work offset: G{f} from Job Setup is NOT in the file. Choose that zero on the machine before you start.", post.name));
    }
    if doc.material.merge && !pick.each {
        cam::merge_jobs(&mut jobs);
    }
    if let Some(dia) = doc.material.rotary {
        cam::wrap_jobs(&mut jobs, dia);
        if doc.material.rotary_y {
            for j in &mut jobs {
                j.a_along_y = true;
                j.notes.push("ROTARY ALONG Y: the length is the Y axis, A turns the blank".into());
            }
        }
        if !post.linear.contains("{Y}") {
            safety.push(format!("Rotary job: the \"{}\" post writes plain numbers and can't name an A axis; choose a G-code post for the rotary.", post.name));
        }
        if tiling.is_some() {
            safety.push("Tiling doesn't apply to a rotary job: the files are NOT tiled.".into());
        }
    }
    let mut raise = 0.0;
    if ghost {
        raise = cam::make_ghost(&mut jobs, air_cut_raise.max(self::air_cut_raise(doc)));
    } else if air_cut_raise > 0.0 {
        // never less than what clears the thickest board: a smaller typed raise cut wood under a header that says
        // the bit stays above it
        raise = cam::make_air_cut(&mut jobs, air_cut_raise.max(self::air_cut_raise(doc)));
    }
    if let Some(t) = tiling.filter(|_| doc.material.rotary.is_none()) {
        if doc.material.origin != 0 {
            safety.push("Tiling needs XY zero at the board's bottom-left corner (Board settings): the files are NOT tiled.".into());
        } else if t.len <= t.overlap || t.len <= 0.0 {
            safety.push("Tiling: the tile length must be larger than the overlap: the files are NOT tiled.".into());
        } else {
            jobs = cam::tile_jobs(&jobs, t.along_x, t.len, t.overlap, if t.along_x { doc.material.w } else { doc.material.h });
        }
    }
    let mo = motion(doc);
    if pick.max_minutes > 0.0 {
        // (after the raise and the tiles: each of their files is split like any other)
        let (parts, whole) = crate::split::split_jobs(jobs, !post.tool_change.is_empty(), pick.max_minutes, mo, raise);
        jobs = parts.into_iter().map(|p| p.1).collect();
        safety.extend(whole);
    }
    cam::lay_on_table(&mut jobs);
    cam::go_home(&mut jobs);
    cam::start_sideways(&mut jobs);
    let (files, holds): (Vec<PostOutput>, Vec<_>) = post_files(&jobs, post).into_iter().unzip();
    let plan = holds
        .into_iter()
        .map(|r| {
            let mine = &jobs[r];
            let mut paths: Vec<&str> = Vec::new();
            for tp in mine.iter().flat_map(|j| &j.toolpaths) {
                if !paths.contains(&tp.name.as_str()) {
                    paths.push(&tp.name);
                }
            }
            // cutting time at the programmed feeds with the machine's rapids and acceleration (`motion`)
            // (of a rotary job the way round the blank, not its degrees)
            let round = doc.material.rotary.map(|dia| std::f64::consts::PI * dia / 360.0);
            let mins: f64 = mine.iter().flat_map(|j| j.toolpaths.iter().map(move |tp| (j, tp))).map(|(j, tp)| match round.filter(|_| j.a_axis) {
                Some(k) => {
                    let tp = Toolpath { moves: tp.moves.iter().map(|m| crate::job::Move { y: m.y.map(|a| a * k), ..*m }).collect(), ..tp.clone() };
                    crate::order::estimate_minutes_with(&tp, tp.feed_xy, tp.feed_z, mo)
                }
                None => crate::order::estimate_minutes_with(tp, tp.feed_xy, tp.feed_z, mo),
            }).sum();
            let time = if mins < 1.0 { "under 1 min".to_string() } else if mins < 90.0 { format!("about {:.0} min", mins) } else { format!("about {:.1} h", mins / 60.0) };
            (mine.iter().map(|j| j.tool.as_str()).collect::<Vec<_>>().join(" + "), format!("{}  ·  {time}", paths.join(", ")))
        })
        .collect();
    ExportResult { files, safety, plan, left_out: pick.left_out(doc) }
}

/// A user-typed export file name (Qt cleanFileName): no folders, the post's extension kept when none is typed.
pub fn clean_file_name(typed: &str, original: &str) -> String {
    let n: String = typed.trim().chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect();
    if n.is_empty() {
        return original.to_string();
    }
    match original.rsplit_once('.') {
        Some((_, ext)) if !n.contains('.') => format!("{n}.{ext}"),
        _ => n,
    }
}
