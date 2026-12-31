//! The user's own bits (toollib.rs) and custom machines, kept locally and with the account
//! (/api/account/library) so every device has them, and sharing them by email (/api/shares).

#[allow(unused_imports)] // a file may only use it under one cfg
use gcarve_ui::i18n;
use gcarve_core::document::{MachineLimits, Tool};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

const MACHINES_KEY: &str = "machines.json";

/// bumped on every local library save: the app uploads when it moves (App::sync_library)
#[cfg(not(test))]
static REV: AtomicU64 = AtomicU64::new(1);
#[cfg(not(test))]
pub fn rev() -> u64 {
    REV.load(Ordering::Relaxed)
}
// (the tests run side by side: one's changed library is nothing to the other's app)
#[cfg(test)]
thread_local!(static REV: AtomicU64 = const { AtomicU64::new(1) });
#[cfg(test)]
pub fn rev() -> u64 {
    REV.with(|r| r.load(Ordering::Relaxed))
}

/// The saved library moved: it goes up to the account.
pub fn touched() {
    #[cfg(not(test))]
    REV.fetch_add(1, Ordering::Relaxed);
    #[cfg(test)]
    REV.with(|r| r.fetch_add(1, Ordering::Relaxed));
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

/// `toollib::change` for the machines
fn change_machines(f: impl FnOnce(&mut Vec<CustomMachine>)) -> bool {
    let Ok(text) = crate::store::try_load(MACHINES_KEY) else { return not_saved() };
    forget_unread("machines", text.as_deref());
    let before: Vec<CustomMachine> = text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let mut m = before.clone();
    f(&mut m);
    changed(Vec::new(), m.iter().filter(|x| !before.contains(x)).map(|x| x.limits.name.clone()).collect());
    store_machines(&m) || not_saved()
}

static NOT_SAVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// A change of the bits or machines is not in the file: App::sync_library says so. (Always false, for `return not_saved()`)
pub fn not_saved() -> bool {
    NOT_SAVED.store(true, Ordering::Relaxed);
    false
}
pub fn take_not_saved() -> bool {
    NOT_SAVED.swap(false, Ordering::Relaxed)
}

#[cfg(test)]
pub fn save_machines(m: &[CustomMachine]) {
    change_machines(|l| *l = m.to_vec());
}

/// The form's machine into the list: over the one it was made from, wherever that stands by now, or beside the others.
pub fn put_machine(list: &mut Vec<CustomMachine>, was: Option<&CustomMachine>, m: CustomMachine) {
    let at = was.and_then(|w| list.iter().position(|x| x == w).or_else(|| list.iter().position(|x| x.limits.name == w.limits.name)));
    match at {
        Some(k) => list[k] = m,
        None => _ = upsert_machines(list, vec![m]),
    }
}

/// A window that shows the list edited it: only what changed there goes into the saved one, which may have got a machine of
/// another computer since the window was opened. Returns the list as it is now.
pub fn save_machine_changes(before: &[CustomMachine], after: &[CustomMachine]) -> Vec<CustomMachine> {
    if change_machines(|l| crate::toollib::apply_changes(l, before, after, |m| &m.limits.name, true)) { machines() } else { before.to_vec() }
}

fn store_machines(m: &[CustomMachine]) -> bool {
    crate::store::keep_unreadable(MACHINES_KEY);
    let written = crate::store::try_save(MACHINES_KEY, &serde_json::to_string(m).unwrap_or_default());
    touched();
    written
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

pub fn bits_json(tools: &[Tool]) -> Value {
    serde_json::from_str(&gcarve_core::project::tool_library_to_json(tools)).unwrap_or_default()
}

pub fn bits_from(v: &Value) -> Vec<Tool> {
    gcarve_core::project::tool_library_from_json(&v.to_string())
}

/// The list this device and the account last agreed on, per kind, with the account's number for it. Against it a missing
/// bit is a deleted one, and a different one says which side changed it (review 2026-12-30: the whole list went up, and
/// what another computer had added meanwhile was gone).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Agreed {
    who: String,
    bits: Option<(i64, Value)>,
    machines: Option<(i64, Value)>,
}

const AGREED: &str = "library-agreed";
pub const NOT_WRITTEN: &str = "Your bits and machines could not be saved on this computer: is the disk full, or the settings file read-only?"; // i18n

impl Agreed {
    fn load(who: &str) -> Agreed {
        let a: Agreed = crate::store::load(AGREED).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Some(a).filter(|a| a.who == who).unwrap_or(Agreed { who: who.into(), ..Default::default() })
    }
    fn of(&mut self, kind: &str) -> &mut Option<(i64, Value)> {
        if kind == "bits" { &mut self.bits } else { &mut self.machines }
    }
}

pub const KINDS: [&str; 2] = ["bits", "machines"];

/// This device's list as it goes up
pub fn local(kind: &str) -> Value {
    if kind == "bits" { bits_json(&crate::toollib::load()) } else { serde_json::to_value(machines()).unwrap_or_default() }
}

/// a list the way this version writes it: only then does a comparison mean anything
fn as_ours(kind: &str, v: &Value) -> Value {
    if v.is_null() {
        return Value::Null; // the account holds none (and no bits at all would read as the stock ones)
    }
    if kind == "bits" { bits_json(&bits_from(v)) } else { serde_json::to_value(serde_json::from_value::<Vec<CustomMachine>>(v.clone()).unwrap_or_default()).unwrap_or_default() }
}

/// The entries of a list: bits are written {"tools": [...]}, machines as they are
fn items(v: &Value) -> &[Value] {
    v.get("tools").unwrap_or(v).as_array().map_or(&[], Vec::as_slice)
}

/// Was this device's list really read? A missing or damaged file of bits loads as the four stock bits: what it lacks was
/// not deleted by anybody. (No machines at all is a list like any other.)
fn was_read(kind: &str) -> bool {
    reads(kind, crate::store::load(key_of(kind)).as_deref())
}
fn key_of(kind: &str) -> &'static str {
    if kind == "bits" { crate::toollib::KEY } else { MACHINES_KEY }
}
fn reads(kind: &str, file: Option<&str>) -> bool {
    file.and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok()).is_some_and(|v| if kind == "bits" { !items(&v).is_empty() } else { serde_json::from_value::<Vec<CustomMachine>>(v).is_ok() })
}

