//! Fetching a release file for the self-update (help.rs; desktop only). No limit on the whole time: only a connection that
//! says nothing for `QUIET` is given up, and the next one goes on where it stopped. After Gamp's update.rs.

use std::io::Read;
use std::time::{Duration, Instant};

/// the file as the release lists it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asset {
    pub url: String,
    /// bytes; 0 = not known
    pub size: u64,
    /// lower-case hex; "" = not known
    pub sha256: String,
}

pub struct Pace {
    /// a connection that sends nothing for so long is dead
    pub quiet: Duration,
    /// GitHub gives some connections 30 KB/s for their whole life, and the next one thousands: below `crawl` bytes a second
    /// over `watch`, another is tried, `swaps` times; after that it is this computer's line that is slow, and it goes on
    pub watch: Duration,
    pub crawl: u64,
    pub swaps: u32,
}
pub const PACE: Pace = Pace { quiet: Duration::from_secs(30), watch: Duration::from_secs(5), crawl: 100 * 1024, swaps: 6 };

pub const STOPPED: &str = "stopped";
pub const WRONG_SUM: &str = "the download doesn't match its checksum";
/// tries in a row that bring nothing before it is given up
const TRIES: u32 = 5;

/// Fetches `a` into `got`, which may hold the beginning already (an earlier try) and keeps what arrived when this fails.
/// `step(bytes so far, all of them or 0)` is called often; false = stop. Ok = the whole file, with the listed checksum.
pub fn fetch(a: &Asset, got: &mut Vec<u8>, pace: &Pace, step: &mut dyn FnMut(u64, u64) -> bool) -> Result<(), String> {
    let mut wrong = 0;
    loop {
        body(a, got, pace, step)?;
        if (a.size == 0 || a.size == got.len() as u64) && (a.sha256.is_empty() || sha256(got) == a.sha256) {
            return Ok(());
        }
        // damaged on the way, or two halves of different files: once more from the start, never installed
        got.clear();
        wrong += 1;
        if wrong > 1 {
            return Err(WRONG_SUM.into());
        }
    }
}

