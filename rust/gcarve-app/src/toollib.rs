//! The user's bit library (Qt: ~/Library/Application Support/GCarve/GCarve/tools.json): loaded into new projects,
//! saved whenever the Tools dialog edits it. Imports: GCarve tools.json and Fusion 360 tools.json; Vectric .vtdb on the
//! desktop (vtdb.rs).

#[allow(unused_imports)] // a file may only use it under one cfg
use gcarve_ui::i18n;
use gcarve_core::document::{Tool, ToolType};
use gcarve_core::project::{tool_library_from_json, tool_library_to_json};
use serde_json::Value;

pub const KEY: &str = "tools.json";

pub fn load() -> Vec<Tool> {
    tool_library_from_json(&crate::store::load(KEY).unwrap_or_default())
}

/// The library file read once, changed and written. False = nothing was changed: it could not be opened or written (said
/// by `App::sync_library`). Four stock bits and the change over a library nobody could read was the end of it.
pub fn change(f: impl FnOnce(&mut Vec<Tool>)) -> bool {
    let Ok(text) = crate::store::try_load(KEY) else { return crate::library::not_saved() };
    crate::library::forget_unread("bits", text.as_deref());
    let before = tool_library_from_json(text.as_deref().unwrap_or_default());
    let mut tools = before.clone();
    f(&mut tools);
    crate::library::bits_changed(&before, &tools);
    store(&tools) || crate::library::not_saved()
}

#[cfg(test)]
pub fn save(tools: &[Tool]) {
    change(|l| *l = tools.to_vec());
}

/// The file alone (`change` also notes what changed on this device). False = it could not be written.
pub fn store(tools: &[Tool]) -> bool {
    crate::store::keep_unreadable(KEY);
    let written = crate::store::try_save(KEY, &tool_library_to_json(tools));
    crate::library::touched(); // goes up to the account (App::sync_library)
    written
}

/// The Tool Library edits the open project's bits: only what changed there goes into the saved library. (The project's
/// whole list used to replace it: one edit in somebody else's project, and every bit of one's own was gone.)
pub fn save_changes(before: &[Tool], after: &[Tool]) -> bool {
    change(|lib| {
        // the maker's limit was filled in for the open drawing (`catalog::fill_limits`): that alone is no edit, and the
        // library's own bit has to be found without it
        let bare = |l: &[Tool]| -> Vec<Tool> {
            let as_kept = |t: &Tool| Some(Tool { max_rpm: 0, ..t.clone() }).filter(|b| t.max_rpm > 0 && lib.contains(b));
            l.iter().map(|t| as_kept(t).unwrap_or_else(|| t.clone())).collect()
        };
        let (before, mut after) = (bare(before), bare(after));
        // filled in while the window was open: nobody edited that bit, whatever feeds the library has for its name
        for t in after.iter_mut().filter(|t| t.max_rpm > 0 && !before.contains(t)) {
            let as_opened = Tool { max_rpm: 0, ..t.clone() };
            if before.contains(&as_opened) {
                *t = as_opened;
            }
        }
        apply_changes(lib, &before, &after, |t| &t.name, false)
    })
}

#[cfg(test)]
mod limit_tests {
    use super::*;