/// Before a list is written over `file`, which couldn't be read (damaged): what it lacks is no deletion, so nothing counts as
/// agreed any more. App::sync_library asks for the account's list then and puts the two together. A file that was never
/// written is no such case: a new account has agreed on the stock bits, or on no machines, without one.
pub fn forget_unread(kind: &str, file: Option<&str>) {
    let Some(mut a) = crate::store::load(AGREED).and_then(|t| serde_json::from_str::<Agreed>(&t).ok()) else { return };
    let knows_more = a.of(kind).as_ref().is_some_and(|(_, l)| !items(l).is_empty() && as_ours(kind, l) != local(kind));
    if !reads(kind, file) && knows_more {
        *a.of(kind) = None;
        crate::store::save(AGREED, &serde_json::to_string(&a).unwrap_or_default());
    }
}

/// The account's list (None = never saved there) and its number (None: a server that doesn't count): this device's list
/// becomes the two merged. What the account lacks of it goes up next (App::sync_library).
/// `unbased`: the number of the last list an old GCarve sent without saying what it was made from (None: this server
/// doesn't tell). What such a list lacks was not deleted by anybody: that computer only didn't know of it.
/// False = the merged list could not be written here: then nothing was agreed on, and the next answer tries again.
#[must_use]
pub fn from_account(who: &str, kind: &str, theirs: Option<&Value>, rev: Option<i64>, unbased: Option<i64>) -> bool {
    if kind == "machines" && theirs.is_some_and(|v| !v.is_null() && serde_json::from_value::<Vec<CustomMachine>>(v.clone()).is_err()) {
        return true; // a later GCarve's, which this one can't read: left alone, and nothing is agreed on
    }
    if crate::store::try_load(key_of(kind)).is_err() {
        return false; // another program holds it: the account's list must not go over what nobody could read
    }
    let mut agreed = Agreed::load(who);
    // (an empty list of bits reads as the stock ones, too)
    let theirs = theirs.filter(|v| kind != "bits" || !items(v).is_empty()).map_or(Value::Null, |v| as_ours(kind, v));
    let read = was_read(kind);
    // the stock bits of a new computer are nobody's additions to an account that has its own
    let last = agreed.of(kind).as_ref().map(|(r, l)| (*r, as_ours(kind, l)));
    let mine = if kind == "bits" && !theirs.is_null() && !read {
        serde_json::json!({"app": "GCarve", "tools": []})
    } else if kind == "bits" && !theirs.is_null() && last.is_none() {
        // (also when a bit of one's own was added before the first sign-in)
        let stock = gcarve_core::document::default_tools();
        bits_json(&crate::toollib::load().into_iter().filter(|t| !stock.contains(t)).collect::<Vec<_>>())
    } else {
        local(kind)
    };
    let whole = last.as_ref().zip(unbased).is_some_and(|((r, _), u)| u <= *r);
    let known = last.as_ref().map(|l| &l.1).filter(|_| read && !theirs.is_null());
    // changed here before this device knew what was agreed on; not another account's changes
    let u = Some(unsent()).filter(|u| u.who.is_empty() || u.who == who).unwrap_or_default();
    let merged = merged(known, &mine, &theirs, if kind == "bits" { &u.bits } else { &u.machines }, whole);
    if merged != local(kind) {
        let written = if kind == "bits" { crate::toollib::store(&bits_from(&merged)) } else { store_machines(&serde_json::from_value::<Vec<CustomMachine>>(merged).unwrap_or_default()) };
        // (a file somebody made read-only, a full disk: "agreed" would make the old list here read as deletions)
        if !written {
            return false;
        }
    }
    // after the list itself: the other way round, a crash between the two reads as "deleted here"
    account_took(who, kind, theirs, rev)
}

/// Is there anything for the account in this device's list?
pub fn to_send(who: &str, kind: &str) -> bool {
    let agreed = Agreed::load(who);
    let last = { agreed }.of(kind).as_ref().map(|a| as_ours(kind, &a.1));
    // (a list that can't be read just now, locked or damaged, is no list of four stock bits: the next start mends it)
    if last.as_ref().is_some_and(|l| !l.is_null()) && !was_read(kind) {
        return false;
    }
    last.is_none_or(|l| l != local(kind))
}

/// The account holds `list` and counts it as `rev`. False = that could not be written down here.
pub fn account_took(who: &str, kind: &str, list: Value, rev: Option<i64>) -> bool {
    let mut agreed = Agreed::load(who);
    let same = local(kind) == list;
    *agreed.of(kind) = rev.map(|r| (r, list));
    if !crate::store::try_save(AGREED, &serde_json::to_string(&agreed).unwrap_or_default()) {
        return false;
    }
    // what still differs is known from the agreed list from now on; without one the names stay noted until it is up
    if same || rev.is_some() {
        sent(who, kind);
    }
    true
}

/// The number this device's next upload is made from
pub fn base(who: &str, kind: &str) -> Option<i64> {
    Agreed::load(who).of(kind).as_ref().map(|a| a.0)
}

/// nothing of this kind waits here any more
fn sent(who: &str, kind: &str) {
    let mut u = Some(unsent()).filter(|u| u.who.is_empty() || u.who == who).unwrap_or_default();
    u.who = who.into();
    if kind == "bits" { u.bits.clear() } else { u.machines.clear() }
    crate::store::save(WHO, who);
    crate::store::save(UNSENT, &serde_json::to_string(&u).unwrap_or_default());
}

