// "But let your communication be, Yea, yea; Nay, nay: for whatsoever is more than these cometh of evil." Matthew 5:37 (KJV)
//! Command lines of the GWorkshop desktop apps (app standard §12): `<app> <verb> [files] [--flags] [--json]`, one
//! binary with the window. Shared so GCarve, GBurn and GSketch read arguments, print answers and end with the same exit
//! codes. The app owns its verbs; this only parses, prints and says `--help`. Never asks anything: scripts run it.

/// it worked
pub const OK: i32 = 0;
/// it was tried and failed (a file that won't open, a folder that can't be written)
pub const FAILED: i32 = 1;
/// the command line itself is wrong (unknown verb or flag, missing file)
pub const USAGE: i32 = 2;
/// refused on purpose (safety findings without `--anyway`)
pub const REFUSED: i32 = 3;

/// One command of the app: name, what follows it, one line on what it does.
pub struct Verb {
    pub name: &'static str,
    pub args: &'static str,
    pub about: &'static str,
}

/// The parsed command line: the verb, its plain arguments and its `--flags` (`--key value` / `--key=value` for the
/// flags the app lists as taking a value).
#[derive(Debug, Default)]
pub struct Args {
    pub verb: String,
    pub pos: Vec<String>,
    flags: Vec<(String, Option<String>)>,
}

impl Args {
    /// `None` when the first argument isn't one of `verbs` (or --help / --version): the window starts as usual, so
    /// `gcarve drawing.svg` and a double-clicked file keep opening it. `valued` = flags that take a value.
    pub fn parse(args: impl IntoIterator<Item = String>, verbs: &[Verb], valued: &[&str]) -> Option<Args> {
        let mut it = args.into_iter().peekable();
        let first = it.next()?;
        let verb = match first.as_str() {
            "--help" | "-h" | "help" => "help".to_string(),
            "--version" | "-V" | "version" => "version".to_string(),
            v if verbs.iter().any(|x| x.name == v) => v.to_string(),
            _ => return None,
        };
        let mut a = Args { verb, ..Default::default() };
        while let Some(s) = it.next() {
            if let Some(f) = s.strip_prefix("--") {
                let (k, v) = match f.split_once('=') {
                    Some((k, v)) => (k.to_string(), Some(v.to_string())),
                    None if valued.contains(&f) => (f.to_string(), it.next()),
                    None => (f.to_string(), None),
                };
                a.flags.push((k, v));
            } else if s == "-h" {
                a.flags.push(("help".into(), None));
            } else {
                a.pos.push(s);
            }
        }
        Some(a)
    }
    pub fn flag(&self, k: &str) -> bool {
        self.flags.iter().any(|(n, _)| n == k)
    }
    pub fn value(&self, k: &str) -> Option<&str> {
        self.flags.iter().rev().find(|(n, _)| n == k).and_then(|(_, v)| v.as_deref())
    }
    pub fn json(&self) -> bool {
        self.flag("json")
    }
    /// flags not in `known` (a typo should stop the run, not be ignored)
    pub fn unknown(&self, known: &[&str]) -> Option<String> {
        self.flags.iter().map(|(n, _)| n).find(|n| !known.contains(&n.as_str()) && *n != "json" && *n != "help").map(|n| format!("--{n}"))
    }
}

/// `--help` text: usage line per verb.
pub fn help(app: &str, version: &str, verbs: &[Verb], verb: Option<&str>) -> String {
    let rows: Vec<&Verb> = verbs.iter().filter(|v| verb.is_none_or(|w| v.name == w)).collect();
    let mut s = format!("{app} {version}\n\nUsage:\n");
    for v in &rows {
        s += &format!("  {} {} {}\n      {}\n", app.to_lowercase(), v.name, v.args, v.about);
    }
    if verb.is_none() {
        s += &format!("\n  {0} [file]   opens the window (with the file)\n  {0} --help | --version\n\nAdd --json to print data as JSON. Exit codes: 0 done, 1 failed, 2 wrong command line, 3 refused.\n", app.to_lowercase());
    }
    s
}

/// Prints the answer (human text, or the JSON value with `--json`; errors go to stderr, as {"error": …} with --json)
/// and returns the exit code to end with.
pub fn finish(json: bool, r: Result<(String, serde_json::Value), (i32, String)>) -> i32 {
    match r {
        Ok((human, value)) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
            } else if !human.is_empty() {
                println!("{human}");
            }
            OK
        }
        Err((code, e)) => {
            if json {
                println!("{}", serde_json::json!({ "error": e, "exit": code }));
            }
            eprintln!("{e}");
            code
        }
    }
}

/// Windows: the release exe is a GUI program, which has no console of its own; borrow the one it was started from so
/// `gcarve check …` prints in cmd / PowerShell. Pipes and redirects already work without it.
#[cfg(windows)]
pub fn attach_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(pid: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // SAFETY: a plain Win32 call with no pointers; failure (no parent console) is harmless
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}
#[cfg(not(windows))]
pub fn attach_console() {}

#[cfg(test)]
mod tests {
    use super::*;
    const VERBS: &[Verb] = &[Verb { name: "export", args: "<file>", about: "x" }];

    #[test]
    fn a_verb_with_files_and_flags_parses_and_anything_else_starts_the_window() {
        let a = Args::parse(["export", "a.tlp", "--out", "dir", "--post=grbl", "--json"].map(String::from), VERBS, &["out", "post"]).unwrap();
        assert_eq!((a.verb.as_str(), a.pos.as_slice()), ("export", &["a.tlp".to_string()][..]));
        assert_eq!((a.value("out"), a.value("post"), a.json()), (Some("dir"), Some("grbl"), true));
        assert_eq!(a.unknown(&["out", "post"]), None);
        assert_eq!(Args::parse(["export", "--oops"].map(String::from), VERBS, &[]).unwrap().unknown(&["out"]).as_deref(), Some("--oops"));
        assert!(Args::parse(["drawing.svg".to_string()], VERBS, &[]).is_none());
        assert!(Args::parse(Vec::<String>::new(), VERBS, &[]).is_none());
        assert_eq!(Args::parse(["--version".to_string()], VERBS, &[]).unwrap().verb, "version");
    }
}