    #[test]
    fn a_limit_filled_in_by_itself_is_no_edit_of_the_library() {
        crate::store::in_memory();
        let bit = |feed: f64, max: i32| Tool { name: "Twin".into(), catalog: "x".into(), feed_xy: feed, max_rpm: max, ..Default::default() };
        // the second of two with one name is edited: the first keeps its feeds
        store(&[bit(10.0, 0), bit(20.0, 0)]);
        save_changes(&[bit(10.0, 6000), bit(20.0, 6000)], &[bit(10.0, 6000), bit(25.0, 6000)]);
        assert_eq!(load().iter().map(|t| (t.feed_xy, t.max_rpm)).collect::<Vec<_>>(), [(10.0, 0), (25.0, 6000)]);
        // deleted: the right one
        store(&[bit(10.0, 0), bit(20.0, 0)]);
        save_changes(&[bit(10.0, 6000), bit(20.0, 6000)], &[bit(10.0, 6000)]);
        assert_eq!(load().iter().map(|t| t.feed_xy).collect::<Vec<_>>(), [10.0]);
        // online the limits come after the window was opened: nothing was edited, nothing is written over
        store(&[bit(10.0, 0)]);
        let mut other = Tool { name: "Other".into(), ..Default::default() };
        let before = [bit(10.0, 0), other.clone()];
        other.feed_xy = 77.0;
        save_changes(&before, &[bit(10.0, 6000), other]);
        assert_eq!(load().iter().map(|t| (t.feed_xy, t.max_rpm)).collect::<Vec<_>>(), [(10.0, 0), (77.0, 0)]);
        // and the project's bit has other feeds than the library's of that name
        store(&[bit(10.0, 0)]);
        let more = |f: f64| Tool { name: "Other".into(), feed_xy: f, ..Default::default() };
        save_changes(&[bit(7.0, 0), more(1.0)], &[bit(7.0, 6000), more(2.0)]);
        assert_eq!(load().iter().map(|t| t.feed_xy).collect::<Vec<_>>(), [10.0, 2.0], "the library keeps its own feeds");
    }
}

/// (the custom machines too: library.rs) `beside`: a new one goes beside another of its name that `before` didn't show.
/// Not so a bit: the library's own stays, with the feeds the person gave it.
pub fn apply_changes<T: Clone + PartialEq>(lib: &mut Vec<T>, before: &[T], after: &[T], name_of: impl Fn(&T) -> &str, beside: bool) {
    // the very same one first: two may have one name
    let place = |lib: &[T], t: &T| lib.iter().position(|x| x == t).or_else(|| lib.iter().position(|x| name_of(x) == name_of(t)));
    let put = |lib: &mut Vec<T>, was: &T, t: &T| match place(lib, was) {
        Some(k) => lib[k] = t.clone(),
        None => lib.push(t.clone()),
    };
    if before.len() == after.len() {
        // edited, perhaps renamed: found by the name it had
        before.iter().zip(after).filter(|(b, a)| b != a).for_each(|(b, a)| put(lib, b, a));
        return;
    }
    let named = |l: &[T], t: &T| l.iter().filter(|x| name_of(x) == name_of(t)).count();
    // each of `after` is one of `before`, or new or edited; twins count one by one
    let mut fresh = after.to_vec();
    let lost: Vec<&T> = before.iter().filter(|b| fresh.iter().position(|a| a == *b).map(|k| fresh.remove(k)).is_none()).collect();
    // deletions first: an edited twin has another's place otherwise
    for (i, b) in lost.iter().enumerate() {
        let taken = lost[..i].iter().filter(|x| name_of(x) == name_of(b)).count();
        if named(after, b) + taken < named(before, b) {
            if let Some(k) = place(lib, b) {
                lib.remove(k);
            }
        }
    }
    for t in &fresh {
        if named(after, t) <= named(before, t) {
            put(lib, t, t);
        } else if named(before, t) > 0 || !lib.contains(t) && (beside || named(lib, t) == 0) {
            lib.push(t.clone());
        }
    }
}

/// Merge `incoming` into `tools` by name (same name = replaced, keeping its tool-changer slot when the import has
/// none). Returns (added, updated); the added ones are the last `added` tools.
pub fn merge(tools: &mut Vec<Tool>, incoming: Vec<Tool>) -> (usize, usize) {
    let (mut added, mut updated) = (0, 0);
    for mut t in incoming {
        match tools.iter_mut().find(|x| x.name == t.name) {
            Some(x) => {
                if t.slot == 0 {
                    t.slot = x.slot;
                }
                *x = t;
                updated += 1;
            }
            None => {
                tools.push(t);
                added += 1;
            }
        }
    }
    (added, updated)
}

/// Tool-changer machines (`slots` > 0): bits from index `from` on without a slot get the lowest free one (rack full = 0).
pub fn assign_slots(tools: &mut [Tool], from: usize, slots: i32) {
    if slots <= 0 {
        return;
    }
    for i in from..tools.len() {
        if tools[i].slot == 0 {
            let used: Vec<i32> = tools.iter().map(|t| t.slot).collect();
            tools[i].slot = (1..=slots).find(|s| !used.contains(s)).unwrap_or(0);
        }
    }
}