/// Three lists as one, matched by name: a change or a deletion on one side counts, an edit beats a deletion, and where both
/// sides edited the same one this device's stays (the server keeps the lists before). The account's order first, so two
/// devices with the same bits write the same list.
/// `agreed` = None: nothing is known to be deleted, on either side. `whole`: what the account's list lacks was deleted there.
fn merged(agreed: Option<&Value>, mine: &Value, theirs: &Value, unsent: &BTreeSet<String>, whole: bool) -> Value {
    let shape = mine;
    type Key = (String, usize);
    // two bits may have the same name: the first is the first
    let keyed = |v: &Value| {
        let mut out: Vec<(Key, String, Value)> = Vec::new();
        for x in items(v) {
            let name = x.get("name").or_else(|| x.get("limits").and_then(|l| l.get("name"))).and_then(Value::as_str).unwrap_or_default().to_string();
            let key = if x.get("limits").is_some() { name.to_lowercase() } else { name.clone() };
            let n = out.iter().filter(|(k, _, _)| k.0 == key).count();
            out.push(((key, n), name, x.clone()));
        }
        out
    };
    let (mine, theirs) = (keyed(mine), keyed(theirs));
    let agreed = keyed(agreed.unwrap_or(&Value::Null));
    let find = |l: &[(Key, String, Value)], k: &Key| l.iter().find(|x| x.0 == *k).map(|x| x.2.clone());
    let mut out = Vec::new();
    for (k, name, t) in &theirs {
        match (find(&mine, k), find(&agreed, k)) {
            (Some(m), Some(a)) => out.push(if m == a { t.clone() } else { m }),
            (Some(m), None) => out.push(if unsent.contains(name) { m } else { t.clone() }),
            (None, Some(a)) if a == *t => {} // deleted here
            (None, _) => out.push(t.clone()),
        }
    }
    for (k, _, m) in &mine {
        if find(&theirs, k).is_none() && (!whole || find(&agreed, k).as_ref() != Some(m)) {
            out.push(m.clone()); // new here, or edited here and deleted there
        }
    }
    let mut whole = shape.clone();
    match whole.get_mut("tools") {
        Some(t) => *t = Value::Array(out),
        None => whole = Value::Array(out),
    }
    whole
}