pub fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Until the server has sent it all, or the listed size is here
fn body(a: &Asset, got: &mut Vec<u8>, pace: &Pace, step: &mut dyn FnMut(u64, u64) -> bool) -> Result<(), String> {
    let (mut swaps, mut fails, mut restarts, mut buf) = (0, 0, 0, vec![0u8; 64 * 1024]);
    while a.size == 0 || (got.len() as u64) < a.size {
        let before = got.len();
        if !step(before as u64, a.size) {
            return Err(STOPPED.into());
        }
        let mut why = String::from("the connection broke off");
        // an agent of its own: it would ask again over the same connection otherwise
        let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15).min(pace.quiet)).timeout_read(pace.quiet).timeout_write(pace.quiet).build();
        let mut req = agent.get(&a.url).set("User-Agent", "GCarve").set("Accept-Encoding", "identity");
        if before > 0 {
            req = req.set("Range", &format!("bytes={before}-"));
        }
        match req.call() {
            Err(ureq::Error::Status(code, _)) => {
                why = format!("download failed ({code})");
                if code == 416 {
                    got.clear(); // what is here isn't the beginning of that file
                }
            }
            Err(e) => why = e.to_string(),
            Ok(r) => {
                // "bytes 100-199/200": only when it really goes on from here
                let goes_on = r.status() == 206 && r.header("Content-Range").and_then(|c| c.strip_prefix("bytes ")?.split_once('-')?.0.parse().ok()) == Some(before);
                if !goes_on {
                    got.clear();
                }
                let len = r.header("Content-Length").and_then(|l| l.parse::<u64>().ok()).map(|l| l + got.len() as u64);
                if a.size > 0 && len.is_some_and(|l| l != a.size) && (goes_on || r.status() == 200) {
                    got.clear();
                    return Ok(()); // another file than the release lists: `fetch` counts it as wrong
                }
                let ranges = goes_on || r.header("Accept-Ranges") == Some("bytes");
                let all = if a.size > 0 { a.size } else { len.unwrap_or(0) };
                let usable = goes_on || r.status() == 200;
                let mut from = r.into_reader();
                let (mut since, mut mark) = (Instant::now(), got.len());
                loop {
                    if !usable {
                        break;
                    }
                    match from.read(&mut buf) {
                        Ok(0) => return Ok(()), // the server's end of it (a cut connection is an error)
                        // a server that never ends must not fill the memory
                        Ok(n) if (got.len() + n) as u64 > if a.size > 0 { a.size } else { 1 << 30 } => return Err("the download is bigger than the release says".into()),
                        Ok(n) => got.extend_from_slice(&buf[..n]),
                        Err(e) => {
                            why = e.to_string();
                            break;
                        }
                    }
                    if !step(got.len() as u64, all) {
                        return Err(STOPPED.into());
                    }
                    if since.elapsed() >= pace.watch {
                        if ranges && swaps < pace.swaps && ((got.len() - mark) as f64) < pace.crawl as f64 * since.elapsed().as_secs_f64() {
                            swaps += 1;
                            break;
                        }
                        (since, mark) = (Instant::now(), got.len());
                    }
                }
            }
        }
        if got.len() > before {
            fails = 0;
            continue;
        }
        fails += 1;
        restarts += u32::from(got.len() < before);
        if fails >= TRIES || restarts >= TRIES {
            return Err(why);
        }
        // a little longer each time, and Cancel still works meanwhile
        let until = Instant::now() + pace.watch / 5 * fails;
        while Instant::now() < until {
            if !step(got.len() as u64, a.size) {
                return Err(STOPPED.into());
            }
            std::thread::sleep(Duration::from_millis(50).min(pace.watch / 5));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::sync::{Arc, Mutex};

    /// what the server does with the n-th request (0, 1, …) for bytes from `at` on
    type Turn = Box<dyn Fn(usize, usize, &[u8], &mut std::net::TcpStream) + Send + Sync>;

    /// a file server on this computer; what it was asked for (the offsets) is kept
    fn serve(file: Vec<u8>, turn: Turn) -> (String, Arc<Mutex<Vec<usize>>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/GCarve-9.9.9-Windows-x64.zip", l.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (log, file, turn) = (asked.clone(), Arc::new(file), Arc::new(turn));
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let (log, file, turn) = (log.clone(), file.clone(), turn.clone());
                std::thread::spawn(move || {
                    let (mut c, mut at) = (c, 0);
                    for line in BufReader::new(c.try_clone().unwrap()).lines().map_while(Result::ok) {
                        if let Some(r) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                            at = r.trim_end_matches('-').parse().unwrap();
                        }
                        if line.is_empty() {
                            break;
                        }
                    }
                    let n = {
                        let mut g = log.lock().unwrap();
                        g.push(at);
                        g.len() - 1
                    };
                    turn(n, at, &file, &mut c);
                });
            }
        });
        (url, asked)
    }
    fn head(c: &mut std::net::TcpStream, at: usize, len: usize) {
        let h = if at > 0 { format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {at}-{}/{len}\r\n", len - 1) } else { "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\n".into() };
        let _ = write!(c, "{h}Content-Length: {}\r\nConnection: close\r\n\r\n", len - at);
    }
    fn file(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + i / 251) as u8).collect()
    }
    fn asset(url: String, f: &[u8]) -> Asset {
        Asset { url, size: f.len() as u64, sha256: sha256(f) }
    }
    const FAST: Pace = Pace { quiet: Duration::from_millis(400), watch: Duration::from_millis(200), crawl: 100 * 1024, swaps: 6 };

    #[test]
    fn a_broken_connection_goes_on_where_it_stopped() {
        let f = file(3_000_000);
        // each connection breaks after 700,000 bytes; the third one falls silent
        let (url, asked) = serve(f.clone(), Box::new(|n, at, f, c| {
            head(c, at, f.len());
            let _ = c.write_all(&f[at..f.len().min(at + 700_000)]);
            if n == 2 {
                std::thread::sleep(Duration::from_secs(2));
            }
        }));
        let (mut got, mut seen) = (Vec::new(), Vec::new());
        fetch(&asset(url, &f), &mut got, &FAST, &mut |n, all| {
            seen.push((n, all));
            true
        }).unwrap();
        assert!(got == f);
        let asked = asked.lock().unwrap().clone();
        assert!(asked.len() == 5 && asked.windows(2).all(|w| w[1] > w[0]), "never from the start again: {asked:?}");
        assert!(seen.windows(2).all(|w| w[1].0 >= w[0].0) && seen.iter().all(|s| s.1 == f.len() as u64), "progress only goes up");
    }

    #[test]
    fn a_crawling_connection_is_left_for_a_better_one_and_a_slow_line_still_gets_there() {
        let f = file(600_000);
        let crawl = |f: &[u8], at: usize, c: &mut std::net::TcpStream| {
            for b in f[at..].chunks(1000) {
                if c.write_all(b).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20)); // 50 KB/s
            }
        };
        let (url, asked) = serve(f.clone(), Box::new(move |n, at, f, c| {
            head(c, at, f.len());
            if n == 0 { crawl(f, at, c) } else { let _ = c.write_all(&f[at..]); }
        }));
        let (mut got, t) = (Vec::new(), Instant::now());
        fetch(&asset(url, &f), &mut got, &FAST, &mut |_, _| true).unwrap();
        assert!(got == f && asked.lock().unwrap().len() == 2 && t.elapsed().as_secs() < 3);
        // every connection is that slow: it takes longer than any one of the limits, and ends well
        let f = file(200_000);
        let (url, asked) = serve(f.clone(), Box::new(move |_, at, f, c| {
            head(c, at, f.len());
            crawl(f, at, c);
        }));
        let (mut got, t) = (Vec::new(), Instant::now());
        fetch(&asset(url, &f), &mut got, &FAST, &mut |_, _| true).unwrap();
        assert!(got == f && t.elapsed() > Duration::from_secs(3) && asked.lock().unwrap().len() == 7);
    }

    #[test]
    fn a_wrong_file_is_never_handed_over() {
        let f = file(1_200_000);
        let bad: Vec<u8> = f.iter().map(|b| b ^ 1).collect();
        // the right length, other bytes: asked for once more, then refused
        let (url, asked) = serve(bad.clone(), Box::new(|_, at, f, c| {
            head(c, at, f.len());
            let _ = c.write_all(&f[at..]);
        }));
        let mut got = Vec::new();
        assert_eq!(fetch(&asset(url, &f), &mut got, &FAST, &mut |_, _| true).unwrap_err(), WRONG_SUM);
        assert!(got.is_empty() && *asked.lock().unwrap() == [0, 0]);
        // damaged once: the second try is good
        let (url, _) = serve(f.clone(), Box::new(move |n, at, f, c| {
            head(c, at, f.len());
            let _ = c.write_all(&(if n == 0 { &bad[..] } else { f })[at..]);
        }));
        let mut got = Vec::new();
        fetch(&asset(url, &f), &mut got, &FAST, &mut |_, _| true).unwrap();
        assert!(got == f);
        // another length, an error page, a server that doesn't stop
        for (what, turn) in [
            ("short", Box::new(|_: usize, _: usize, _: &[u8], c: &mut std::net::TcpStream| { let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello"); }) as Turn),
            ("404", Box::new(|_, _, _, c| { let _ = write!(c, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"); })),
            ("endless", Box::new(|_, _, _, c| {
                let _ = write!(c, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
                while c.write_all(&[7; 65536]).is_ok() {}
            })),
        ] {
            let (url, asked) = serve(f.clone(), turn);
            let (mut got, t) = (Vec::new(), Instant::now());
            let e = fetch(&asset(url, &f), &mut got, &FAST, &mut |_, _| true).unwrap_err();
            assert!(t.elapsed().as_secs() < 5 && asked.lock().unwrap().len() <= TRIES as usize, "{what}: {e}");
        }
    }

    #[test]
    fn it_stops_when_told_and_goes_on_later() {
        let f = file(2_000_000);
        let (url, asked) = serve(f.clone(), Box::new(|_, at, f, c| {
            head(c, at, f.len());
            for b in f[at..].chunks(50_000) {
                let _ = c.write_all(b);
                std::thread::sleep(Duration::from_millis(2));
            }
        }));
        let (a, mut got) = (asset(url, &f), Vec::new());
        assert_eq!(fetch(&a, &mut got, &FAST, &mut |n, _| n < 500_000).unwrap_err(), STOPPED);
        let kept = got.len();
        assert!((500_000..2_000_000).contains(&kept));
        fetch(&a, &mut got, &FAST, &mut |_, _| true).unwrap();
        assert!(got == f && *asked.lock().unwrap() == [0, kept]);
    }

    /// With the real limits: 5 minutes for the file, at a speed every connection crawls at (`-- --ignored`)
    #[test]
    #[ignore]
    fn five_minutes_for_the_file() {
        let f = file(12_000_000);
        let (url, asked) = serve(f.clone(), Box::new(|_, at, f, c| {
            head(c, at, f.len());
            for b in f[at..].chunks(4000) {
                if c.write_all(b).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }));
        let (mut got, t) = (Vec::new(), Instant::now());
        fetch(&asset(url, &f), &mut got, &PACE, &mut |_, _| true).unwrap();
        println!("{:?}, {} connections", t.elapsed(), asked.lock().unwrap().len());
        assert!(got == f && t.elapsed().as_secs() > 280);
    }
}