/// Slots of the document's machine (0 = manual tool changes).
pub fn machine_slots(doc: &gcarve_core::document::Document) -> i32 {
    doc.material.machine.as_ref().map_or(0, |m| m.tool_slots)
}

/// Fusion 360 tool library (`tools.json` inside the .tools zip): `data[]` with geometry DC/TA/NOF, unit, start-values
/// presets (v_f, v_f_plunge, n). Same mapping as the Qt importer.
pub fn fusion_tools_from_json(text: &str) -> Result<Vec<Tool>, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let data = root.get("data").and_then(Value::as_array).filter(|a| !a.is_empty()).ok_or(i18n::t("No tools found (for a .tools file, unzip it and pick tools.json)"))?;
    let mut out = Vec::new();
    for o in data {
        let kind = o.get("type").and_then(Value::as_str).unwrap_or("");
        if kind.contains("holder") || kind.contains("probe") {
            continue;
        }
        let geo = o.get("geometry").cloned().unwrap_or(Value::Null);
        let k = if o.get("unit").and_then(Value::as_str) == Some("millimeters") { 1.0 / 25.4 } else { 1.0 };
        let ta = geo.get("TA").and_then(Value::as_f64).unwrap_or(0.0);
        let ball = kind.contains("ball");
        let vbit = kind.contains("chamfer") || kind.contains("engrav") || (ta > 0.0 && !kind.contains("ball"));
        let mut t = Tool { name: o.get("description").and_then(Value::as_str).unwrap_or(i18n::t("Fusion tool")).to_string(), kind: if vbit { ToolType::VBit } else if ball { ToolType::BallNose } else { ToolType::EndMill }, ..Default::default() };
        t.diameter = geo.get("DC").and_then(Value::as_f64).unwrap_or(0.25) * k;
        if vbit {
            t.angle = if ta > 0.0 { 2.0 * ta } else { 90.0 };
        }
        if let Some(n) = geo.get("NOF").and_then(Value::as_i64).filter(|&n| n > 0) {
            t.flutes = n as i32;
        }
        if let Some(p) = o.get("start-values").and_then(|s| s.get("presets")).and_then(Value::as_array).and_then(|a| a.first()) {
            t.feed_xy = p.get("v_f").and_then(Value::as_f64).unwrap_or(100.0) * k;
            t.feed_z = p.get("v_f_plunge").and_then(Value::as_f64).map(|v| v * k).unwrap_or(t.feed_xy / 2.0);
            t.rpm = p.get("n").and_then(Value::as_f64).unwrap_or(18000.0) as i32;
        }
        t.stepdown = t.diameter;
        out.push(t);
    }
    Ok(out)
}