/// A share someone accepted: add it to the library. Returns the status-bar message.
/// Err = it is not in the file: the share has to stay on the account's list.
pub fn accept(kind: &str, name: &str, data: &Value) -> Result<String, String> {
    match kind {
        "bits" => {
            let (mut a, mut u) = (0, 0);
            if !crate::toollib::change(|l| (a, u) = crate::toollib::merge(l, bits_from(data))) {
                return Err(i18n::t(NOT_WRITTEN).into());
            }
            Ok(format!("“{name}”: {a} bit(s) added, {u} updated in your library"))
        }
        "machines" => {
            let mut n = 0;
            if !change_machines(|l| n = upsert_machines(l, serde_json::from_value(data.clone()).unwrap_or_default())) {
                return Err(i18n::t(NOT_WRITTEN).into());
            }
            Ok(format!("“{name}”: {n} machine(s) added to My machines"))
        }
        _ => Ok(i18n::t("Unknown share").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(l: &[(&str, f64)]) -> Value {
        bits_json(&l.iter().map(|(n, f)| Tool { name: (*n).into(), feed_xy: *f, ..Default::default() }).collect::<Vec<_>>())
    }
    fn read(v: &Value) -> Vec<(String, f64)> {
        bits_from(v).iter().map(|t| (t.name.clone(), t.feed_xy)).collect()
    }
    fn is(v: &Value, want: &[(&str, f64)]) {
        assert_eq!(read(v), want.iter().map(|(n, f)| (n.to_string(), *f)).collect::<Vec<_>>());
    }

    /// Two computers, one account: each kept its own list and sent the whole of it (L2 of the review of 2026-12-30).
    #[test]
    fn what_two_computers_changed_since_they_agreed_is_kept() {
        let none = BTreeSet::new();
        let agreed = bits(&[("A", 10.0), ("B", 20.0), ("C", 30.0), ("D", 40.0)]);
        // the other one added E, edited B, deleted D; this one added F, edited C, deleted A
        let theirs = bits(&[("A", 10.0), ("B", 21.0), ("C", 30.0), ("E", 50.0)]);
        let mine = bits(&[("B", 20.0), ("C", 31.0), ("D", 40.0), ("F", 60.0)]);
        let both = merged(Some(&agreed), &mine, &theirs, &none, true);
        is(&both, &[("B", 21.0), ("C", 31.0), ("E", 50.0), ("F", 60.0)]);
        // the other computer gets it, and nothing goes to and fro after that
        assert_eq!(merged(Some(&theirs), &theirs, &both, &none, true), both);
        assert_eq!(merged(Some(&both), &both, &both, &none, true), both);
        // an edit beats a deletion, on either side; both edited: this device's
        is(&merged(Some(&agreed), &bits(&[("A", 11.0), ("B", 20.0), ("C", 30.0), ("D", 41.0)]), &bits(&[("B", 22.0), ("C", 30.0), ("D", 42.0)]), &none, true), &[("B", 22.0), ("C", 30.0), ("D", 41.0), ("A", 11.0)]);
        is(&merged(Some(&agreed), &bits(&[("B", 20.0)]), &bits(&[("A", 12.0), ("B", 20.0), ("C", 30.0), ("D", 40.0)]), &none, true), &[("A", 12.0), ("B", 20.0)]);
        // two bits of one name stay two
        let twins = bits(&[("A", 1.0), ("A", 2.0)]);
        assert_eq!(merged(Some(&twins), &twins, &twins, &none, true), twins);
    }

    /// Three computers and an old GCarve on one account, 200 bits, random edits in random order (150 of them; a thousand
    /// with GCARVE_SYNC_SEED), answers lost on the way, programs started again: in the end all have the same list, nothing
    /// is missing that nobody deleted, nothing is back that was only deleted, and without an old GCarve hardly a bit has
    /// other numbers than its last edit (two computers changed it at the same time).
    #[test]
    #[allow(clippy::needless_range_loop)] // (`d` is the computer)
    fn a_thousand_edits_on_three_computers_lose_nothing() {
        use std::collections::{BTreeMap, HashMap};
        const WHO: &str = "a@example.com";
        struct Rng(u64);
        impl Rng {
            fn n(&mut self, k: usize) -> usize {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                (self.0 >> 20) as usize % k
            }
        }
        /// the server's rules
        struct Server {
            list: Value,
            rev: i64,
            unbased: i64,
        }
        impl Server {
            fn put(&mut self, list: &Value, base: Option<i64>) -> Result<i64, ()> {
                if *list == self.list {
                    return Ok(self.rev);
                }
                if base.is_some_and(|b| b != self.rev) {
                    return Err(());
                }
                (self.list, self.rev) = (list.clone(), self.rev + 1);
                if base.is_none() {
                    self.unbased = self.rev;
                }
                Ok(self.rev)
            }
        }
        // GCARVE_SYNC_SEED=7: another random order, and the whole thousand
        let long = std::env::var("GCARVE_SYNC_SEED").ok().and_then(|n| n.parse::<u64>().ok());
        for seed in [long.unwrap_or(1)] {
            for with_old in [false, true] {
                let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
                let tool = |n: &str, f: usize| Tool { name: n.into(), diameter: 0.25, feed_xy: 10.0 + f as f64, ..Default::default() };
                let start: Vec<Tool> = (0..200).map(|i| tool(&format!("Bit {i}"), i)).collect();
                let mut srv = Server { list: bits_json(&start), rev: 0, unbased: 0 };
                let mut disk: Vec<HashMap<String, String>> = vec![HashMap::new(); 3];
                // what people did last
                let mut said: BTreeMap<String, f64> = start.iter().map(|t| (t.name.clone(), t.feed_xy)).collect();
                let mut gone: BTreeSet<String> = BTreeSet::new();
                let sync = |srv: &mut Server, disk: &mut HashMap<String, String>, r: &mut Rng, cut: bool, start: bool| {
                    crate::store::swap_memory(std::mem::take(disk));
                    if start {
                        assert!(from_account(WHO, "bits", Some(&srv.list), Some(srv.rev), Some(srv.unbased)));
                    }
                    let mut settled = false;
                    for _ in 0..6 {
                        if !to_send(WHO, "bits") {
                            settled = true;
                            break;
                        }
                        let list = local("bits");
                        let lost = cut && r.n(3) == 0;
                        match srv.put(&list, base(WHO, "bits")) {
                            _ if lost => break, // it arrived or not, this computer never hears
                            Ok(rev) => assert!(account_took(WHO, "bits", list, Some(rev))),
                            Err(()) => assert!(from_account(WHO, "bits", Some(&srv.list), Some(srv.rev), Some(srv.unbased))),
                        }
                    }
                    *disk = crate::store::swap_memory(HashMap::new());
                    settled
                };
                for d in 0..3 {
                    assert!(sync(&mut srv, &mut disk[d], &mut r, false, true));
                }
                assert_eq!(items(&srv.list).len(), 200, "a new computer's stock bits are nobody's");
                let mut old = bits_from(&srv.list); // an old GCarve that has been open all day
                for step in 0..if long.is_some() { 1000 } else { 150 } {
                    let d = r.n(3);
                    crate::store::swap_memory(std::mem::take(&mut disk[d]));
                    let mut l = crate::toollib::load();
                    let at = r.n(l.len());
                    let name = l[at].name.clone();
                    match r.n(10) {
                        0..=5 => {
                            l[at].feed_xy = 1000.0 + step as f64;
                            said.insert(name.clone(), l[at].feed_xy);
                            gone.remove(&name);
                        }
                        6..=7 => {
                            let n = format!("New {step}");
                            l.push(tool(&n, step));
                            said.insert(n.clone(), 10.0 + step as f64);
                        }
                        8 if l.len() > 20 => {
                            l.remove(at);
                            gone.insert(name.clone());
                        }
                        _ => {
                            let n = format!("Renamed {step}");
                            l[at].name = n.clone();
                            said.insert(n.clone(), l[at].feed_xy);
                            gone.insert(name.clone());
                        }
                    };
                    crate::toollib::save(&l);
                    disk[d] = crate::store::swap_memory(HashMap::new());
                    if r.n(3) > 0 {
                        let restart = r.n(4) == 0;
                        sync(&mut srv, &mut disk[d], &mut r, true, restart);
                    }
                    // an old GCarve (up to 0.1.94) adds a bit and sends its list, whatever others did meanwhile. It is
                    // started again now and then, and takes the account's
                    if with_old && step % 25 == 24 {
                        if r.n(3) == 0 {
                            old = bits_from(&srv.list);
                        }
                        let n = format!("Old {step}");
                        old.push(tool(&n, step));
                        said.insert(n, 10.0 + step as f64);
                        srv.put(&bits_json(&old), None).unwrap();
                    }
                }
                for _ in 0..4 {
                    for d in 0..3 {
                        assert!(sync(&mut srv, &mut disk[d], &mut r, false, true), "it never comes to rest");
                    }
                }
                let last: BTreeMap<String, f64> = bits_from(&srv.list).iter().map(|t| (t.name.clone(), t.feed_xy)).collect();
                for disk in &disk {
                    crate::store::swap_memory(disk.clone());
                    assert_eq!(local("bits"), srv.list, "seed {seed}: all have the same list, in the same order");
                }
                let missing: Vec<_> = said.keys().filter(|n| !gone.contains(*n) && !last.contains_key(*n)).collect();
                assert!(missing.is_empty(), "seed {seed}, old {with_old}: gone though nobody deleted them: {missing:?}");
                // (an old one brings back what it still has. And a new bit whose upload arrived without this computer hearing
                // of it can be deleted elsewhere before it asks again: then it looks new here, and stays)
                let back: Vec<_> = gone.iter().filter(|n| last.contains_key(*n) && said[*n] < 1000.0).collect();
                assert!(with_old || back.len() <= 2, "seed {seed}, old {with_old}: back though only deleted: {back:?}");
                let wrong: Vec<_> = last.iter().filter(|(n, f)| said.get(*n).is_some_and(|s| s != *f)).collect();
                assert!(with_old || wrong.len() <= 10, "{wrong:?}");
                println!("seed {seed} old {with_old}: {} bits, {} deleted, {} where another computer's edit stayed", last.len(), gone.len(), wrong.len());
            }
        }
    }

    /// A damaged or lost list, here or there, is nobody who deleted every bit (it loads as the four stock bits).
    #[test]
    fn a_damaged_list_deletes_nothing() {
        crate::store::in_memory();
        let all = [("A", 10.0), ("B", 20.0), ("C", 30.0)];
        let have = |want: &[(&str, f64)]| {
            let l = read(&local("bits"));
            want.iter().all(|(n, f)| l.contains(&(n.to_string(), *f)))
        };
        for bad in ["", "{\"tools\": [{\"name\": \"A\",]}", "{\"tools\": []}"] {
            assert!(account_took("a@example.com", "bits", bits(&all), Some(3)));
            crate::store::save(crate::toollib::KEY, bad);
            assert!(from_account("a@example.com", "bits", Some(&bits(&all)), Some(3), Some(0)));
            assert!(have(&all), "{bad:?}: {:?}", read(&local("bits")));
        }
        for bad in [None, Some(serde_json::json!({"tools": []})), Some(serde_json::json!([]))] {
            crate::toollib::store(&bits_from(&bits(&all)));
            assert!(account_took("a@example.com", "bits", bits(&all), Some(3)));
            assert!(from_account("a@example.com", "bits", bad.as_ref(), Some(4), Some(0)));
            assert!(have(&all) && to_send("a@example.com", "bits") && base("a@example.com", "bits") == Some(4), "{bad:?}");
        }
        // and what really was deleted here goes
        crate::toollib::store(&bits_from(&bits(&all[..2])));
        assert!(account_took("a@example.com", "bits", bits(&all), Some(5)));
        assert!(from_account("a@example.com", "bits", Some(&bits(&all)), Some(5), Some(0)));
        is(&local("bits"), &all[..2]);
        // another account's agreed list says nothing about this one's
        assert!(from_account("b@example.com", "bits", Some(&bits(&all)), Some(1), Some(0)));
        is(&local("bits"), &all);
    }

    /// What an old GCarve's list lacks was not deleted by anybody; and with a server that doesn't tell, neither.
    #[test]
    fn a_list_sent_without_a_number_deletes_nothing() {
        let all = [("A", 1.0), ("B", 2.0), ("E", 5.0)];
        for (unbased, stays) in [(Some(9), true), (None, true), (Some(8), false), (Some(0), false)] {
            crate::store::in_memory();
            crate::toollib::store(&bits_from(&bits(&all)));
            assert!(account_took("a@example.com", "bits", bits(&all), Some(8)));
            assert!(from_account("a@example.com", "bits", Some(&bits(&[("A", 1.0), ("B", 9.0)])), Some(9), unbased));
            assert_eq!(read(&local("bits")).iter().any(|t| t.0 == "E"), stays, "{unbased:?}");
            assert_eq!(to_send("a@example.com", "bits"), stays);
        }
    }

    /// The list could not be written here (full disk, read-only file): the old one would have gone up as an answer to the new.
    #[test]
    fn a_list_that_could_not_be_written_deletes_nothing() {
        crate::store::in_memory();
        crate::toollib::store(&bits_from(&bits(&[("A", 1.0), ("B", 2.0)])));
        assert!(account_took("a@example.com", "bits", bits(&[("A", 1.0), ("B", 2.0)]), Some(7)));
        let theirs = bits(&[("A", 1.0), ("B", 9.0), ("E", 5.0)]);
        crate::store::refuse_in_memory(&[crate::toollib::KEY]);
        assert!(!from_account("a@example.com", "bits", Some(&theirs), Some(8), Some(0)));
        assert!(!to_send("a@example.com", "bits") && base("a@example.com", "bits") == Some(7));
        crate::store::refuse_in_memory(&[AGREED]);
        assert!(!from_account("a@example.com", "bits", Some(&theirs), Some(8), Some(0)));
        assert_eq!(base("a@example.com", "bits"), Some(7), "what goes up now is refused as outdated");
        crate::store::refuse_in_memory(&[]);
        assert!(from_account("a@example.com", "bits", Some(&theirs), Some(8), Some(0)) && !to_send("a@example.com", "bits"));
        is(&local("bits"), &[("A", 1.0), ("B", 9.0), ("E", 5.0)]);
    }

    /// The file is locked or damaged while GCarve runs: the four stock bits went up in its place, and everybody lost the rest.
    #[test]
    fn a_list_that_cannot_be_read_is_not_sent() {
        for bad in ["", "{\"tools\": [{\"name\""] {
            crate::store::in_memory();
            crate::toollib::store(&bits_from(&bits(&[("A", 1.0), ("B", 2.0)])));
            assert!(account_took("a@example.com", "bits", bits(&[("A", 1.0), ("B", 2.0)]), Some(7)));
            crate::store::save(crate::toollib::KEY, bad);
            assert!(!to_send("a@example.com", "bits"), "{bad:?}");
            assert!(from_account("a@example.com", "bits", Some(&bits(&[("A", 1.0), ("B", 2.0)])), Some(7), Some(0)));
            is(&local("bits"), &[("A", 1.0), ("B", 2.0)]);
        }
        crate::store::in_memory();
        save_machines(&[]);
        crate::store::save(MACHINES_KEY, "[{\"limits\": 5}]");
        assert!(!was_read("machines"));
    }

    /// … and the next edit writes it anew: five bits, where the account had eighty and nobody deleted one.
    #[test]
    fn an_edit_after_a_failed_read_deletes_nothing_elsewhere() {
        crate::store::in_memory();
        let all = bits(&[("A", 1.0), ("B", 2.0), ("C", 3.0)]);
        crate::toollib::store(&bits_from(&all));
        assert!(account_took("a@example.com", "bits", all.clone(), Some(7)));
        crate::store::save(crate::toollib::KEY, "{\"tools\": [{\"name\"");
        crate::toollib::save_changes(&bits_from(&all), &bits_from(&bits(&[("A", 1.0), ("B", 22.0), ("C", 3.0)])));
        assert!(base("a@example.com", "bits").is_none(), "nothing goes up on what was agreed before");
        assert!(from_account("a@example.com", "bits", Some(&all), Some(7), Some(0)));
        is(&local("bits"), &[("A", 1.0), ("B", 22.0), ("C", 3.0)]);
        // the account has exactly one's own bits: the stock ones beside them stay here no longer, and don't go up
        crate::store::in_memory();
        let mut l = crate::toollib::load();
        l.extend(bits_from(&bits(&[("A", 1.0)])));
        crate::toollib::store(&l);
        assert!(from_account("a@example.com", "bits", Some(&bits(&[("A", 1.0)])), Some(3), Some(0)) && !to_send("a@example.com", "bits"));
        is(&local("bits"), &[("A", 1.0)]);
        // machines of a later version
        let m = CustomMachine { limits: MachineLimits { name: "Shop".into(), ..Default::default() }, post: String::new() };
        save_machines(std::slice::from_ref(&m));
        assert!(account_took("a@example.com", "machines", serde_json::to_value([&m]).unwrap(), Some(5)));
        assert!(from_account("a@example.com", "machines", Some(&serde_json::json!([{"limits": 5}])), Some(6), Some(0)));
        assert!(machines() == [m] && base("a@example.com", "machines") == Some(5));
    }

    /// No file yet (a new account has the stock bits and no machines): the first edit goes up at once, a deletion is one.
    #[test]
    fn the_first_edit_of_a_new_account_goes_up() {
        const WHO: &str = "a@example.com";
        crate::store::in_memory();
        assert!(from_account(WHO, "bits", None, Some(0), Some(0)));
        assert!(account_took(WHO, "bits", local("bits"), Some(1))); // the stock bits are up
        let was = crate::toollib::load();
        assert!(crate::toollib::save_changes(&was, &was[1..]));
        assert!(to_send(WHO, "bits") && base(WHO, "bits") == Some(1));
        assert!(from_account(WHO, "machines", None, Some(0), Some(0)));
        save_machines(&[CustomMachine { limits: MachineLimits { name: "Shop".into(), ..Default::default() }, post: String::new() }]);
        assert!(to_send(WHO, "machines") && base(WHO, "machines") == Some(0));
    }

    #[test]
    fn a_shared_machine_that_cannot_be_saved_is_not_taken() {
        crate::store::in_memory();
        let m = serde_json::json!([{"limits": {"name": "Shop"}, "post": ""}]);
        crate::store::refuse_in_memory(&[MACHINES_KEY]);
        assert!(accept("machines", "Shop", &m).is_err());
        crate::store::refuse_in_memory(&[]);
        assert!(accept("machines", "Shop", &m).is_ok() && machines().len() == 1);
    }

    /// Another program holds the file for a moment: the change went into four stock bits, and those over eighty.
    #[test]
    fn a_held_file_is_not_written_over() {
        crate::store::in_memory();
        let all = bits(&[("A", 1.0), ("B", 2.0), ("C", 3.0)]);
        crate::toollib::store(&bits_from(&all));
        assert!(account_took("a@example.com", "bits", all.clone(), Some(7)));
        let edited = bits_from(&bits(&[("A", 1.0), ("B", 22.0), ("C", 3.0)]));
        crate::store::hold_in_memory(crate::toollib::KEY, 1);
        assert!(!crate::toollib::save_changes(&bits_from(&all), &edited) && take_not_saved());
        is(&local("bits"), &[("A", 1.0), ("B", 2.0), ("C", 3.0)]);
        crate::store::hold_in_memory(crate::toollib::KEY, 1);
        assert!(!from_account("a@example.com", "bits", Some(&bits(&[("Z", 1.0)])), Some(8), Some(0)));
        assert!(crate::toollib::save_changes(&bits_from(&all), &edited) && base("a@example.com", "bits") == Some(7));
        is(&local("bits"), &[("A", 1.0), ("B", 22.0), ("C", 3.0)]);
    }

    /// Two of one name: the one that was edited or deleted, not the first.
    #[test]
    fn twins_are_told_apart() {
        crate::store::in_memory();
        let m = |n: &str, f: f64| CustomMachine { limits: MachineLimits { name: n.into(), feed_xy: f, ..Default::default() }, post: String::new() };
        let l = vec![m("My machine", 1.0), m("My machine", 2.0), m("Shop", 3.0)];
        save_machines(&l);
        let after = [m("My machine", 1.0), m("My machine", 20.0), m("Shop", 3.0)];
        assert_eq!(save_machine_changes(&l, &after), after);
        let l = machines();
        assert_eq!(save_machine_changes(&l, &[l[0].clone(), l[2].clone()]), [m("My machine", 1.0), m("Shop", 3.0)]);
        // the form of one while another came in and one before it was deleted
        let mut list = vec![m("Garage", 9.0), m("Shop", 3.0)];
        put_machine(&mut list, Some(&m("Shop", 3.0)), m("Shop 2", 4.0));
        assert_eq!(list, [m("Garage", 9.0), m("Shop 2", 4.0)]);
        put_machine(&mut list, Some(&m("Gone", 3.0)), m("Gone", 5.0));
        assert_eq!(list.len(), 3);
    }

    /// A new computer brings its stock bits to an account that has none; and the last machine can be deleted.
    #[test]
    fn stock_bits_and_the_last_machine() {
        crate::store::in_memory();
        assert!(from_account("a@example.com", "bits", Some(&bits(&[("A", 1.0)])), Some(3), Some(0)));
        is(&local("bits"), &[("A", 1.0)]);
        crate::store::in_memory();
        let mut own = crate::toollib::load(); // the stock ones, and one of one's own before the first sign-in
        own.push(Tool { name: "Own".into(), diameter: 0.25, ..Default::default() });
        crate::toollib::save(&own);
        assert!(from_account("a@example.com", "bits", Some(&bits(&[("A", 1.0)])), Some(3), Some(0)));
        assert_eq!(read(&local("bits")).into_iter().map(|t| t.0).collect::<Vec<_>>(), ["A", "Own"]);
        crate::store::in_memory();
        assert!(from_account("a@example.com", "bits", None, Some(0), Some(0)));
        assert!(items(&local("bits")).len() == 4 && to_send("a@example.com", "bits"));
        let m = CustomMachine { limits: MachineLimits { name: "Shop".into(), ..Default::default() }, post: String::new() };
        save_machines(std::slice::from_ref(&m));
        assert!(account_took("a@example.com", "machines", serde_json::to_value([&m]).unwrap(), Some(5)));
        assert!(from_account("a@example.com", "machines", Some(&serde_json::json!([])), Some(6), Some(0)));
        assert!(machines().is_empty() && !to_send("a@example.com", "machines"));
    }

    /// Job Setup stays open while another computer's machine comes in: saving there took it away again, from everybody.
    #[test]
    fn a_machine_that_arrives_while_job_setup_is_open_is_kept() {
        crate::store::in_memory();
        let m = |n: &str, f: f64| CustomMachine { limits: MachineLimits { name: n.into(), feed_xy: f, ..Default::default() }, post: String::new() };
        let shown = vec![m("Shop", 100.0), m("Old one", 1.0)];
        save_machines(&shown);
        assert!(from_account("a@example.com", "machines", Some(&serde_json::to_value([m("Garage", 50.0)]).unwrap()), Some(5), Some(0)));
        let list = save_machine_changes(&shown, &[m("Shop 2", 120.0), m("Old one", 1.0)]); // renamed and edited
        assert_eq!(list, machines());
        assert_eq!(save_machine_changes(&list, &list.iter().filter(|x| x.limits.name != "Old one").cloned().collect::<Vec<_>>()), [m("Garage", 50.0), m("Shop 2", 120.0)]);
    }

    /// Feeds changed with no connection came back as the account's old ones at the next sign-in. (No agreed list yet: a
    /// device that signs in for the first time, or the first start after the update.)
    #[test]
    fn unsent_changes_of_this_device_win_over_the_accounts_copy() {
        let (local, theirs) = (bits(&[("End mill", 150.0), ("Mine", 60.0)]), bits(&[("End mill", 100.0), ("Other computer", 80.0)]));
        let names = |l: &[&str]| -> BTreeSet<String> { l.iter().map(|s| s.to_string()).collect() };
        is(&merged(None, &local, &theirs, &names(&["End mill"]), true), &[("End mill", 150.0), ("Other computer", 80.0), ("Mine", 60.0)]);
        // nothing unsent: the account's copy is the newer one; a new computer's stock bit keeps nothing of its own feeds back
        is(&merged(None, &local, &theirs, &names(&["Mine"]), true), &[("End mill", 100.0), ("Other computer", 80.0), ("Mine", 60.0)]);
        let m = |l: &[(&str, f64)]| serde_json::to_value(l.iter().map(|(n, rpm)| CustomMachine { limits: MachineLimits { name: (*n).into(), rpm_max: *rpm, ..Default::default() }, post: String::new() }).collect::<Vec<_>>()).unwrap();
        assert_eq!(merged(None, &m(&[("Shop", 24000.0)]), &m(&[("shop", 18000.0), ("Garage", 10000.0)]), &names(&["shop"]), true), m(&[("Shop", 24000.0), ("Garage", 10000.0)]));
        assert_eq!(merged(None, &m(&[("Shop", 24000.0)]), &m(&[("Shop", 18000.0)]), &names(&[]), true), m(&[("Shop", 18000.0)]));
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

    /// Against the real server (`docker run -p 18090:8090 -e GCARVE_ORIGIN=http://localhost:18090 gcarve-api:dev`, one invite in
    /// GCARVE_TEST_INVITE6): two computers and an old GCarve on one account.
    #[test]
    #[ignore]
    fn two_computers_and_an_old_one_on_the_real_server() {
        use gcarve_ui::cloud::{Cloud, LibraryList, Reply};
        use std::collections::HashMap;
        let Ok(invite) = std::env::var("GCARVE_TEST_INVITE6") else { return };
        crate::ui_e2e::sandbox();
        crate::store::in_memory();
        let ctx = eframe::egui::Context::default();
        let who = "library@example.com";
        let events = |c: &mut Cloud, want: &dyn Fn(&[Reply]) -> bool| -> Vec<Reply> {
            let mut all = Vec::new();
            for _ in 0..400 {
                all.extend(c.poll(&ctx));
                if want(&all) && c.busy == 0 {
                    return all;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            panic!("no answer: {}", c.error);
        };
        let base_url = std::env::var("GCARVE_TEST_URL").unwrap_or("http://localhost:18090".into());
        let mut c = Cloud::new();
        c.base = base_url;
        c.register(&ctx, who, "correct-horse-battery", &invite);
        for _ in 0..400 {
            c.poll(&ctx);
            if c.signed_in() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(c.signed_in(), "{}", c.error);
        events(&mut c, &|_| true);
        // one connection, two computers' settings
        let mut disk = [HashMap::new(), HashMap::new()];
        let get = |c: &mut Cloud| -> LibraryList {
            c.fetch_library(&ctx);
            let ev = events(c, &|e| e.iter().any(|r| matches!(r, Reply::Library { .. })));
            ev.into_iter().find_map(|r| if let Reply::Library { kinds, .. } = r { Some(kinds[0].clone()) } else { None }).unwrap()
        };
        let take = |l: &LibraryList| assert!(from_account(who, "bits", l.list.as_ref(), l.rev, l.unbased));
        // what App::sync_library does; true = taken at the first try
        let send = |c: &mut Cloud| -> bool {
            for n in 0..6 {
                if !to_send(who, "bits") {
                    return n < 2;
                }
                c.push_library(&ctx, "bits", local("bits"), base(who, "bits"));
                let ev = events(c, &|e| e.iter().any(|r| matches!(r, Reply::LibrarySaved { .. } | Reply::LibraryStale { .. })));
                for r in ev {
                    match r {
                        Reply::LibrarySaved { list, rev, .. } => assert!(rev.is_some() && account_took(who, "bits", list, rev)),
                        Reply::LibraryStale { l, .. } => take(&l),
                        _ => {}
                    }
                }
            }
            panic!("never taken")
        };
        let on = |disk: &mut [HashMap<String, String>; 2], i: usize| crate::store::swap_memory(std::mem::take(&mut disk[i]));
        let off = |disk: &mut [HashMap<String, String>; 2], i: usize| disk[i] = crate::store::swap_memory(HashMap::new());
        let edit = |f: &dyn Fn(&mut Vec<Tool>)| {
            let mut l = crate::toollib::load();
            f(&mut l);
            crate::toollib::save(&l);
        };
        let tool = |n: &str, f: f64| Tool { name: n.into(), diameter: 0.25, feed_xy: f, ..Default::default() };
        let l = get(&mut c);
        assert!(l.list.is_none() && l.rev == Some(0) && l.unbased == Some(0), "{l:?}");
        on(&mut disk, 0);
        crate::toollib::store(&[tool("A", 1.0), tool("B", 2.0), tool("C", 3.0)]);
        take(&l);
        assert!(send(&mut c));
        off(&mut disk, 0);
        on(&mut disk, 1);
        take(&get(&mut c));
        is(&local("bits"), &[("A", 1.0), ("B", 2.0), ("C", 3.0)]);
        // 1 deletes A, edits B, adds E; 0 meanwhile edits A, deletes C, adds F
        edit(&|l| {
            l.remove(0);
            l[0].feed_xy = 22.0;
            l.push(tool("E", 5.0));
        });
        assert!(send(&mut c));
        off(&mut disk, 1);
        on(&mut disk, 0);
        edit(&|l| {
            l[0].feed_xy = 11.0;
            l.remove(2);
            l.push(tool("F", 6.0));
        });
        send(&mut c);
        is(&local("bits"), &[("B", 22.0), ("E", 5.0), ("A", 11.0), ("F", 6.0)]);
        off(&mut disk, 0);
        on(&mut disk, 1);
        take(&get(&mut c));
        assert!(!to_send(who, "bits"));
        is(&local("bits"), &[("B", 22.0), ("E", 5.0), ("A", 11.0), ("F", 6.0)]);
        // the answer never arrives: the same list again is taken, and nothing is doubled
        edit(&|l| l.push(tool("G", 7.0)));
        c.push_library(&ctx, "bits", local("bits"), base(who, "bits"));
        events(&mut c, &|e| e.iter().any(|r| matches!(r, Reply::LibrarySaved { .. })));
        send(&mut c);
        assert_eq!(read(&local("bits")).len(), 5);
        // an old GCarve sends the list it had this morning, with one bit more
        c.push_library(&ctx, "bits", bits(&[("A", 11.0), ("B", 22.0), ("Old", 9.0)]), None);
        events(&mut c, &|e| e.iter().any(|r| matches!(r, Reply::LibrarySaved { .. })));
        let l = get(&mut c);
        assert_eq!(l.unbased, l.rev);
        take(&l);
        send(&mut c);
        let names = |v: &Value| read(v).into_iter().map(|t| t.0).collect::<BTreeSet<_>>();
        assert_eq!(names(&local("bits")), ["A", "B", "E", "F", "G", "Old"].map(String::from).into());
        off(&mut disk, 1);
        on(&mut disk, 0);
        take(&get(&mut c));
        send(&mut c);
        assert_eq!(names(&local("bits")), ["A", "B", "E", "F", "G", "Old"].map(String::from).into());
        // and after that a deletion is one again
        edit(&|l| l.retain(|t| t.name != "Old"));
        assert!(send(&mut c));
        off(&mut disk, 0);
        on(&mut disk, 1);
        take(&get(&mut c));
        assert!(!names(&local("bits")).contains("Old") && !to_send(who, "bits"));
    }
}
