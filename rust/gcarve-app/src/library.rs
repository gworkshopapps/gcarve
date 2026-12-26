//! The user's own bits (toollib.rs) and custom machines, kept locally and with the account
//! (/api/account/library) so every device has them, and sharing them by email (/api/shares).

#[allow(unused_imports)] // a file may only use it under one cfg
use gcarve_ui::i18n;
use gcarve_core::document::{MachineLimits, Tool};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

const MACHINES_KEY: &str = "machines.json";

/// bumped on every local library save: the app uploads when it moves (App::sync_library)
static REV: AtomicU64 = AtomicU64::new(1);

pub fn rev() -> u64 {
    REV.load(Ordering::Relaxed)
}

/// The saved library moved: it goes up to the account.
pub fn touched() {
    REV.fetch_add(1, Ordering::Relaxed);
}

/// What was changed on this device and the account has not taken yet, by name, and whose account it was: bits edited
/// offline, or whose upload failed, were replaced by the account's older copy at the next sign-in. (By name: one edit
/// made the whole list of this device win, a new computer's stock bits over the account's own feeds.)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Unsent {
    who: String,
    bits: BTreeSet<String>,
    machines: BTreeSet<String>,
}

const UNSENT: &str = "library-unsent";
/// the account this device's library was last merged with ("" = never signed in)
const WHO: &str = "library-who";