/// A picked file: GCarve library (`tools` array) or Fusion (`data` array).
pub fn import(text: &str) -> Result<Vec<Tool>, String> {
    if text.contains("\"data\"") && !text.contains("\"tools\"") {
        return fusion_tools_from_json(text);
    }
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if v.get("tools").and_then(Value::as_array).is_some_and(|a| !a.is_empty()) {
        Ok(tool_library_from_json(text))
    } else {
        Err(i18n::t("Not a GCarve bit library or Fusion tools.json").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fusion_import_maps_units_and_vbits() {
        let json = r#"{"data":[{"type":"flat end mill","unit":"millimeters","description":"6mm flat","geometry":{"DC":6.35,"NOF":3},
            "start-values":{"presets":[{"v_f":2540,"v_f_plunge":508,"n":16000}]}},
            {"type":"chamfer mill","unit":"inches","description":"V 60","geometry":{"DC":0.5,"TA":30}},
            {"type":"ball end mill","unit":"inches","description":"ball","geometry":{"DC":0.25,"NOF":2}},
            {"type":"holder","description":"skip"}]}"#;
        let t = fusion_tools_from_json(json).unwrap();
        assert_eq!((t.len(), t[2].kind), (3, ToolType::BallNose));
        assert!((t[0].diameter - 0.25).abs() < 1e-9 && t[0].flutes == 3 && (t[0].feed_xy - 100.0).abs() < 1e-9 && t[0].rpm == 16000);
        assert_eq!(t[1].kind, ToolType::VBit);
        assert_eq!(t[1].angle, 60.0);
        let mut lib = vec![Tool { name: "V 60".into(), ..Default::default() }];
        assert_eq!(merge(&mut lib, t), (2, 1));
    }

    /// The project open in the Tool Library holds other bits than the library: an edit there touches that bit only.
    #[test]
    fn an_edit_in_a_project_keeps_the_rest_of_the_library() {
        let t = |n: &str, f: i32| Tool { name: n.into(), flutes: f, ..Default::default() };
        let names = |l: &[Tool]| l.iter().map(|t| format!("{}{}", t.name, t.flutes)).collect::<Vec<_>>().join(" ");
        let lib = vec![t("A", 2), t("B", 2), t("C", 2)];
        let run = |before: &[Tool], after: &[Tool]| {
            let mut l = lib.clone();
            apply_changes(&mut l, before, after, |t| &t.name, false);
            names(&l)
        };
        assert_eq!(run(&[t("X", 2)], &[t("X", 3)]), "A2 B2 C2 X3", "a new bit's edit");
        assert_eq!(run(&[t("X", 2), t("B", 2)], &[t("X", 2), t("B", 4)]), "A2 B4 C2", "one of the library's");
        assert_eq!(run(&[t("B", 2)], &[t("Bee", 2)]), "A2 Bee2 C2", "renamed");
        assert_eq!(run(&[t("X", 2), t("B", 2)], &[t("X", 2)]), "A2 C2", "deleted");
        assert_eq!(run(&[t("X", 2)], &[t("X", 2), t("X copy", 2)]), "A2 B2 C2 X copy2", "duplicated");
        assert_eq!(run(&lib, &[t("A", 2), t("C", 2)]), "A2 C2");
        assert_eq!(run(&[t("X", 2)], &[t("X", 2), t("B", 2)]), "A2 B2 C2", "added to a project, and the library has it");
        assert_eq!(run(&[t("X", 2)], &[t("X", 2), t("B", 9)]), "A2 B2 C2", "… with the person's own feeds");
        // twins
        let twins = |lib: &[Tool], before: &[Tool], after: &[Tool]| {
            let mut l = lib.to_vec();
            apply_changes(&mut l, before, after, |t| &t.name, true);
            names(&l)
        };
        let two = [t("X", 1), t("X", 2)];
        assert_eq!(twins(&two, &two, &[t("X", 20)]), "X20", "one deleted, the other edited");
        assert_eq!(twins(&two, &two, &two[..1]), "X1");
        assert_eq!(twins(&[t("X", 1), t("X", 1)], &[t("X", 1), t("X", 1)], &[t("X", 1)]), "X1", "the very same twice");
        assert_eq!(twins(&two, &two, &[]), "");
        assert_eq!(twins(&[t("X", 5)], &[], &[t("X", 1)]), "X5 X1", "another computer's machine of that name stays");
    }

    #[test]
    fn slots_fill_the_lowest_free_pocket() {
        let mut lib: Vec<Tool> = (0..4).map(|i| Tool { name: format!("t{i}"), slot: [2, 0, 0, 0][i], ..Default::default() }).collect();
        assign_slots(&mut lib, 0, 0);
        assert_eq!(lib[1].slot, 0, "manual machines keep slot 0");
        assign_slots(&mut lib, 2, 3);
        assert_eq!(lib.iter().map(|t| t.slot).collect::<Vec<_>>(), [2, 0, 1, 3]);
        let n = lib.len();
        lib.push(Tool { name: "full".into(), ..Default::default() });
        assign_slots(&mut lib, n, 3);
        assert_eq!(lib[n].slot, 0, "rack full");
        merge(&mut lib, vec![Tool { name: "t0".into(), ..Default::default() }]);
        assert_eq!(lib[0].slot, 2, "re-import keeps the slot");
    }
}