pub fn unsent() -> Unsent {
    crate::store::load(UNSENT).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn changed(bits: Vec<String>, machines: Vec<String>) {
    let who = crate::store::load(WHO).unwrap_or_default();
    let mut u = Some(unsent()).filter(|u| u.who == who).unwrap_or(Unsent { who, ..Default::default() });
    u.bits.extend(bits);
    u.machines.extend(machines);
    crate::store::save(UNSENT, &serde_json::to_string(&u).unwrap_or_default());
}

pub fn bits_changed(before: &[Tool], after: &[Tool]) {
    changed(after.iter().filter(|t| !before.contains(t)).map(|t| t.name.clone()).collect(), Vec::new());
}

pub fn sent() {
    crate::store::save(UNSENT, "");
}

/// A machine the user set up (not in the database, or a database machine with their own numbers)
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomMachine {
    pub limits: MachineLimits,
    /// post-processor id ("" = keep the project's)
    pub post: String,
}

pub fn machines() -> Vec<CustomMachine> {
    crate::store::load(MACHINES_KEY).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save_machines(m: &[CustomMachine]) {
    let before = machines();
    changed(Vec::new(), m.iter().filter(|x| !before.contains(x)).map(|x| x.limits.name.clone()).collect());
    store_machines(m);
}

fn store_machines(m: &[CustomMachine]) {
    crate::store::keep_unreadable(MACHINES_KEY);
    crate::store::save(MACHINES_KEY, &serde_json::to_string(m).unwrap_or_default());
    touched();
}

/// Add or replace by name; returns true when it was new
pub fn upsert_machines(list: &mut Vec<CustomMachine>, incoming: Vec<CustomMachine>) -> usize {
    let mut added = 0;
    for m in incoming {
        match list.iter_mut().find(|x| x.limits.name.eq_ignore_ascii_case(&m.limits.name)) {
            Some(x) => *x = m,
            None => {
                list.push(m);
                added += 1;
            }
        }
    }
    added
}

pub fn bits_json(tools: &[Tool]) -> serde_json::Value {
    serde_json::from_str(&gcarve_core::project::tool_library_to_json(tools)).unwrap_or_default()
}

pub fn bits_from(v: &serde_json::Value) -> Vec<Tool> {
    gcarve_core::project::tool_library_from_json(&v.to_string())
}

/// The account copy arrived (None = never saved there): merge it into the local one; the merged result goes back up.
/// `who` = the account it came from.
pub fn merge_from_account(who: &str, bits: Option<&serde_json::Value>, machines: Option<&serde_json::Value>) {
    // what was changed here and not taken yet wins over the account's of the same name; not another account's changes
    let mine = Some(unsent()).filter(|u| u.who.is_empty() || u.who == who).unwrap_or_default();
    if let Some(v) = bits {
        crate::toollib::store(&merged_bits(crate::toollib::load(), bits_from(v), &mine.bits));
    }
    if let Some(v) = machines {
        store_machines(&merged_machines(self::machines(), serde_json::from_value(v.clone()).unwrap_or_default(), &mine.machines));
    }
    crate::store::save(WHO, who);
    crate::store::save(UNSENT, &serde_json::to_string(&Unsent { who: who.into(), ..mine }).unwrap_or_default());
    touched();
}

/// The two copies as one list: the same name is taken from the account's, but for the `mine` ones.
fn merged_bits(mut local: Vec<Tool>, mut theirs: Vec<Tool>, mine: &BTreeSet<String>) -> Vec<Tool> {
    theirs.retain(|t| !mine.contains(&t.name) || !local.iter().any(|l| l.name == t.name));
    crate::toollib::merge(&mut local, theirs);
    local
}

fn merged_machines(mut local: Vec<CustomMachine>, mut theirs: Vec<CustomMachine>, mine: &BTreeSet<String>) -> Vec<CustomMachine> {
    theirs.retain(|t| !mine.contains(&t.limits.name) || !local.iter().any(|l| l.limits.name == t.limits.name));
    upsert_machines(&mut local, theirs);
    local
}

/// A share someone accepted: add it to the library. Returns the status-bar message.
pub fn accept(kind: &str, name: &str, data: &serde_json::Value) -> String {
    match kind {
        "bits" => {
            let mut local = crate::toollib::load();
            let (a, u) = crate::toollib::merge(&mut local, bits_from(data));
            crate::toollib::save(&local);
            format!("“{name}”: {a} bit(s) added, {u} updated in your library")
        }
        "machines" => {
            let mut local = machines();
            let n = upsert_machines(&mut local, serde_json::from_value(data.clone()).unwrap_or_default());
            save_machines(&local);
            format!("“{name}”: {n} machine(s) added to My machines")
        }
        _ => i18n::t("Unknown share").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds changed with no connection came back as the account's old ones at the next sign-in.
    #[test]
    fn unsent_changes_of_this_device_win_over_the_accounts_copy() {
        let b = |n: &str, f: f64| Tool { name: n.into(), feed_xy: f, ..Default::default() };
        let m = |n: &str, rpm: f64| CustomMachine { limits: MachineLimits { name: n.into(), rpm_max: rpm, ..Default::default() }, post: String::new() };
        let feed = |l: &[Tool], n: &str| l.iter().find(|t| t.name == n).map(|t| t.feed_xy);
        let (local, theirs) = (vec![b("End mill", 150.0), b("Mine", 60.0)], vec![b("End mill", 100.0), b("Other computer", 80.0)]);
        let mine: BTreeSet<String> = ["End mill".to_string(), "Shop".to_string()].into();
        let kept = merged_bits(local.clone(), theirs.clone(), &mine);
        assert_eq!((kept.len(), feed(&kept, "End mill"), feed(&kept, "Other computer"), feed(&kept, "Mine")), (3, Some(150.0), Some(80.0), Some(60.0)));
        // nothing unsent: the account's copy is the newer one, as before
        assert_eq!(feed(&merged_bits(local.clone(), theirs.clone(), &BTreeSet::new()), "End mill"), Some(100.0));
        let ms = merged_machines(vec![m("Shop", 24000.0)], vec![m("Shop", 18000.0), m("Garage", 10000.0)], &mine);
        assert_eq!((ms.len(), ms.iter().find(|x| x.limits.name == "Shop").unwrap().limits.rpm_max), (2, 24000.0));
        assert_eq!(merged_machines(vec![m("Shop", 24000.0)], vec![m("Shop", 18000.0)], &BTreeSet::new())[0].limits.rpm_max, 18000.0);
        // only what was changed wins: a new computer's stock bit keeps nothing of the account's own feeds back
        let one: BTreeSet<String> = ["Mine".to_string()].into();
        assert_eq!(feed(&merged_bits(local, theirs, &one), "End mill"), Some(100.0));
    }

    #[test]
    fn machines_replace_by_name() {
        let m = |n: &str, rpm: f64| CustomMachine { limits: MachineLimits { name: n.into(), rpm_max: rpm, ..Default::default() }, post: String::new() };
        let mut list = vec![m("Shop", 18000.0)];
        assert_eq!(upsert_machines(&mut list, vec![m("shop", 24000.0), m("Garage", 10000.0)]), 1);
        assert_eq!((list.len(), list[0].limits.rpm_max), (2, 24000.0));
    }

    #[test]
    fn bits_round_trip_as_json() {
        let t = vec![Tool { name: "1/4 down".into(), diameter: 0.25, ..Default::default() }];
        assert_eq!(bits_from(&bits_json(&t))[0].name, "1/4 down");
    }
}
