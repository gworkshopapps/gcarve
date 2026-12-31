//! One connection to a GRBL-family controller (TCP or USB serial, desktop) or the built-in simulator (everywhere),
//! C++ `app/machine.*` MachineLink. Protocol logic lives in gcarve_core::grbl; this moves bytes, polls status at 10 Hz
//! and applies the safety rules. No threads of its own besides the TCP connect: the screen calls `update(now)` every frame, and on the desktop
//! its keeper thread does between frames (a covered or minimized window gets none).

#[allow(unused_imports)] // a file may only use it under one cfg
use gcarve_ui::i18n;
use gcarve_core::gcode::{parse_program, GProgram, Vec3};
use gcarve_core::grbl::{self, GrblSim, GrblStreamer, MachineStatus};
use gcarve_core::job::MoveType;

enum Transport {
    Sim(Box<GrblSim>),
    #[cfg(not(target_arch = "wasm32"))]
    Tcp { stream: Option<std::net::TcpStream>, connecting: Option<std::sync::mpsc::Receiver<std::io::Result<std::net::TcpStream>>>, peer: String, outbox: Vec<u8> },
    #[cfg(all(feature = "serial", not(target_arch = "wasm32")))]
    Serial { port: Box<dyn serialport::SerialPort>, name: String, outbox: Vec<u8> },
    /// Web Serial (browser USB); the name arrives once the user picked the device
    #[cfg(target_arch = "wasm32")]
    WebSerial(Option<String>),
}

struct Leveling {
    map: gcarve_core::heightmap::HeightMap,
    pts: Vec<(f64, f64)>,
    i: usize,
    wait: Option<u8>,
    clear: f64,
    depth: f64,
    feed: f64,
    /// work Z where the last point touched (from the controller's probe report, not where the bit stopped)
    hit: f64,
}

/// What this session learned about the controller; forgotten on disconnect.
#[derive(Default)]
struct Ctl {
    /// homing is on ($22), or a homing run was seen: only then do machine coordinates mean anything
    homing: bool,
    /// the position is not to be trusted: the controller started, or lost steps, and was unlocked instead of homed
    unhomed: bool,
    /// a homing run was sent: it ended well once the machine reads Idle twice after the last answer
    homing_run: bool,
    /// a homing line is out and not answered: stock grbl reports nothing until it is done
    home_wait: bool,
    /// a line that can move or turn something went out, and no report since says that the machine stands
    moved: bool,
    /// a reset of ours is on its way: the banner after it is not a restart
    reset_sent: bool,
    /// the spindle was switched on by hand and nothing has stopped it since
    spindle_on: bool,
    /// a setting ($n=…) was typed: from this time on the controller is asked what it is now
    ask_settings: Option<f64>,
    /// when the last status report came (None: none yet, or its silence was said)
    heard: Option<f64>,
    /// $27, inches: how far home sits from the switches (machine 0 is ON the switch on stock grbl)
    pulloff: f64,
    /// an axis has reported a negative machine position: its travel runs -travel..0 (stock grbl)
    neg: [bool; 3],
    /// Y has reported a positive machine position: its travel runs 0..travel
    pos_y: bool,
    last_alarm: i32,
    /// status reports since the last line went out or came back: an "Idle" older than that is stale
    fresh: u32,
    now: f64,
    /// Stop: the reset follows the feed hold once the machine stands still (or at this time)
    stop_at: Option<f64>,
    /// Stop went out and nothing from the controller shows yet that it arrived: past this time the screen says so
    unsure_at: Option<f64>,
    /// the wall clock (seconds) at the last round: a jump means the computer slept, and nothing fed the machine
    wall: f64,
    /// touch plate: 0 none, 1 going down, 2 touched (zero once it stands still), 3 zero sent (then lift)
    probe: u8,
    probe_hit: f64,
    probe_wait: u8,
    /// found when the program was loaded: (errors, warnings) for the start check
    notes: (Vec<String>, Vec<String>),
}

/// (nobody knows what the machine did meanwhile: it cuts what its buffer holds, and may have lost power or its place)
pub const SLEPT: &str = "Paused: the computer was asleep while the job ran. The machine may have run on for a moment and then stopped in the cut. Check it first: is the bit where it should be, does the spindle turn? Then press Resume, or Stop."; // i18n

pub struct Link {
    transport: Option<Transport>,
    pub st: MachineStatus,
    streamer: GrblStreamer,
    pub program: GProgram,
    pub program_name: String,
    pub last_error: String,
    pub log: Vec<String>,
    /// a program is being sent (also while on hold)
    pub streaming: bool,
    zeroed: [bool; 3],
    pub probing: bool,
    /// bed leveling: the probed surface (None = not probed), and whether Start makes the program follow it
    pub height_map: Option<gcarve_core::heightmap::HeightMap>,
    pub level_on: bool,
    /// a grid being probed: the map so far, the points, the one being probed, status reports to wait after its touch,
    /// lift between points, how far down to look, feed
    leveling: Option<Leveling>,
    probe_plate: f64,
    probe_lift: f64,
    travel_from_controller: bool,
    /// the controller reports in inches ($13=1); millimetres until it says so (grbl's default)
    report_inches: bool,
    /// inches; from the controller when it reports $130-$132
    pub travel: Vec3,
    inbuf: Vec<u8>,
    last_tick: Option<f64>,
    last_poll: f64,
    /// bumped when the program changes (preview cache key)
    pub program_rev: u64,
    /// the tool change already announced (once per change)
    tool_said: String,
    /// held after a program line was rejected: Resume is refused until Stop / a new start
    stopped_on_error: bool,
    /// program line = streamed line + this (a resumed run streams a preamble first); None = not traceable (leveled)
    run_base: Option<i32>,
    /// where the operator stopped a run: "Resume from line" starts there
    pub stopped_line: Option<usize>,
    /// it isn't sure that a Stop arrived (no answer, port gone): the screen says to use the machine's own stop, until
    /// the controller shows that it stopped or the operator has read it. Outlives the connection.
    pub stop_alert: bool,
    /// held because the computer slept during the job: the screen says to look at the machine before Resume
    pub asleep: bool,
    /// nothing of the job goes out before Resume (after a sleep, or a hidden browser tab), whatever the board makes of
    /// the hold. Not for the Hold button: a machine's own cycle start button may end that one.
    parked: bool,
    c: Ctl,
}

impl Default for Link {
    fn default() -> Self {
        Link {
            transport: None,
            st: MachineStatus::default(),
            streamer: GrblStreamer::default(),
            program: GProgram::default(),
            program_name: String::new(),
            last_error: String::new(),
            log: Vec::new(),
            streaming: false,
            zeroed: [false; 3],
            probing: false,
            height_map: None,
            level_on: false,
            leveling: None,
            probe_plate: 0.0,
            probe_lift: 0.0,
            travel_from_controller: false,
            report_inches: false,
            travel: Vec3 { x: 60.0, y: 96.0, z: 6.0 },
            inbuf: Vec::new(),
            last_tick: None,
            last_poll: 0.0,
            program_rev: 0,
            tool_said: String::new(),
            stopped_on_error: false,
            run_base: Some(0),
            stopped_line: None,
            stop_alert: false,
            asleep: false,
            parked: false,
            c: Ctl::default(),
        }
    }
}

fn status_is(s: &str, prefix: &str) -> bool {
    s.starts_with(prefix)
}

impl Link {
    pub fn connected(&self) -> bool {
        self.transport.is_some()
    }
    /// "Simulator" / "host:port" / port name
    pub fn transport(&self) -> String {
        match &self.transport {
            Some(Transport::Sim(_)) => i18n::t("Simulator").into(),
            #[cfg(not(target_arch = "wasm32"))]
            Some(Transport::Tcp { peer, .. }) => peer.clone(),
            #[cfg(all(feature = "serial", not(target_arch = "wasm32")))]
            Some(Transport::Serial { name, .. }) => name.clone(),
            #[cfg(target_arch = "wasm32")]
            Some(Transport::WebSerial(name)) => name.clone().unwrap_or_else(|| i18n::t("Choosing a USB device…").into()),
            None => String::new(),
        }
    }
    /// Idle Run Hold:0 Jog Alarm Home ... / Disconnected
    pub fn state(&self) -> &str {
        if self.connected() { &self.st.state } else { i18n::t("Disconnected") }
    }
    pub fn idle(&self) -> bool {
        self.state() == "Idle"
    }
    pub fn alarm(&self) -> bool {
        status_is(self.state(), "Alarm")
    }
    pub fn hold(&self) -> bool {
        status_is(self.state(), "Hold")
    }
    /// waits for Resume
    pub fn held(&self) -> bool {
        self.hold() || self.parked
    }
    pub fn work_zero_set(&self) -> bool {
        self.zeroed.iter().all(|z| *z)
    }
    /// last program line the controller accepted
    pub fn progress_line(&self) -> i32 {
        let l = self.streamer.source_line();
        if l > 0 { (l + self.run_base.unwrap_or(0)).max(1) } else { 0 }
    }
    /// 0..1
    pub fn progress(&self) -> f64 {
        if self.streamer.total() > 0 { self.streamer.acked() as f64 / self.streamer.total() as f64 } else { 0.0 }
    }
    pub fn minutes_left(&self) -> f64 {
        self.program.minutes * (1.0 - self.progress())
    }

    pub fn add_log(&mut self, s: impl Into<String>) {
        self.log.push(s.into());
        if self.log.len() > 300 {
            let n = self.log.len() - 300;
            self.log.drain(..n);
        }
    }

    /// machine travel for the start check (inches); the controller's $130-$132 win
    pub fn set_travel(&mut self, t: Vec3) {
        if !self.travel_from_controller {
            self.travel = t;
        }
    }

    pub fn connect_sim(&mut self) {
        self.disconnect();
        self.transport = Some(Transport::Sim(Box::default()));
        self.travel = Vec3 { x: 60.0, y: 96.0, z: 6.0 };
        self.last_tick = None;
        self.add_log(i18n::t("Connected to the simulator (5x8 ft machine, homing required)"));
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn connect_tcp(&mut self, host: &str, port: u16) {
        self.disconnect();
        let (tx, rx) = std::sync::mpsc::channel();
        let addr = format!("{host}:{port}");
        let target = addr.clone();
        std::thread::spawn(move || {
            use std::net::ToSocketAddrs;
            let r = target.to_socket_addrs().and_then(|mut a| a.next().ok_or_else(|| std::io::Error::other(i18n::t("host not found")))).and_then(|a| std::net::TcpStream::connect_timeout(&a, std::time::Duration::from_secs(5)));
            let _ = tx.send(r);
        });
        self.transport = Some(Transport::Tcp { stream: None, connecting: Some(rx), peer: addr, outbox: Vec::new() });
        self.c.unhomed = true; // homed before we came, or only unlocked? Not seen: a homing run in this session tells
        self.last_tick = None;
    }

    pub fn has_serial() -> bool {
        #[cfg(target_arch = "wasm32")]
        return super::webserial::supported();
        #[cfg(not(target_arch = "wasm32"))]
        cfg!(feature = "serial")
    }

    /// "name — description"
    pub fn serial_ports() -> Vec<String> {
        #[cfg(all(feature = "serial", not(target_arch = "wasm32")))]
        {
            serialport::available_ports()
                .unwrap_or_default()
                .into_iter()
                .map(|p| match p.port_type {
                    serialport::SerialPortType::UsbPort(u) => format!("{} — {}", p.port_name, u.product.unwrap_or_else(|| "USB".into())),
                    _ => p.port_name,
                })
                .collect()
        }
        #[cfg(not(all(feature = "serial", not(target_arch = "wasm32"))))]
        Vec::new()
    }

    pub fn connect_serial(&mut self, port: &str, baud: u32) {
        #[cfg(all(feature = "serial", not(target_arch = "wasm32")))]
        {
            self.disconnect();
            let name = port.split(" — ").next().unwrap_or(port).to_string();
            // DTR on: native-USB boards (grblHAL, FluidNC) stay silent without it, and Windows leaves it off
            // 50 ms: on Windows the timeout covers a whole write, and 128 bytes take ~11 ms at 115200 (22 at 57600); what a
            // full port doesn't take stays in the outbox. Reads only take what bytes_to_read says is there, so never wait
            match serialport::new(&name, baud).timeout(std::time::Duration::from_millis(50)).dtr_on_open(true).open_native() {
                Ok(mut p) => {
                    never_block(&mut p);
                    self.transport = Some(Transport::Serial { port: Box::new(p), name, outbox: Vec::new() });
                    self.c.unhomed = true; // (as for the network: a board that doesn't restart on connect says nothing)
                    self.last_tick = None;
                    self.add_log(crate::i18n::tf("Connected to {port} at {baud}", &[("port", &port), ("baud", &baud)]));
                    self.reset(); // fresh controller state, prints the Grbl banner
                }
                Err(e) => {
                    self.last_error = crate::i18n::tf("Serial: {e}", &[("e", &e)]);
                    self.add_log(self.last_error.clone());
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = port; // the browser's chooser picks the device
            self.disconnect();
            super::webserial::open(baud);
            self.transport = Some(Transport::WebSerial(None));
            self.c.unhomed = true;
            self.last_tick = None;
        }
        #[cfg(all(not(feature = "serial"), not(target_arch = "wasm32")))]
        {
            let _ = (port, baud);
            self.last_error = i18n::t("This build has no serial port support").into();
        }
    }

    pub fn disconnect(&mut self) {
        // Stop pressed a moment ago, or a rejected line: the machine is held and its spindle still turns. The reset
        // that ends it has to go out before the line is cut.
        let stopping = self.c.stop_at.take().is_some() || self.active();
        self.forget_motion(); // (a write that fails comes back here)
        self.height_map = None;
        if stopping | std::mem::take(&mut self.stopped_on_error) {
            self.reset();
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(Transport::Tcp { stream: Some(s), outbox, .. }) = &mut self.transport {
                use std::io::Write;
                let _ = s.set_nonblocking(false);
                let _ = s.set_write_timeout(Some(std::time::Duration::from_millis(500)));
                let _ = s.write_all(outbox);
            }
        }
        // the line is cut before the controller has shown that the Stop arrived
        self.stop_alert |= stopping || self.c.unsure_at.is_some();
        #[cfg(all(feature = "serial", not(target_arch = "wasm32")))]
        if let Some(Transport::Serial { port, outbox, .. }) = &mut self.transport {
            // half a second for what was just written (a reset), then the rest is dropped: closing waits for it otherwise
            let t0 = std::time::Instant::now();
            while t0.elapsed().as_millis() < 500 {
                if !matches!(pump_out(port, outbox, self.parked), Ok(())) || (outbox.is_empty() && port.bytes_to_write().unwrap_or(0) == 0) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let _ = port.clear(serialport::ClearBuffer::Output);
        }
        #[cfg(target_arch = "wasm32")]
        if matches!(self.transport, Some(Transport::WebSerial(_))) {
            super::webserial::close();
        }
        self.transport = None;
        self.probing = false;
        (self.streaming, self.asleep, self.parked) = (false, false, false);
        self.leveling = None; // or it went on by itself after the next Connect
        self.streamer.stop();
        self.zeroed = [false; 3];
        self.travel_from_controller = false;
        self.report_inches = false;
        self.c = Ctl { notes: std::mem::take(&mut self.c.notes), ..Ctl::default() };
        self.st = MachineStatus::default();
        self.inbuf.clear();
    }

    /// the transport dropped under us
    fn lost(&mut self, why: &str) {
        // moving, or told to stop a moment ago: nobody can stop it from here any more
        self.stop_alert |= self.streaming || self.c.spindle_on || self.c.stop_at.is_some() || self.c.unsure_at.is_some() || ["Run", "Jog", "Hold", "Home"].iter().any(|s| status_is(&self.st.state, s));
        if self.streaming {
            self.last_error = i18n::t("Connection lost while running: check the machine NOW (use its E-stop)").into();
        } else if !why.is_empty() {
            self.last_error = why.to_string();
        }
        self.add_log(i18n::t("Disconnected"));
        self.forget_motion(); // there is no line left for a Stop
        self.disconnect();
    }
    /// what moves or turns, as far as this side knows
    fn forget_motion(&mut self) {
        (self.streaming, self.probing, self.leveling, self.c.spindle_on, self.st) = (false, false, None, false, MachineStatus::default());
        (self.c.home_wait, self.c.moved) = (false, false);
    }

    fn write(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        // hold, reset, resume, jog cancel, overrides: grbl picks them out wherever they stand, so they go ahead of
        // whatever the port hasn't taken yet
        #[cfg(not(target_arch = "wasm32"))]
        let ahead = bytes.len() == 1;
        match &mut self.transport {
            Some(Transport::Sim(s)) => s.receive(bytes),
            #[cfg(not(target_arch = "wasm32"))]
            Some(Transport::Tcp { outbox, .. }) => queue_out(outbox, bytes, ahead),
            #[cfg(target_arch = "wasm32")]
            Some(Transport::WebSerial(name)) => {
                if name.is_some() && !super::webserial::write(bytes) {
                    self.lost(crate::i18n::t("USB: the port is closed"));
                }
            }
            #[cfg(all(feature = "serial", not(target_arch = "wasm32")))]
            Some(Transport::Serial { port, outbox, .. }) => {
                queue_out(outbox, bytes, ahead);
                if let Err(e) = pump_out(port, outbox, self.parked) {
                    let msg = crate::i18n::tf("Serial: {e}", &[("e", &e)]);
                    self.lost(&msg);
                }
            }
            None => {}
        }
    }
    /// something written hasn't left this computer's side yet: the port is full (the browser's too)
    fn stuck(&self) -> bool {
        match &self.transport {
            #[cfg(not(target_arch = "wasm32"))]
            Some(Transport::Tcp { stream, outbox, .. }) => stream.is_some() && sendable(outbox, self.parked) > 0,
            #[cfg(target_arch = "wasm32")]
            Some(Transport::WebSerial(_)) => super::webserial::waiting() > 0,
            #[cfg(all(feature = "serial", not(target_arch = "wasm32")))]
            Some(Transport::Serial { outbox, .. }) => sendable(outbox, self.parked) > 0,
            _ => false,
        }
    }
    /// A Stop (or a reset) is about to go out: what a full port still holds is thrown away, so the Stop doesn't wait
    /// behind it and no line of the job follows it.
    fn drop_unsent(&mut self) {
        #[cfg(target_arch = "wasm32")]
        if !self.stuck() {
            return; // the browser reopens its writer for this: only when there is something to throw away
        }
        match &mut self.transport {
            #[cfg(not(target_arch = "wasm32"))]
            Some(Transport::Tcp { outbox, .. }) => outbox.truncate(commands_first(outbox)),
            #[cfg(target_arch = "wasm32")]
            Some(Transport::WebSerial(_)) => super::webserial::clear(),
            #[cfg(all(feature = "serial", not(target_arch = "wasm32")))]
            Some(Transport::Serial { port, outbox, .. }) => {
                if outbox.is_empty() && port.bytes_to_write().unwrap_or(0) == 0 {
                    return;
                }
                outbox.truncate(commands_first(outbox));
                let _ = port.clear(serialport::ClearBuffer::Output);
            }
            _ => {}
        }
    }
    fn reset(&mut self) {
        self.c.reset_sent = true;
        self.c.home_wait = false; // it ends a homing run: reports count again
        self.drop_unsent();
        self.write(&[grbl::RESET]);
    }
    /// The operator's own lines (jog, probe, zero, MDI…): booked with the streamer so their replies are never taken
    /// for the program's (a stray "ok" made it send past the controller's buffer and end jobs a line early).
    fn send(&mut self, text: &str) {
        for l in text.split_inclusive('\n').filter(|l| !l.trim().is_empty()) {
            self.streamer.foreign_line(l.len() + usize::from(!l.ends_with('\n')));
            let w = l.trim().to_ascii_uppercase().replace(' ', "");
            let home = w.starts_with("$H") && w != "$HELP"; // $H, or one axis: $HX
            self.c.moved |= home || w.starts_with("$J=") || !(w.starts_with('$') || w.starts_with("G10"));
            if home {
                self.c.home_wait = true;
                self.st.state = "Home".into(); // grbl answers nothing while it homes: don't offer Zero / Start meanwhile
            }
        }
        self.c.fresh = 0;
        self.write(text.as_bytes());
    }
    /// program lines from the streamer (already booked)
    fn send_program(&mut self, chunk: &str) {
        if !chunk.is_empty() {
            self.c.fresh = 0;
        }
        self.write(chunk.as_bytes());
    }

    /// Every frame: advance the simulator (`now` = seconds, any monotonic clock), move bytes, poll status at 10 Hz,
    /// keep the streamer fed.
    pub fn update(&mut self, now: f64) {
        if !self.connected() {
            return;
        }
        let dt = self.last_tick.map_or(0.02, |t| (now - t).clamp(0.0, 0.2));
        if self.last_tick.is_some_and(|t| now - t > 1.0) {
            self.c.heard = self.c.heard.map(|_| now); // it was us who did not listen
        }
        self.last_tick = Some(now);
        self.c.now = now;
        #[cfg(target_arch = "wasm32")]
        if super::webserial::held_on_hide() {
            self.c.wall = wall_clock(); // held already: that was no sleep
            self.parked = self.streaming;
            self.add_log(i18n::t("Paused: this tab was hidden while the job ran. Press Resume to carry on (keep the tab in front)"));
        }
        self.slept(wall_clock()); // before anything goes out
        let mut incoming = Vec::new();
        let mut dropped: Option<String> = None;
        #[cfg(target_arch = "wasm32")]
        let mut opened = false;
        match &mut self.transport {
            #[cfg(target_arch = "wasm32")]
            Some(Transport::WebSerial(name)) => {
                use super::webserial::State;
                match super::webserial::state() {
                    State::Opening => return, // the browser's chooser is up
                    State::Open(d) => {
                        if name.is_none() {
                            *name = Some(d);
                            opened = true;
                        }
                        incoming = super::webserial::take();
                    }
                    State::Cancelled => dropped = Some(i18n::t("No USB device chosen").into()),
                    State::Failed(e) => dropped = Some(if self.streaming { i18n::t("USB connection lost while running: check the machine NOW (use its E-stop)").into() } else { crate::i18n::tf("USB: {e}", &[("e", &e)]) }),
                }
            }
            Some(Transport::Sim(s)) => {
                s.tick(dt);
                incoming = s.take_output().into_bytes();
            }
            #[cfg(not(target_arch = "wasm32"))]
            Some(Transport::Tcp { stream, connecting, peer, outbox }) => {
                use std::io::{ErrorKind, Read, Write};
                if let Some(rx) = connecting {
                    match rx.try_recv() {
                        Ok(Ok(s)) => {
                            let _ = s.set_nonblocking(true);
                            let _ = s.set_nodelay(true);
                            *stream = Some(s);
                            *connecting = None;
                            // ponytail: Qt only sent "\n" here; "$$" too so the travel comes from the controller over TCP
                            outbox.splice(0..0, b"\n$$\n".iter().copied());
                            self.log.push(crate::i18n::tf("Connected to {peer}", &[("peer", &peer)]));
                        }
                        Ok(Err(e)) => dropped = Some(crate::i18n::tf("Network: {e}", &[("e", &e)])),
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => dropped = Some(i18n::t("Network: connection failed").into()),
                        Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    }
                }
                if let Some(s) = stream {
                    let mut buf = [0u8; 4096];
                    loop {
                        match s.read(&mut buf) {
                            Ok(0) => {
                                dropped = Some(String::new());
                                break;
                            }
                            Ok(n) => incoming.extend_from_slice(&buf[..n]),
                            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                            Err(e) if e.kind() == ErrorKind::Interrupted => {}
                            Err(e) => {
                                dropped = Some(crate::i18n::tf("Network: {e}", &[("e", &e)]));
                                break;
                            }
                        }
                    }
                    while dropped.is_none() {
                        let n = sendable(outbox, self.parked);
                        if n == 0 {
                            break;
                        }
                        match s.write(&outbox[..n]) {
                            Ok(n) => {
                                outbox.drain(..n);
                            }
                            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                            Err(e) => dropped = Some(crate::i18n::tf("Network: {e}", &[("e", &e)])),
                        }
                    }
                }
            }
            #[cfg(all(feature = "serial", not(target_arch = "wasm32")))]
            Some(Transport::Serial { port: p, outbox, .. }) => {
                let n = pump_out(p, outbox, self.parked).and_then(|()| Ok(p.bytes_to_read()? as usize)).unwrap_or_else(|e| {
                    dropped = Some(crate::i18n::tf("Serial: {e}", &[("e", &e)]));
                    0
                });
                if n > 0 {
                    let mut buf = vec![0u8; n];
                    match p.read(&mut buf) {
                        Ok(k) => incoming.extend_from_slice(&buf[..k]),
                        Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {}
                        Err(e) => dropped = Some(if self.streaming { i18n::t("USB connection lost while running: check the machine NOW (use its E-stop)").into() } else { crate::i18n::tf("Serial: {e}", &[("e", &e)]) }),
                    }
                }
            }
            None => {}
        }
        if let Some(why) = dropped {
            self.lost(&why);
            return;
        }
        #[cfg(target_arch = "wasm32")]
        if opened {
            let t = self.transport();
            self.add_log(crate::i18n::tf("Connected to {peer}", &[("peer", &t)]));
            self.reset(); // fresh controller state, prints the Grbl banner (then $$ for the travel)
        }
        self.incoming(&incoming);
        // asked ten times a second, and nothing comes any more (a network that died tells nobody): what the screen shows is
        // old. (Stock grbl says nothing while it homes.)
        let homes = self.c.home_wait || status_is(&self.st.state, "Home");
        if !homes && self.c.heard.take_if(|t| now - *t > 4.0).is_some() {
            self.st.state = "No answer".into();
            self.last_error = i18n::t("The controller has stopped answering: the position and state shown here are old, and the machine may still be moving. Look at the machine and use its own stop button if you have to.").into();
            let e = self.last_error.clone();
            self.add_log(&e);
        }
        #[cfg(target_arch = "wasm32")]
        {
            // while a job runs, hiding the tab holds the feed at once (no frames = nothing feeds the controller)
            super::webserial::on_hide(if self.streaming && self.streamer.tool_wait().is_none() { &[grbl::HOLD] } else { &[] });
            super::webserial::on_gone(if self.active() { &[grbl::HOLD, grbl::RESET] } else { &[] });
        }
        if self.c.stop_at.is_some_and(|t| now >= t || self.st.state == "Hold:0" || self.idle() || self.alarm()) {
            // Stop, second half: standing still now, so the reset loses no steps
            self.c.stop_at = None;
            self.reset();
            self.c.unsure_at = Some(now + 1.0); // the hold may have arrived: the reset, which stops the spindle, has to as well
        }
        if self.c.unsure_at.take_if(|t| now >= *t).is_some() {
            self.stop_alert = true;
            self.add_log(i18n::t("No answer to Stop: use the machine's own stop button"));
        }
        if !self.streaming && self.idle() && self.c.ask_settings.take_if(|t| now >= *t).is_some() {
            self.send("$$\n");
        }
        if now - self.last_poll >= 0.1 && !self.stuck() {
            self.last_poll = now;
            self.write(&[grbl::STATUS]); // status reports at 10 Hz
        }
        self.pump();
    }

    fn incoming(&mut self, bytes: &[u8]) {
        self.inbuf.extend_from_slice(bytes);
        if self.inbuf.len() > 4096 && !self.inbuf.contains(&b'\n') {
            // no line ends in 4 KB: not grbl talking (wrong speed, noise); don't let it grow for ever
            self.inbuf.clear();
            self.add_log(i18n::t("Unreadable data from the controller: check the baud rate (grbl: 115200)"));
        }
        while let Some(nl) = self.inbuf.iter().position(|&b| b == b'\n') {
            let raw: Vec<u8> = self.inbuf.drain(..=nl).collect();
            let l = String::from_utf8_lossy(&raw).trim_end_matches(['\r', '\n']).to_string();
            if !l.is_empty() {
                self.handle_line(&l);
            }
        }
    }

    fn handle_line(&mut self, l: &str) {
        let unit = self.unit();
        if grbl::parse_status(l, &mut self.st, unit) {
            let homes = self.st.state.starts_with("Home");
            self.c.homing |= homes;
            self.c.fresh += 1;
            self.c.heard = Some(self.c.now);
            // "Idle" / "Alarm" before the homing line is answered was asked for before it went out (a second's worth of
            // them is no delay any more: that controller lost the line or its answer)
            self.c.home_wait &= self.streamer.waiting() && self.c.fresh < 10;
            if self.c.home_wait && (self.idle() || self.alarm()) {
                self.st.state = "Home".into();
            }
            // the hold is confirmed by anything but moving, the reset by Idle, Alarm or Sleep
            let still = ["Idle", "Alarm", "Sleep"].iter().any(|s| self.st.state.starts_with(s));
            if still || (self.c.stop_at.is_some() && !["Run", "Jog", "Home"].iter().any(|s| self.st.state.starts_with(s))) {
                self.stop_arrived();
            }
            self.c.moved &= !(still && self.c.fresh >= 2 && !self.streamer.waiting());
            let m = self.st.mpos;
            for (i, v) in [m.x, m.y, m.z].into_iter().enumerate() {
                self.c.neg[i] |= v < -1e-3;
            }
            self.c.pos_y |= m.y > 1e-3;
            self.c.homing_run |= homes;
            if self.c.homing_run && self.settled() {
                if self.c.unhomed {
                    // which way an axis counts shows from here on: before, zero was wherever the power came on
                    (self.c.neg, self.c.pos_y) = ([m.x < -1e-3, m.y < -1e-3, m.z < -1e-3], m.y > 1e-3);
                }
                (self.c.homing_run, self.c.unhomed) = (false, false); // (a failed run ends in Alarm)
            }
            self.probe_step();
            self.level_step();
            return;
        }
        self.c.fresh = 0;
        if l.starts_with("error:") {
            self.c.homing_run = false; // homing was refused (door open, homing not set up)
        }
        if self.leveling.is_some() {
            if l.starts_with("[PRB:") {
                if let Some(z) = grbl::probe_hit_z(l) {
                    // touched: the height is where the probe tripped (the bit runs on a little while it brakes);
                    // the next point once the machine has stopped
                    let hit = z * self.unit() - self.st.wco.z;
                    if let Some(lv) = self.leveling.as_mut() {
                        (lv.hit, lv.wait) = (hit, Some(2));
                    }
                } else {
                    self.level_stop(i18n::t("Surface probing stopped: the probe did not touch. Check the probe wire, and that Z zero is on the surface."));
                }
                return;
            }
            if l.starts_with("ALARM:") || l.starts_with("error:") {
                self.level_stop(&crate::i18n::tf("Surface probing stopped: {l}", &[("l", &l)]));
            }
        }
        if self.streamer.on_response(l) {
            if !self.streamer.error().is_empty() {
                self.last_error = crate::i18n::tf("Stopped at {e}", &[("e", &self.streamer.error())]);
                let code: i32 = l.split("error:").nth(1).and_then(|c| c.trim().parse().ok()).unwrap_or(0);
                let why = grbl::error_text(code);
                if !why.is_empty() {
                    self.last_error += &format!(" ({why})");
                }
                self.add_log(self.last_error.clone());
                self.streaming = false;
                self.job_over();
                self.write(&[grbl::HOLD]); // the controller may still have moves queued: hold them
                self.stopped_on_error = true; // …and never resume them: the rejected line is missing from the job
            }
            return;
        }
        let mut q = l.to_string();
        if let Some(code) = l.strip_prefix("ALARM:") {
            let why = grbl::alarm_text(code.trim().parse().unwrap_or(0));
            self.c.last_alarm = code.trim().parse().unwrap_or(0);
            self.c.stop_at = None; // the controller stopped by itself
            (self.c.home_wait, self.c.moved) = (false, false);
            self.c.heard = None; // stock grbl says nothing more after a limit; the next report counts again
            self.stop_arrived();
            if !matches!(self.c.last_alarm, 2 | 4 | 5) {
                self.position_lost(); // a soft limit or a probe that missed stops cleanly; anything else loses steps
            }
            self.st.state = "Alarm".into(); // stock grbl reports nothing more after a limit: Unlock has to work now
            self.c.spindle_on = false;
            self.last_error = format!("ALARM {code}{}", if why.is_empty() { i18n::t(": home or unlock before continuing").to_string() } else { format!(": {why}") });
            if self.streaming {
                self.streaming = false;
                self.streamer.stop();
            }
            self.job_over();
            self.probing = false;
        }
        if let Some(code) = l.strip_prefix("error:") {
            let why = grbl::error_text(code.trim().parse().unwrap_or(0));
            if !why.is_empty() {
                q += &format!(" ({why})");
            }
            if self.probing {
                self.probing = false;
                self.last_error = crate::i18n::tf("Probe failed: {q}", &[("q", &q)]);
            }
        }
        if l.starts_with("[PRB:") && self.probing {
            // [PRB:x,y,z:1] = touched there (machine coordinates); the zero and the lift follow in probe_step
            if let Some(z) = grbl::probe_hit_z(l) {
                (self.c.probe, self.c.probe_hit, self.c.probe_wait) = (2, z * self.unit(), 2);
            } else {
                self.probing = false;
                self.last_error = i18n::t("Probe did not touch the plate: check the plate wire and the distance").into();
            }
        }
        if l.starts_with("Grbl") {
            (self.c.spindle_on, self.c.home_wait, self.c.moved) = (false, false, false);
            // banner = the controller reset: nothing of ours is queued any more
            self.stop_arrived();
            if !std::mem::take(&mut self.c.reset_sent) {
                self.position_lost(); // it restarted by itself: it counts from wherever the machine stands now
            }
            if self.streaming {
                self.last_error = i18n::t("The controller restarted during the job (power dip or USB noise?). The job is stopped: check the machine.").into();
                self.add_log(self.last_error.clone());
            }
            self.probing = false;
            self.leveling = None;
            self.streamer.stop();
            self.streaming = false;
            self.job_over();
            self.send("$$\n");
        }
        if l.contains("'$H'|'$X'") && self.c.last_alarm != 2 {
            self.c.unhomed = true; // locked until homed: Unlock alone doesn't tell it where it is
        }
        if let Some((n, v)) = grbl::parse_setting(l) {
            match n {
                22 => self.c.homing = v != 0.0,
                27 => self.c.pulloff = (v / 25.4).clamp(0.0, 1.0),
                _ => {}
            }
            if n == 13 && (v != 0.0) != self.report_inches {
                // reports read so far were taken in the other unit: put them right until the next one lands
                self.report_inches = v != 0.0;
                let k = if self.report_inches { 25.4 } else { grbl::MM };
                for p in [&mut self.st.mpos, &mut self.st.wco] {
                    *p = Vec3 { x: p.x * k, y: p.y * k, z: p.z * k };
                }
                return;
            }
            if (130..=132).contains(&n) && v > 0.0 {
                // $130-$132 (mm) from the controller = the travel the start check uses
                let inch = v / 25.4;
                match n {
                    130 => self.travel.x = inch,
                    131 => self.travel.y = inch,
                    _ => self.travel.z = inch,
                }
                self.travel_from_controller = true;
                return; // keep the console readable
            }
        }
        if q != "ok" {
            self.add_log(q);
        }
    }

    /// The computer slept, or this program stood still: the machine ran dry in the middle of the cut. It must not go on
    /// by itself when somebody opens the lid hours later.
    fn slept(&mut self, wall: f64) {
        let gap = wall - std::mem::replace(&mut self.c.wall, wall);
        if self.c.wall > gap && gap > 5.0 && self.streaming && !self.hold() && self.streamer.tool_wait().is_none() {
            (self.asleep, self.parked) = (true, true);
            self.write(&[grbl::HOLD]);
            self.add_log(i18n::t(SLEPT));
        }
    }
    /// Stop is on its way: the controller has not shown yet that it got it (2.5 s at most, then `stop_alert`)
    pub fn stopping(&self) -> bool {
        self.connected() && !self.stop_alert && (self.c.stop_at.is_some() || self.c.unsure_at.is_some())
    }
    /// the controller shows that it stopped
    fn stop_arrived(&mut self) {
        self.c.unsure_at = None;
        self.stop_alert = false;
    }

    fn pump(&mut self) {
        // asleep: the machine had run dry and stood idle, and a board may take no hold then: nothing before Resume
        if !self.streaming || self.parked {
            return;
        }
        if let Some(t) = self.tool_wait() {
            if self.tool_said != t {
                self.send("M5\n"); // the post stops it before a change; never leave it to the file
                self.add_log(crate::i18n::tf("Tool change: put in {t}, then touch off Z and press Continue", &[("t", &t)]));
                self.tool_said = t;
            }
            return;
        }
        let chunk = self.streamer.next_chunk();
        if !chunk.is_empty() {
            // until the controller's next report: lines just sent mean it's busy (a stale "Idle" ended short jobs
            // and the restart after a tool change as "finished" while the machine was still moving)
            self.st.state = "Run".into();
        }
        self.send_program(&chunk);
        if self.streamer.done() && self.settled() {
            self.streaming = false;
            self.add_log(crate::i18n::tf("Program finished: {name}", &[("name", &self.program_name)]));
        }
    }

    /// Machine position gone. Without homing the work zeros went with it; with homing they come back once it homes.
    fn position_lost(&mut self) {
        (self.c.unhomed, self.c.homing_run) = (true, false);
        self.height_map = None;
        if !self.c.homing {
            self.zeroed = [false; 3];
        }
    }
    /// machine coordinates mean something: homing is on, and the machine was not just unlocked instead of homed
    /// The job ended by the controller's doing (alarm, restart, a refused line) while it was parked after a sleep:
    /// what was pressed meanwhile waited unseen and would all run at the next Resume. It is thrown away, and the
    /// buttons work again.
    fn job_over(&mut self) {
        if self.parked {
            self.drop_unsent();
        }
        (self.asleep, self.parked) = (false, false);
    }
    fn homed(&self) -> bool {
        self.c.homing && !self.c.unhomed
    }
    /// inches per unit of the controller's reports
    fn unit(&self) -> f64 {
        if self.report_inches { 1.0 } else { grbl::MM }
    }
    /// Idle, and reported so after the last line went out or was answered (a report from before it says nothing:
    /// short jobs ended as "finished" while the machine was only starting)
    fn settled(&self) -> bool {
        self.idle() && self.c.fresh >= 2
    }
    /// The move that takes the bit clear before going sideways. With homing: the top of the machine, the pull-off
    /// short of the switch. Without: machine zero is only where the power came on (maybe with the bit on the
    /// board), so stay in work coordinates and never go down.
    fn lift_line(&self) -> String {
        if self.homed() && !self.c.neg[2] && self.st.mpos.z > 1e-3 {
            // Z counts up from the bottom on this machine: its top is the travel, not 0
            format!("G20 G53 G0 Z{:.4}", (self.travel.z - 0.02).max(self.st.mpos.z))
        } else if self.homed() {
            format!("G20 G53 G0 Z{:.4}", -self.c.pulloff)
        } else {
            let top = if self.program.min.x < 1e299 { self.program.max.z } else { 0.0 };
            format!("G20 G90 G0 Z{:.4}", self.st.wpos().z.max(top).max(0.25))
        }
    }

    /// idle and free for the operator's commands: no program running, or one waiting at a tool change
    fn ready(&self) -> bool {
        self.connected() && (!self.streaming || self.streamer.tool_wait().is_some()) && self.idle() && !self.stopping() && !self.probing && self.leveling.is_none()
    }

    /// the bit to put in, while a program waits at a tool change (M6) with the machine stopped
    pub fn tool_wait(&self) -> Option<String> {
        self.streamer.tool_wait().filter(|_| self.streaming && self.settled()).map(str::to_string)
    }

    /// the new bit is in (and touched off): put the program's units back and carry on
    pub fn continue_after_tool(&mut self) {
        // not `tool_wait()`: right after the operator's own probe or jog the last report is not fresh yet, and what
        // is still moving finishes first anyway (the controller takes lines in order)
        // (not during the touch-plate run either: the job went on with the old bit's Z zero)
        if !self.streaming || self.streamer.tool_wait().is_none() || self.probing {
            return;
        }
        // The operator moved the bit: over to a plate, down onto the board. The program doesn't know: its next move may
        // name only X and Y (at the height it left) or only Z (over the spot it left). So: up, over that spot, back to
        // that height, then its own units, motion word and feed (ours were inches).
        let (st, xy) = self.streamer.program_state();
        let mut t = String::new();
        if xy {
            t += &format!("G20 G90 G0 Z{:.4}\nG0 X{:.4} Y{:.4}\n", self.st.wpos().z.max(st.pos.z).max(0.25), st.pos.x, st.pos.y);
            if st.pos.z > 0.0 {
                t += &format!("G0 Z{:.4}\n", st.pos.z);
            }
        } else if self.program.min.x < 1e299 {
            t += &format!("G20 G90 G0 Z{:.4}\n", self.st.wpos().z.max(st.pos.z).max(0.25));
        }
        t += &format!("{} {}", if st.inches { "G20" } else { "G21" }, if st.absolute { "G90" } else { "G91" });
        if st.feed > 0.0 {
            t += &format!(" F{:.1}", st.feed * if st.inches { 1.0 } else { 25.4 });
        }
        t += if st.motion == 1 { " G1\n" } else { "\n" };
        self.send(&t);
        self.add_log(i18n::t("Tool change done: carrying on"));
        self.tool_said.clear();
        self.streamer.next_tool();
        self.pump();
    }

    /// Outline: the cut's outer box traced at a safe height (above the program's highest point, at least 0.25 in),
    /// then back over the start corner, so the operator sees the job fits the board before anything spins.
    pub fn outline(&mut self) {
        if !self.ready() || self.streaming {
            return;
        }
        let cuts: Vec<_> = self.program.motions.iter().filter(|m| m.kind != MoveType::Rapid && !m.machine_coords).collect();
        if cuts.is_empty() {
            self.last_error = i18n::t("Load a program first: the outline follows its cuts").into();
            return;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for m in &cuts {
            for p in [m.from, m.to] {
                (x0, y0, x1, y1) = (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y));
            }
        }
        let z = self.program.max.z.max(0.25);
        self.spindle_off();
        self.add_log(crate::i18n::tf("Outline: {w} x {h} in at Z {z}", &[("w", &format!("{:.2}", x1 - x0)), ("h", &format!("{:.2}", y1 - y0)), ("z", &format!("{z:.2}"))]));
        self.send(&format!("G20 G90 G0 Z{z:.4}\nG0 X{x0:.4} Y{y0:.4}\nG0 X{x1:.4}\nG0 Y{y1:.4}\nG0 X{x0:.4}\nG0 Y{y0:.4}\n"));
    }

    pub fn home(&mut self) {
        if self.connected() && !self.streaming && !self.stopping() {
            self.send("$H\n");
            self.c.homing_run = true;
            self.last_error.clear();
        }
    }
    pub fn unlock(&mut self) {
        if self.connected() && !self.streaming && !self.stopping() {
            if matches!(self.c.last_alarm, 1 | 2) {
                // after a limit alarm grbl hears nothing but a reset
                self.c.last_alarm = 0;
                self.reset();
                self.add_log(i18n::t("Controller reset after the limit alarm. If it still shows Alarm, press Unlock again, then home."));
                self.last_error.clear();
                return;
            }
            self.send("$X\n");
            self.last_error.clear();
        }
    }
    /// inches, relative
    pub fn jog(&mut self, dx: f64, dy: f64, dz: f64, feed: f64) {
        let busy = self.streaming && self.streamer.tool_wait().is_none(); // jogging is fine at a tool change
        if !self.connected() || busy || self.stopping() || !(self.idle() || self.state() == "Jog") {
            return;
        }
        if self.streamer.room() < 64 {
            return; // jogs still waiting for the controller: never more than its buffer holds
        }
        self.send(&format!("$J=G91 G20 X{dx:.4} Y{dy:.4} Z{dz:.4} F{:.0}\n", feed.max(1.0)));
    }
    pub fn jog_stop(&mut self) {
        self.write(&[grbl::JOG_CANCEL]);
    }
    /// "X", "Y", "Z", "XY", "XYZ"
    pub fn zero_axes(&mut self, axes: &str) {
        if !self.ready() {
            if self.connected() {
                self.add_log(i18n::t("Zero ignored: wait until the machine is Idle"));
            }
            return;
        }
        let axes = axes.to_ascii_uppercase();
        let mut cmd = String::from("G10 L20 P1");
        for (i, a) in ['X', 'Y', 'Z'].into_iter().enumerate() {
            if axes.contains(a) {
                cmd += &format!(" {a}0");
                self.zeroed[i] = true;
            }
        }
        self.send(&format!("{cmd}\n"));
        self.height_map = None; // probed against the zero that was
        self.add_log(crate::i18n::tf("Zeroed {axes}", &[("axes", &axes)]));
    }
    /// Bed leveling: probe an `nx` × `ny` grid over the loaded program's cuts. Between points the probe lifts `clear`
    /// above Z zero; at each it looks down as far as `depth` below Z zero at `feed`. Z zero must be set on the
    /// surface first (the heights are read against it). The result lands in `height_map`.
    pub fn probe_grid(&mut self, nx: usize, ny: usize, clear: f64, depth: f64, feed: f64) {
        if !self.ready() || self.streaming || self.probing || self.leveling.is_some() {
            return;
        }
        let cuts: Vec<_> = self.program.motions.iter().filter(|m| m.kind != MoveType::Rapid && !m.machine_coords).collect();
        if cuts.is_empty() {
            self.last_error = i18n::t("Load a program first: the surface is probed where it cuts").into();
            return;
        }
        if !self.zeroed[2] {
            self.last_error = i18n::t("Set Z zero on the surface first: the heights are measured from it").into();
            return;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for m in &cuts {
            for p in [m.from, m.to] {
                (x0, y0, x1, y1) = (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y));
            }
        }
        if x1 - x0 < 0.1 || y1 - y0 < 0.1 {
            self.last_error = i18n::t("The program's cuts cover too small an area to probe a grid over").into();
            return;
        }
        let (map, pts) = gcarve_core::heightmap::HeightMap::points(x0, y0, x1, y1, nx, ny);
        self.add_log(crate::i18n::tf("Probing the surface: {nx} x {ny} points over {w} x {h} in", &[("nx", &map.nx), ("ny", &map.ny), ("w", &format!("{:.2}", x1 - x0)), ("h", &format!("{:.2}", y1 - y0))]));
        self.last_error.clear();
        self.height_map = None;
        self.spindle_off();
        self.leveling = Some(Leveling { map, pts, i: 0, hit: 0.0, wait: None, clear: clear.max(0.05), depth: depth.max(0.02), feed: feed.max(1.0) });
        self.level_send();
    }
    /// how far the grid probing has come: (points done, of)
    pub fn leveling(&self) -> Option<(usize, usize)> {
        self.leveling.as_ref().map(|l| (l.i, l.pts.len()))
    }
    pub fn level_cancel(&mut self) {
        if self.leveling.is_some() {
            self.stop();
        }
    }
    fn level_stop(&mut self, why: &str) {
        self.leveling = None;
        self.last_error = why.to_string();
        self.add_log(why.to_string());
    }
    /// the moves for the current grid point: up, over, probe down (G20 on every line with inch numbers)
    fn level_send(&mut self) {
        let Some(lv) = self.leveling.as_ref() else { return };
        let (x, y) = lv.pts[lv.i];
        // all absolute: a probe that fails must not leave the controller in relative moves
        let text = format!("G20 G90 G0 Z{:.4}\nG20 G90 G0 X{x:.4} Y{y:.4}\nG20 G90 G38.2 Z{:.4} F{:.1}\n", lv.clear, -lv.depth, lv.feed);
        self.send(&text);
    }
    /// after a status report: a touched point's height is read once the machine stands still, then the next point
    fn level_step(&mut self) {
        let idle = self.idle();
        let Some(lv) = self.leveling.as_mut() else { return };
        let z = lv.hit;
        let Some(w) = lv.wait else { return };
        if !idle {
            return;
        }
        if w > 1 {
            lv.wait = Some(w - 1);
            return;
        }
        let k = lv.map.index(lv.i);
        lv.map.z[k] = z;
        lv.wait = None;
        lv.i += 1;
        if lv.i < lv.pts.len() {
            self.level_send();
            return;
        }
        let lv = self.leveling.take().unwrap();
        self.send(&format!("G20 G90 G0 Z{:.4}\n", lv.clear));
        self.add_log(crate::i18n::tf("Surface probed: {n} points, {r} in between the highest and the lowest", &[("n", &lv.pts.len()), ("r", &format!("{:.3}", lv.map.range()))]));
        self.height_map = Some(lv.map);
    }

    /// Touch plate: probe down up to `max_travel` at `feed`; on contact Z = plate thickness (the plate's top), then lift.
    pub fn probe_z(&mut self, plate: f64, max_travel: f64, feed: f64, lift: f64) {
        if !self.ready() {
            return;
        }
        self.spindle_off();
        self.probing = true;
        self.probe_plate = plate;
        self.probe_lift = lift.max(0.05);
        self.last_error.clear();
        self.add_log(i18n::t("Probing Z…"));
        // G20 on every line with numbers in inches: grbl starts in mm, and a program may have left G21 set
        // absolute: a probe that fails must not leave the controller in relative moves
        self.c.probe = 1;
        self.send(&format!("G20 G90 G38.2 Z{:.4} F{:.1}\n", self.st.wpos().z - max_travel.abs(), feed.max(1.0)));
    }
    /// after a status report: once the machine stands still after the touch, set Z; then (a few reports later, the
    /// zero is written to the controller's memory meanwhile) lift
    fn probe_step(&mut self) {
        if !self.probing || self.c.probe < 2 || !self.idle() {
            return;
        }
        if self.c.probe_wait > 0 {
            self.c.probe_wait -= 1;
            return;
        }
        if self.c.probe == 2 {
            // the bit ran on past the touch while it braked: the plate's top is where it tripped
            let z = self.probe_plate + (self.st.mpos.z - self.c.probe_hit);
            self.send(&format!("G20 G10 L20 P1 Z{z:.4}\n"));
            self.zeroed[2] = true;
            self.height_map = None;
            self.add_log(crate::i18n::tf("Z zeroed by the touch plate (plate {p} in)", &[("p", &self.probe_plate)]));
            (self.c.probe, self.c.probe_wait) = (3, 2);
        } else {
            self.send(&format!("G20 G90 G0 Z{:.4}\n", self.probe_plate + self.probe_lift));
            (self.probing, self.c.probe) = (false, 0);
        }
    }
    /// lift to the top, then to the back-left corner
    pub fn park(&mut self) {
        if !self.ready() {
            return;
        }
        if !self.homed() {
            self.last_error = i18n::t("Park needs homing: without it the machine doesn't know where its corners are").into();
            return;
        }
        // which way an axis counts shows once it has been off zero. Stock grbl: -travel..0, left = -travel, back = 0
        // (the pull-off short of the switch). Counting up: left = 0, back = travel. Not seen yet: 0 is safe in both.
        let t = self.travel;
        let x = if self.c.neg[0] { -(t.x - 0.02) } else { 0.0 };
        let y = if self.c.neg[1] { -self.c.pulloff } else if self.c.pos_y { t.y - 0.02 } else { 0.0 };
        self.send(&format!("{}\nG20 G53 G0 X{x:.3} Y{y:.3}\n", self.lift_line()));
    }
    /// before the bit goes near a plate, a probe wire or somebody's hands
    fn spindle_off(&mut self) {
        self.send("M5\n");
        self.c.spindle_on = false;
    }
    /// M3 at low speed, dwell, then off
    pub fn spindle_warmup(&mut self, rpm: i32, seconds: i32) {
        if self.ready() {
            self.add_log(crate::i18n::tf("Spindle warm-up: {rpm} RPM for {seconds} s", &[("rpm", &rpm), ("seconds", &seconds)]));
            self.send(&format!("M3 S{}\nG4 P{}\nM5\n", rpm.max(1000), seconds.max(1)));
        }
    }
    pub fn spindle(&mut self, on: bool, rpm: i32) {
        if self.connected() && !self.streaming && !self.stopping() {
            self.send(&if on { format!("M3 S{}\n", rpm.max(0)) } else { "M5\n".into() });
            self.c.spindle_on = on;
        }
    }
    /// lift clear, then X0 Y0 (never travel low)
    pub fn go_to_work_zero(&mut self) {
        if self.ready() {
            self.send(&format!("{}\nG90 G0 X0 Y0\n", self.lift_line()));
        }
    }

    pub fn load_program(&mut self, name: &str, text: &str) -> bool {
        if self.streaming {
            self.last_error = i18n::t("Stop the running program first").into();
            return false;
        }
        self.program = parse_program(text, 1000.0);
        self.program_name = name.to_string();
        self.c.notes = file_notes(&self.program.lines);
        if let Some(n) = bad_arc(&self.program.motions) {
            self.c.notes.0.push(crate::i18n::tf("Line {n}: this arc doesn't close. Its end is not the same distance from the center as its start, and a GRBL controller stops there (error 33). Export it again, or with arcs switched off in the post.", &[("n", &n)]));
        }
        if let Some(m) = self.program.motions.iter().find(|m| self.program.lines.get(m.line as usize - 1).is_some_and(|l| gcarve_core::gcode::bare_circle(m, l))) {
            self.c.notes.0.push(crate::i18n::tf("Line {n}: this circle names no end point, and a GRBL controller stops there (error 26). Export it again from the drawing.", &[("n", &m.line)]));
        }
        if let Some(n) = stopped_spindle_cut(&self.program) {
            self.c.notes.0.push(crate::i18n::tf("Line {n} cuts with the spindle off: GCarve Control stops it at a tool change (M6), and the file doesn't start it again on a line after that (M3).", &[("n", &n)]));
        }
        self.height_map = None; // probed for the last program's cuts
        self.stopped_line = None;
        self.streamer.load::<&str>(&[]);
        self.program_rev += 1;
        self.add_log(crate::i18n::tf("Loaded {name}: {lines} lines, {moves} moves", &[("name", &name), ("lines", &self.program.lines.len()), ("moves", &self.program.motions.len())]));
        true
    }

    /// (errors, warnings): errors block Start, warnings need a tick
    pub fn start_check(&self) -> (Vec<String>, Vec<String>) {
        let (mut errors, mut warnings) = (Vec::new(), Vec::new());
        let p = &self.program;
        let conn = self.connected();
        if !conn {
            errors.push(i18n::t("Not connected to a machine.").to_string());
        }
        if self.streaming {
            errors.push(i18n::t("A program is already running.").into());
        }
        if conn && self.alarm() {
            errors.push(i18n::t("The machine is in alarm: Home (or Unlock) first.").into());
        } else if conn && (!self.idle() || self.stopping() || self.probing || self.leveling.is_some()) {
            errors.push(crate::i18n::tf("The machine is busy ({state}): wait for Idle.", &[("state", &self.state())]));
        }
        if p.lines.is_empty() {
            errors.push(i18n::t("No program loaded.").into());
        }
        if let Some(first) = p.errors.first() {
            let tap = if self.program_name.to_ascii_lowercase().ends_with(".tap") { i18n::t(" This looks like a WinCNC file: export it with a GRBL post.") } else { "" };
            errors.push(crate::i18n::tf("The program has {n} line(s) this controller can't run ({first}).{tap}", &[("n", &p.errors.len()), ("first", &first), ("tap", &tap)]));
        }
        if p.motions.iter().any(|m| m.kind != MoveType::Rapid && !m.machine_coords && m.from.z.min(m.to.z) < 0.0 && !m.spindle_on) {
            errors.push(i18n::t("The program cuts below Z0 with the spindle off (no M3 before the cut).").into());
        }
        if cfg!(target_arch = "wasm32") {
            warnings.push(i18n::t("In the browser, closing or reloading this tab does not stop the machine: the spindle keeps turning. Press Stop first.").into());
        }
        errors.extend(self.c.notes.0.iter().cloned());
        warnings.extend(self.c.notes.1.iter().cloned());
        let has = p.min.x < 1e299;
        if has && conn && self.c.homing && self.c.unhomed {
            warnings.push(i18n::t("The machine was unlocked without homing, so it doesn't know where it is: home it, or make sure the job fits from this work zero.").into());
        } else if has && conn && !self.c.homing {
            warnings.push(i18n::t("Homing is off, so the machine doesn't know where its travel ends: make sure the job fits from this work zero.").into());
        } else if has && conn {
            // the whole program must fit the machine travel from the current work zero
            let w = self.st.wco;
            let (lo, hi, t) = (Vec3 { x: p.min.x + w.x, y: p.min.y + w.y, z: p.min.z + w.z }, Vec3 { x: p.max.x + w.x, y: p.max.y + w.y, z: p.max.z + w.z }, self.travel);
            // which way an axis counts from home, once it has shown it: without that a job on the wrong side of home passed
            let m = self.st.mpos;
            let way = |i: usize, at: f64, up: bool| if self.c.neg[i] { (!up && at < -1e-3).then_some(false) } else { (up || at > 1e-3).then_some(true) };
            let (x, y, z) = (way(0, m.x, false), way(1, m.y, self.c.pos_y), way(2, m.z, false));
            if !(fits(lo.x, hi.x, t.x, x) && fits(lo.y, hi.y, t.y, y) && fits(lo.z, hi.z, t.z, z)) {
                errors.push(crate::i18n::tf("The program goes outside the machine travel from this work zero ({range} in machine coordinates).", &[("range", &format!("X {:.2}..{:.2}, Y {:.2}..{:.2}, Z {:.2}..{:.2}", lo.x, hi.x, lo.y, hi.y, lo.z, hi.z))]));
            }
        }
        if conn && !self.travel_from_controller {
            warnings.push(crate::i18n::tf("The controller didn't report its travel ($130-$132): using the machine settings ({size} in).", &[("size", &format!("{:.1} x {:.1} x {:.1}", self.travel.x, self.travel.y, self.travel.z))]));
        }
        if conn && !self.work_zero_set() {
            warnings.push(i18n::t("X, Y and Z zero were not all set since connecting: make sure the current work zero is right.").into());
        }
        if !p.lines.is_empty() && !p.spindle_off_at_end {
            warnings.push(i18n::t("The program does not turn the spindle off at the end: GCarve Control will send M5 after it.").into());
        }
        if has && p.min.z < -1.5 {
            warnings.push(crate::i18n::tf("The program cuts {d} in deep: check the bit and the material.", &[("d", &format!("{:.3}", -p.min.z))]));
        }
        (errors, warnings)
    }

    /// grbl takes 16 blocks ahead of the cut, grblHAL 35 or more: back up past them so nothing is skipped. Blocks, not
    /// lines: comments and empty lines never reach the planner
    /// (never to before the last bit change that was done: the bit in the machine now is not the one those lines are for)
    pub fn suggested_resume_line(&self) -> i32 {
        let at = self.progress_line();
        let change = |l: &String| grbl::is_tool_change(&grbl::clean_line(l));
        if self.streamer.tool_wait().is_some() {
            // stopped at the question for the next bit: from that change on, which asks for it again
            if let Some(k) = self.program.lines.iter().skip(at.max(0) as usize).position(change) {
                return at.max(0) + k as i32 + 1;
            }
        }
        let change = self.program.lines.iter().take(at.max(0) as usize).rposition(change).map_or(0, |i| i as i32 + 2);
        let blocks = |l: &String| !grbl::clean_line(l).is_empty();
        let back = self.program.lines.iter().take(at.max(0) as usize).enumerate().rev().filter(|(_, l)| blocks(l)).nth(49).map_or(1, |(i, _)| i as i32 + 1);
        back.max(change).max(1)
    }
    /// The bit line `n` was made for, as the program names it at the change before it (None: the program names none)
    pub fn bit_for_line(&self, n: usize) -> Option<String> {
        let (mut note, mut tool, mut bit) = (String::new(), String::new(), None);
        for l in self.program.lines.iter().take(n) {
            if let Some(a) = l.find('(') {
                note = l[a + 1..].split(')').next().unwrap_or("").trim().to_string();
            }
            let c = grbl::clean_line(l);
            if let Some(k) = c.find('T') {
                tool = c[k..].chars().take_while(|c| *c == 'T' || c.is_ascii_digit()).collect();
            }
            if grbl::is_tool_change(&c) {
                bit = Some(format!("{tool} {note}").trim().to_string());
            }
        }
        bit
    }

    /// `from_line` > 1: resume there (safe re-entry, grbl::resume_preamble)
    pub fn start(&mut self, from_line: usize) -> bool {
        if let Some(e) = self.start_check().0.into_iter().next() {
            self.last_error = e;
            return false;
        }
        let mut lines = self.program.lines.clone();
        self.run_base = Some(0);
        if let (true, Some(map)) = (self.level_on, &self.height_map) {
            if from_line > 1 {
                self.last_error = i18n::t("With Follow the surface on, start from the beginning (or switch it off to start from a line)").into();
                return false;
            }
            // pieces of half a grid square at most, so the cut bends at every probed line
            match gcarve_core::heightmap::level_program(&self.program, map, (map.dx.abs().min(map.dy.abs()) / 2.0).clamp(0.05, 1.0)) {
                Ok(l) => lines = l,
                Err(e) => {
                    self.last_error = crate::i18n::tf("Follow the surface: {e}", &[("e", &e)]);
                    return false;
                }
            }
            self.run_base = None; // the cut is split into pieces: no line-for-line map back to the file
            self.add_log(crate::i18n::tf("Following the probed surface ({r} in of rise and fall)", &[("r", &format!("{:.3}", map.range()))]));
        }
        if from_line > 1 {
            lines = grbl::resume_preamble(&self.program.lines, from_line, 20.0, &self.lift_line());
            if lines.is_empty() {
                self.last_error = crate::i18n::tf("Can't resume at line {from_line}: from the lines before it GCarve can't tell for certain where the bit was or how fast it turned (the program sets its own zero, uses relative steps or machine coordinates, or names no X, Y or spindle speed). Start from an earlier line, or from the beginning.", &[("from_line", &from_line)]);
                return false;
            }
            // the file's lines from `from_line` on follow the preamble one for one
            self.run_base = Some(from_line as i32 - 1 - (lines.len() - (self.program.lines.len() - from_line + 1)) as i32);
            self.add_log(crate::i18n::tf("Resuming at line {from_line}", &[("from_line", &from_line)]));
        }
        if !self.program.spindle_off_at_end {
            lines.push("M5".into()); // safety: the spindle always stops after the program
        }
        if from_line <= 1 {
            // the state the file was read and checked in: the controller wakes in mm, and our own buttons leave inches
            self.send("G20 G90\n");
        }
        self.streamer.load(&lines);
        self.streamer.start();
        self.streaming = true;
        self.stopped_on_error = false;
        self.stopped_line = None;
        self.last_error.clear();
        self.add_log(crate::i18n::tf("Started {name}", &[("name", &self.program_name)]));
        self.pump();
        true
    }

    pub fn pause(&mut self) {
        if self.connected() {
            self.write(&[grbl::HOLD]);
            self.add_log(i18n::t("Feed hold"));
        }
    }
    pub fn resume(&mut self) {
        if self.stopped_on_error {
            self.add_log(i18n::t("A line was rejected: Resume would run the moves after it without it. Press Stop, fix the file, then start again (or from a line)"));
            return;
        }
        if self.connected() && self.c.stop_at.is_none() {
            (self.asleep, self.parked) = (false, false);
            self.write(&[grbl::RESUME]);
            self.add_log(i18n::t("Resume"));
        }
    }
    /// Something moves or turns: a job, a hold, a jog, homing, a probe, or the spindle switched on by hand. (The report
    /// says nothing of the spindle on some boards: what was asked for counts as well.)
    pub fn active(&self) -> bool {
        self.connected() && (self.streaming || self.hold() || self.c.moved || self.probing || self.leveling.is_some() || self.c.spindle_on || self.st.rpm > 0.0 || ["Run", "Jog", "Home"].iter().any(|s| self.st.state.starts_with(s)))
    }

    /// a Stop went through: whatever the board reports, nothing we started turns any more
    pub fn spindle_seen_off(&mut self) {
        (self.c.spindle_on, self.c.moved) = (false, false);
        self.st.rpm = 0.0;
    }
    pub fn note(&mut self, text: &str) {
        self.add_log(text.to_string());
    }

    /// The program is going away (window closed, quit): a running job is stopped the same way, or the controller cuts
    /// what it has and then stands in the wood with the spindle turning.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn shut_down(&mut self, now: impl Fn() -> f64) {
        if !self.connected() || !(self.active() || self.c.stop_at.is_some()) {
            return;
        }
        self.c.now = now();
        self.stop();
        // until the machine shows that it stopped (its first word after the reset), 3 s at most
        let end = now() + 3.0;
        while now() < end {
            self.update(now());
            if !self.connected() || self.c.stop_at.is_none() && self.c.unsure_at.is_none() && !self.c.reset_sent && self.outbox_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        std::thread::sleep(std::time::Duration::from_millis(50)); // the last byte leaves the port
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn outbox_empty(&self) -> bool {
        !self.stuck()
    }
    /// feed hold + soft reset: motion and spindle stop, queue cleared
    pub fn stop(&mut self) {
        if !self.connected() {
            return;
        }
        // hold first; the reset follows once it stands still (update): a reset while moving loses steps and the
        // zero with them (ALARM:3). Nothing moving = reset at once.
        let again = self.suggested_resume_line() as usize; // before the streamer forgets where it stands
        (self.asleep, self.parked) = (false, false);
        self.drop_unsent();
        let homing = status_is(&self.st.state, "Home"); // grbl takes no hold and answers nothing while it homes, but it takes the reset
        self.write(&[grbl::HOLD]);
        self.c.unsure_at.get_or_insert(self.c.now + if homing { 2.5 } else { 1.0 });
        if homing || self.idle() || self.alarm() || self.st.state == "Hold:0" {
            self.reset(); // (homing: there is no position to lose yet)
        } else {
            self.c.stop_at.get_or_insert(self.c.now + 1.5); // pressed again: not later
        }
        (self.probing, self.c.probe) = (false, 0);
        self.streamer.stop();
        self.stopped_on_error = false;
        if self.leveling.take().is_some() {
            self.add_log(i18n::t("Surface probing stopped by the operator"));
        }
        if self.streaming {
            self.add_log(i18n::t("Stopped by the operator"));
            if self.run_base.is_some() && self.progress_line() > 0 {
                self.stopped_line = Some(again).filter(|n| *n > 1); // (from the top: that is Start)
            }
        }
        self.streaming = false;
    }
    /// +1 / -1 = +-10 %, 0 = 100 %
    pub fn override_feed(&mut self, step: i32) {
        self.write(&[match step.signum() {
            1 => grbl::FEED_PLUS_10,
            -1 => grbl::FEED_MINUS_10,
            _ => grbl::FEED_100,
        }]);
    }
    /// 100, 50 or 25 %
    pub fn override_rapid(&mut self, pct: i32) {
        self.write(&[match pct {
            25 => grbl::RAPID_25,
            50 => grbl::RAPID_50,
            _ => grbl::RAPID_100,
        }]);
    }
    /// +1 / -1 = +-10 %, 0 = 100 %
    pub fn override_spindle(&mut self, step: i32) {
        self.write(&[match step.signum() {
            1 => grbl::SPINDLE_PLUS_10,
            -1 => grbl::SPINDLE_MINUS_10,
            _ => grbl::SPINDLE_100,
        }]);
    }
    /// MDI
    pub fn send_command(&mut self, line: &str) {
        let l = line.trim();
        if !self.connected() || self.stopping() || (self.streaming && self.tool_wait().is_none()) || l.is_empty() {
            return;
        }
        if !l.is_ascii() {
            // a controller takes every byte from 0x80 up as a command of its own, at once: "ń" holds the safety
            // door's, "à" the coolant's, "ё" feed +10 %
            self.add_log(i18n::t("Not sent: a command has plain letters, digits and signs only (no accents)").to_string());
            return;
        }
        self.add_log(format!("> {l}"));
        let word = l.to_ascii_uppercase().replace(' ', "");
        self.c.homing_run |= word == "$H"; // ($HELP, or one axis with $HX, homes nothing)
        if has_code(&word, 'M', &[3, 4]) {
            self.c.spindle_on = true;
        } else if has_code(&word, 'M', &[5]) {
            self.c.spindle_on = false;
        }
        if word.starts_with('$') && word.contains('=') {
            self.c.ask_settings = Some(self.c.now + 0.5); // what the controller made of it is read back, not taken as typed
        }
        if ["G10", "G92", "G54", "G55", "G56", "G57", "G58", "G59"].iter().any(|g| word.contains(g)) {
            self.height_map = None; // the zero it was probed against may have moved
        }
        self.send(&format!("{l}\n"));
    }
    /// the simulator, for tests and the screenshot demo
#[cfg(test)]
    pub fn sim(&mut self) -> Option<&mut GrblSim> {
        match &mut self.transport {
            Some(Transport::Sim(s)) => Some(s),
            _ => None,
        }
    }
    #[cfg(test)]
    pub fn streamed_total(&self) -> usize {
        self.streamer.total()
    }
}

/// `letter` with one of these numbers in a line without blanks ("M3S8000" has M3, not M30)
fn has_code(line: &str, letter: char, codes: &[u32]) -> bool {
    line.match_indices(letter).any(|(k, _)| {
        let d: String = line[k + 1..].chars().take_while(char::is_ascii_digit).collect();
        d.parse::<u32>().is_ok_and(|n| codes.contains(&n))
    })
}

fn wall_clock() -> f64 {
    #[cfg(target_arch = "wasm32")]
    return js_sys::Date::now() / 1000.0;
    #[cfg(not(target_arch = "wasm32"))]
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// how many single-byte commands stand at the front of the outbox
#[cfg(not(target_arch = "wasm32"))]
fn commands_first(outbox: &[u8]) -> usize {
    outbox.iter().take_while(|&&b| matches!(b, b'?' | b'!' | b'~' | grbl::RESET | 0x80..)).count()
}

/// how much of the outbox may go out now: after a sleep only the commands, the job's lines wait for Resume
#[cfg(not(target_arch = "wasm32"))]
fn sendable(outbox: &[u8], parked: bool) -> usize {
    if parked { commands_first(outbox) } else { outbox.len() }
}

/// Behind what waits, or (`ahead`) before its lines, in the order the single-byte commands were given: a hold after a
/// resume must stay after it.
#[cfg(not(target_arch = "wasm32"))]
fn queue_out(outbox: &mut Vec<u8>, bytes: &[u8], ahead: bool) {
    let at = if ahead { commands_first(outbox) } else { outbox.len() };
    outbox.splice(at..at, bytes.iter().copied());
}

/// As much of the outbox as the port takes now. A full port is only busy; any other error means it is gone.
#[cfg(all(feature = "serial", not(target_arch = "wasm32")))]
fn pump_out(port: &mut Box<dyn serialport::SerialPort>, outbox: &mut Vec<u8>, parked: bool) -> std::io::Result<()> {
    use std::io::{ErrorKind, Write};
    loop {
        let n = sendable(outbox, parked);
        if n == 0 {
            break;
        }
        match port.write(&outbox[..n]) {
            Ok(0) => break,
            Ok(k) => drop(outbox.drain(..k)),
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted) => break,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Mac and Linux: a write to a nearly full port waits until every byte has found room, for ever if the machine takes
/// nothing, and Stop waits with it. From here on the port takes what fits (Windows: the port's timeout does that).
#[cfg(all(feature = "serial", unix))]
fn never_block(port: &mut serialport::TTYPort) {
    use std::os::fd::AsRawFd;
    let _ = serialport::SerialPort::set_timeout(port, std::time::Duration::ZERO); // and never wait for room either
    // SAFETY: plain flag calls on a descriptor that `port` keeps open
    unsafe {
        let fd = port.as_raw_fd();
        libc::fcntl(fd, libc::F_SETFL, libc::fcntl(fd, libc::F_GETFL) | libc::O_NONBLOCK);
    }
}
#[cfg(all(feature = "serial", windows))]
fn never_block(_: &mut serialport::COMPort) {}

/// What a GRBL controller would refuse part-way through the job, found when the file is loaded: (errors, warnings).
fn file_notes(lines: &[String]) -> (Vec<String>, Vec<String>) {
    let (mut errors, mut warnings, mut unit, mut m7) = (Vec::new(), Vec::new(), false, false);
    for (i, l) in lines.iter().enumerate() {
        if errors.len() >= 3 {
            break;
        }
        if grbl::clean_line(l).len() > 79 {
            errors.push(format!("Line {} is longer than the 79 characters a GRBL controller takes.", i + 1));
        }
        for (c, v) in gcarve_core::heightmap::words(l) {
            let n = v.parse::<f64>().unwrap_or(-1.0);
            match c {
                'G' if n == 20.0 || n == 21.0 => unit = true,
                'G' if n == 41.0 || n == 42.0 || n == 64.0 => errors.push(format!("Line {} uses G{n}: GRBL controllers refuse it and the job would stop there. Export with a GRBL post.", i + 1)),
                'M' if n == 7.0 => m7 = true,
                _ => {}
            }
        }
    }
    if !unit && !lines.is_empty() {
        warnings.push(i18n::t("The file doesn't say inches (G20) or millimeters (G21): it runs as inches, the way the preview shows it.").into());
    }
    if m7 {
        warnings.push(i18n::t("The file switches mist on (M7): many GRBL boards refuse that and the job would stop there.").into());
    }
    (errors, warnings)
}

/// The line of the first cut below Z0 after a tool change with no M3 / M4 on a line in between. Control sends M5 at the
/// change and leaves the whole M6 line out, an M3 on it included.
fn stopped_spindle_cut(p: &GProgram) -> Option<i32> {
    let (mut off, mut k) = (false, 0);
    for (i, l) in p.lines.iter().enumerate() {
        if grbl::is_tool_change(&grbl::clean_line(l)) {
            off = true;
        } else if off {
            off = !gcarve_core::heightmap::words(l).iter().any(|(c, v)| *c == 'M' && matches!(v.parse::<f64>(), Ok(n) if n == 3.0 || n == 4.0));
        }
        while let Some(m) = p.motions.get(k).filter(|m| m.line <= i as i32 + 1) {
            if off && m.kind != MoveType::Rapid && !m.machine_coords && m.from.z.min(m.to.z) < 0.0 {
                return Some(m.line);
            }
            k += 1;
        }
    }
    None
}

/// The line of the first arc a GRBL controller would refuse as "invalid target" (error:33): the end's
/// distance from the centre differs from the start's by more than 0.005 mm and by more than 0.5 mm or 0.1 % of the
/// radius (grbl's gcode.c). Files rounded to too few decimals do this.
fn bad_arc(motions: &[gcarve_core::gcode::GMotion]) -> Option<i32> {
    for m in motions.iter().filter(|m| matches!(m.kind, MoveType::ArcCw | MoveType::ArcCcw)) {
        let r0 = m.i.hypot(m.j);
        let r1 = (m.to.x - m.from.x - m.i).hypot(m.to.y - m.from.y - m.j);
        let d = (r0 - r1).abs() * 25.4; // mm
        if d > 0.005 && (d > 0.5 || d > 0.001 * r0 * 25.4) {
            return Some(m.line);
        }
    }
    None
}

/// One axis of the start check: the span must lie in the machine's travel, which runs 0..travel on some
/// controllers and -travel..0 on others (stock grbl after homing, e.g. FoxAlien; ticket 2026-11-12).
/// `up`: the axis counts up from home (Some(false): down, None: not known yet, either will do)
fn fits(lo: f64, hi: f64, travel: f64, up: Option<bool>) -> bool {
    const E: f64 = 1e-4;
    (up != Some(false) && lo >= -E && hi <= travel + E) || (up != Some(true) && lo >= -travel - E && hi <= E)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// run the link's frame loop on a fake clock until `done` (or the budget runs out)
    fn run(l: &mut Link, t: &mut f64, done: impl Fn(&Link) -> bool) {
        for _ in 0..100_000 {
            *t += 0.05;
            l.update(*t);
            if done(l) {
                return;
            }
        }
        panic!("timed out: state {} err '{}'\n{}", l.state(), l.last_error, l.log.join("\n"));
    }
    fn settle(l: &mut Link, t: &mut f64) {
        for _ in 0..3 {
            *t += 0.05;
            l.update(*t);
        }
        run(l, t, |l| l.idle() || l.alarm());
    }

    /// Bed leveling: a tilted board is probed on a grid over the program's cuts, and the program then runs following it.
    #[test]
    fn a_tilted_surface_is_probed_on_a_grid_and_the_program_follows_it() {
        let mut l = Link::default();
        let mut t = 0.0;
        assert!(l.load_program("engrave.nc", "G90 G20\nM3 S10000\nG0 X0 Y0 Z0.2\nG1 Z-0.01 F20\nG1 X2 Y1 F40\nG0 Z0.5\nM5\n"));
        l.connect_sim();
        settle(&mut l, &mut t);
        l.home();
        settle(&mut l, &mut t);
        l.probe_grid(3, 2, 0.2, 1.0, 20.0);
        assert!(l.leveling().is_none() && l.last_error.contains("Z zero"), "not before Z is zeroed: {}", l.last_error);
        l.jog(10.0, 10.0, -3.0, 3000.0);
        settle(&mut l, &mut t);
        l.zero_axes("XYZ");
        settle(&mut l, &mut t);
        // the board: 0.5 in under the bit here, rising 0.01 in per inch of X
        let m = l.st.mpos;
        l.sim().unwrap().set_probe_tilt(0.01, 0.0);
        l.sim().unwrap().set_probe_z(m.z - 0.5 - 0.01 * m.x);
        l.probe_grid(3, 2, 0.2, 1.0, 20.0);
        assert_eq!(l.leveling(), Some((0, 6)));
        run(&mut l, &mut t, |l| l.leveling().is_none());
        assert!(l.last_error.is_empty(), "{}", l.last_error);
        let map = l.height_map.clone().expect("a map");
        assert!((map.at(0.0, 0.0) + 0.5).abs() < 2e-3 && (map.at(2.0, 1.0) + 0.48).abs() < 2e-3 && (map.range() - 0.02).abs() < 2e-3, "{map:?}");
        settle(&mut l, &mut t);
        // run following it: the deepest the bit goes is 0.01 under the surface at each end, not the flat -0.01
        l.level_on = true;
        assert!(l.start(1), "{}", l.last_error);
        let mut low = f64::MAX;
        for _ in 0..100_000 {
            t += 0.05;
            l.update(t);
            low = low.min(l.st.wpos().z);
            if !l.streaming {
                break;
            }
        }
        assert!(l.last_error.is_empty(), "{}", l.last_error);
        assert!((low + 0.51).abs() < 3e-3, "deepest at the low end of the board: {low}");
        assert!(l.log.iter().any(|s| s.starts_with("Following the probed surface")), "{}", l.log.join("\n"));
        // a new program forgets the map
        assert!(l.load_program("other.nc", "G90 G20\nG0 X1\nM5\n") && l.height_map.is_none());
    }

    /// A two-bit job in one file (Send to Control): it stops at the M6 with the spindle off, the operator re-probes Z
    /// (in inches although the program runs in mm), Continue puts the program's mm back and the job finishes.
    #[test]
    fn a_tool_change_waits_for_the_new_bit_and_keeps_the_programs_units() {
        let mut l = Link::default();
        let mut t = 0.0;
        let prog = "G90 G21\nM3 S18000\nG0 X0 Y0 Z5\nG1 Z-2 F500\nG1 X50 F1000\nG0 Z20\n(1/8 End Mill)\nM5\nG0 Z20\nT2 M6\nM3 S16000\nG4 P1\nG0 X10 Y10 Z5\nG1 Z-1 F300\nG1 X40 F800\nG0 Z20\nM5\nM30\n";
        assert!(l.load_program("two-bits.nc", prog));
        l.connect_sim();
        settle(&mut l, &mut t);
        l.home();
        settle(&mut l, &mut t);
        l.jog(10.0, 10.0, -3.0, 3000.0);
        settle(&mut l, &mut t);
        l.zero_axes("XYZ");
        settle(&mut l, &mut t);
        l.jog(0.0, 0.0, 1.0, 3000.0);
        settle(&mut l, &mut t);
        // Outline: round the cuts' box (X 0..50 mm, Y 0..10 mm) above the highest point (Z 20 mm), back at the corner
        l.outline();
        let mut far = 0.0_f64;
        for _ in 0..400 {
            t += 0.05;
            l.update(t);
            far = far.max(l.st.wpos().x);
        }
        let w = l.st.wpos();
        assert!((far - 50.0 / 25.4).abs() < 1e-3 && w.x.abs() < 1e-3 && w.y.abs() < 1e-3 && (w.z - 20.0 / 25.4).abs() < 1e-3, "outline: far {far} end {w:?}");
        assert!(l.start(1));
        run(&mut l, &mut t, |l| l.tool_wait().is_some());
        assert_eq!(l.tool_wait().as_deref(), Some("T2: 1/8 End Mill"));
        settle(&mut l, &mut t);
        assert!(!l.sim().unwrap().spindle_on(), "spindle off at the change");
        // the job outline / jog / probe work while it waits; probe with a 0.5 in plate: Z must read 0.5 in, not 0.5 mm
        let z_mm = l.st.mpos.z;
        l.sim().unwrap().set_probe_z(z_mm - 1.0); // plate top 1 in below the bit
        l.probe_z(0.5, 2.0, 10.0, 0.2);
        run(&mut l, &mut t, |l| !l.probing);
        settle(&mut l, &mut t);
        assert!((l.st.wco.z - (z_mm - 1.0 - 0.5)).abs() < 1e-3, "plate read in inches: wco z {} (bit at {z_mm})", l.st.wco.z);
        l.continue_after_tool();
        run(&mut l, &mut t, |l| !l.streaming);
        assert!(l.last_error.is_empty(), "{}", l.last_error);
        // the second bit cut in mm again: 40 mm = 1.575 in along X from X 10 mm
        assert!(l.log.iter().any(|s| s.starts_with("Program finished")), "{}", l.log.join("\n"));
        assert!((l.st.wpos().x - 40.0 / 25.4).abs() < 1e-3, "x {}\n{}", l.st.wpos().x, l.log.join("\n"));
        assert_eq!(l.log.iter().filter(|s| s.starts_with("Tool change: put in")).count(), 1, "announced once");
    }

    /// The new bit was touched off by hand: it stands on the board at Z0. Continue has to lift before anything goes
    /// sideways (the lift the program made before the change was for the old bit and place), and come back over the
    /// spot the program left.
    #[test]
    fn after_a_tool_change_the_bit_lifts_before_it_goes_sideways() {
        let mut l = Link::default();
        let mut t = 0.0;
        // the second bit's first move names only X and Y, as GCarve's own files do
        let prog = "G90 G21\nM3 S18000\nG0 Z5\nG0 X10 Y10\nG1 Z-2 F500\nG1 X50 F1000\nG0 Z20\nM5\nG0 Z20\nT2 M6\nM3 S16000\nG0 X80 Y40\nG0 Z5\nG1 Z-1 F300\nG1 X90 F800\nG0 Z20\nM5\nM30\n";
        assert!(l.load_program("two-bits.nc", prog));
        l.connect_sim();
        settle(&mut l, &mut t);
        l.home();
        settle(&mut l, &mut t);
        l.jog(10.0, 10.0, -3.0, 3000.0);
        settle(&mut l, &mut t);
        l.zero_axes("XYZ");
        settle(&mut l, &mut t);
        assert!(l.start(1), "{}", l.last_error);
        run(&mut l, &mut t, |l| l.tool_wait().is_some());
        settle(&mut l, &mut t);
        l.jog(-1.0, -0.5, -1.2, 3000.0); // over to a flat spot, down onto the board
        settle(&mut l, &mut t);
        l.zero_axes("Z");
        settle(&mut l, &mut t);
        assert!(l.st.wpos().z.abs() < 1e-3);
        let mut last = l.st.wpos();
        l.continue_after_tool();
        for _ in 0..100_000 {
            t += 0.01;
            l.update(t);
            let w = l.st.wpos();
            let sideways = (w.x - last.x).hypot(w.y - last.y) > 1e-3;
            let cutting = w.x > 79.9 / 25.4;
            assert!(!sideways || cutting || w.z.min(last.z) > 0.1, "dragged over the board at Z {} from {last:?} to {w:?}", w.z);
            last = w;
            if !l.streaming {
                break;
            }
        }
        assert!(l.last_error.is_empty() && !l.streaming, "{}", l.last_error);
    }

    /// Control stops the spindle at every tool change and drops the whole M6 line: a file that doesn't start it again
    /// on a later line would cut with a standing bit.
    #[test]
    fn a_file_that_leaves_the_spindle_off_after_a_tool_change_does_not_start() {
        for (change, bad) in [("T2 M6\n", true), ("T2 M6 M3 S9000\n", true), ("T2 M6\nM3 S9000\n", false)] {
            let mut l = Link::default();
            l.load_program("a.nc", &format!("G20 G90\nM3 S9000\nG0 Z1\nG0 X0 Y0\nG1 Z-0.1 F20\nG0 Z1\n{change}G0 X1 Y1\nG1 Z-0.1 F20\nG0 Z1\nM5\n"));
            assert_eq!(l.start_check().0.iter().any(|e| e.contains("tool change")), bad, "{change:?}: {:?}", l.start_check().0);
        }
    }

    /// Hunt before 1.0 (2026-12-25).
    #[test]
    fn what_the_operator_cannot_mean_is_not_sent() {
        let mut l = Link { transport: Some(Transport::Sim(Box::default())), ..Link::default() };
        // "ń" is C5 84 on the wire: 0x84 is grbl's safety door, taken at once from anywhere in a line
        let before = l.log.len();
        l.send_command("G0 X1 (ń)");
        assert!(l.log[before..].iter().any(|s| s.contains("Not sent")) && !l.log[before..].iter().any(|s| s.starts_with("> ")), "{:?}", &l.log[before..]);
        l.send_command("G0 X1");
        assert!(l.log.iter().any(|s| s == "> G0 X1"));
        // parked after a sleep, then the board alarms: the job is over, nothing waits for a Resume any more
        (l.streaming, l.parked, l.asleep) = (true, true, true);
        l.handle_line("ALARM:1");
        assert!(!l.streaming && !l.parked && !l.asleep);
        (l.streaming, l.parked, l.asleep) = (true, true, true);
        l.handle_line("Grbl 1.1h ['$' for help]");
        assert!(!l.streaming && !l.parked && !l.asleep);
    }

    /// Continue during the touch-plate run restarted the job before the new bit's Z zero was set.
    #[test]
    fn continue_waits_for_the_touch_plate() {
        let mut l = Link::default();
        let mut t = 0.0;
        assert!(l.load_program("two-bits.nc", "G90 G21\nM3 S18000\nG0 X0 Y0 Z5\nG1 Z-2 F500\nG0 Z20\n(1/8 End Mill)\nM5\nT2 M6\nM3 S16000\nG0 X10 Y10 Z5\nG0 Z20\nM5\nM30\n"));
        l.connect_sim();
        settle(&mut l, &mut t);
        l.home();
        settle(&mut l, &mut t);
        l.jog(10.0, 10.0, -3.0, 3000.0);
        settle(&mut l, &mut t);
        l.zero_axes("XYZ");
        settle(&mut l, &mut t);
        assert!(l.start(1));
        run(&mut l, &mut t, |l| l.tool_wait().is_some());
        settle(&mut l, &mut t);
        l.probing = true;
        l.continue_after_tool();
        assert!(l.streamer.tool_wait().is_some(), "still waiting while the probe runs");
        l.probing = false;
        l.continue_after_tool();
        assert!(l.streamer.tool_wait().is_none());
    }

    /// $22=1 only says the machine CAN home. Unlocked instead of homed, machine zero is where the power came on.
    #[test]
    fn unlocked_without_homing_machine_coordinates_are_not_used() {
        let mut l = Link { transport: Some(Transport::Sim(Box::default())), ..Link::default() };
        l.travel = Vec3 { x: 15.8, y: 15.8, z: 3.7 };
        for s in ["Grbl 1.1h ['$' for help]", "[MSG:'$H'|'$X' to unlock]", "$22=1", "$27=1.000", "ok", "<Alarm|MPos:0.000,0.000,0.000|WCO:0.000,0.000,0.000>"] {
            l.handle_line(s);
        }
        l.unlock();
        l.handle_line("ok");
        l.handle_line("<Idle|MPos:0.000,0.000,50.800|WCO:0.000,0.000,0.000>"); // jogged 2 in up
        assert_eq!(l.lift_line(), "G20 G90 G0 Z2.0000", "not machine Z: that is an unknown place");
        l.park();
        assert!(l.last_error.contains("homing"), "{}", l.last_error);
        l.load_program("a.nc", "G20\nM3 S9000\nG1 X1 Z-0.1 F10\nM5\n");
        let (e, w) = l.start_check();
        assert!(w.iter().any(|w| w.contains("home")), "{e:?} {w:?}");
        // homed: machine coordinates count again; a soft limit alarm keeps the position, a hard limit loses it
        l.home();
        l.handle_line("<Idle|MPos:0.000,0.000,50.800>"); // asked for before $H went out
        assert!(!l.lift_line().contains("G53"));
        l.handle_line("ok");
        for _ in 0..2 {
            l.handle_line("<Idle|MPos:-1.000,-1.000,-1.000>");
        }
        assert!(l.lift_line().contains("G53"), "{}", l.lift_line());
        for (alarm, known) in [("ALARM:2", true), ("ALARM:1", false)] {
            l.handle_line(alarm);
            l.handle_line("[MSG:'$H'|'$X' to unlock]");
            assert_eq!(l.lift_line().contains("G53"), known, "{alarm}");
        }
    }

    /// A machine without homing that restarts (power dip) counts from where it stands: the zeros set before are gone.
    #[test]
    fn a_restarted_controller_forgets_that_the_zero_was_set() {
        let mut l = Link { transport: Some(Transport::Sim(Box::default())), zeroed: [true; 3], ..Link::default() };
        l.handle_line("Grbl 1.1h ['$' for help]");
        assert!(!l.work_zero_set());
        // our own reset (Stop, standing still) keeps the position and the zero
        l.zeroed = [true; 3];
        l.st.state = "Idle".into();
        l.stop();
        l.handle_line("Grbl 1.1h ['$' for help]");
        assert!(l.work_zero_set());
    }

    #[test]
    fn closing_the_window_stops_the_machine_not_just_the_program() {
        let mut l = Link::default();
        let mut t = 0.0;
        l.load_program("a.nc", "G20 G90\nM3 S9000\nG0 Z0.2\nG0 X0 Y0\nG1 Z-0.1 F20\nG1 X40 F20\nG0 Z0.2\nM5\n");
        l.connect_sim();
        settle(&mut l, &mut t);
        l.home();
        settle(&mut l, &mut t);
        l.jog(5.0, 5.0, -3.0, 3000.0);
        settle(&mut l, &mut t);
        l.zero_axes("XYZ");
        settle(&mut l, &mut t);
        assert!(l.start(1), "{}", l.last_error);
        run(&mut l, &mut t, |l| l.st.wpos().x > 0.5);
        assert!(l.sim().unwrap().spindle_on());
        let clock = std::cell::Cell::new(t);
        l.shut_down(|| {
            clock.set(clock.get() + 0.05);
            clock.get()
        });
        assert!(!l.streaming && !l.sim().unwrap().spindle_on() && l.sim().unwrap().queued() == 0);
    }

    // Review of 2026-12-30 ------------------------------------------------------------------------------------------

    /// a machine in the simulator, homed, the bit over X0 Y0 with the zeros set
    fn at_zero(program: &str) -> (Link, f64) {
        let (mut l, mut t) = (Link::default(), 0.0);
        l.load_program("a.nc", program);
        l.connect_sim();
        settle(&mut l, &mut t);
        l.home();
        settle(&mut l, &mut t);
        l.jog(5.0, 5.0, -2.0, 3000.0);
        settle(&mut l, &mut t);
        l.zero_axes("XYZ");
        settle(&mut l, &mut t);
        (l, t)
    }

    /// What was started by hand is stopped as well when the window closes or the line is cut.
    #[test]
    fn closing_or_disconnecting_stops_a_spindle_and_a_move_started_by_hand() {
        for what in ["spindle", "jog"] {
            let (mut l, mut t) = at_zero("G20 G90\nM3 S9000\nG1 X1 F20\nM5\n");
            if what == "spindle" {
                l.spindle(true, 8000);
                settle(&mut l, &mut t);
                assert!(l.sim().unwrap().spindle_on());
            } else {
                l.jog(8.0, 0.0, 0.0, 20.0);
                run(&mut l, &mut t, |l| l.state() == "Jog" || l.state() == "Run");
            }
            let clock = std::cell::Cell::new(t);
            l.shut_down(|| {
                clock.set(clock.get() + 0.05);
                clock.get()
            });
            let s = l.sim().unwrap();
            assert!(!s.spindle_on() && s.queued() == 0, "{what}: goes on with nobody watching");
        }
    }

    /// The bit in the machine is not the one the lines before the last tool change were made for.
    #[test]
    fn resume_is_never_suggested_before_the_tool_change_that_was_done() {
        let mut p = String::from("G20 G90\nT1 M6\nM3 S9000\nG0 Z0.2\nG0 X0 Y0\nG1 Z-0.1 F40\n");
        for k in 0..30 {
            p += &format!("G1 X{:.2} F200\n", if k % 2 == 0 { 0.3 } else { 0.0 });
        }
        p += "G0 Z0.2\nM5\nT2 M6\nM3 S9000\nG0 X0 Y1\nG1 Z-0.05 F40\n";
        let change = p.lines().position(|l| l.contains("T2")).unwrap() as i32 + 1;
        for k in 0..60 {
            p += &format!("G1 X{:.2} F20\n", if k % 2 == 0 { 2.0 } else { 0.0 });
        }
        p += "G0 Z0.2\nM5\n";
        let (mut l, mut t) = at_zero(&p);
        assert!(l.start(1), "{}", l.last_error);
        for _ in 0..2 {
            run(&mut l, &mut t, |l| l.tool_wait().is_some());
            l.continue_after_tool();
        }
        run(&mut l, &mut t, |l| l.progress_line() > change + 3);
        l.stop();
        assert!(l.stopped_line.is_some_and(|n| n as i32 > change), "stopped in the second bit's part, resume offered at {:?}, the change is line {change}", l.stopped_line);
    }

    #[test]
    fn only_a_homing_run_that_worked_counts_as_homed() {
        for (cmd, answer) in [("$HELP", "ok"), ("$HX", "ok"), ("$H", "error:13")] {
            let mut l = Link { transport: Some(Transport::Sim(Box::default())), ..Link::default() };
            for s in ["Grbl 1.1h ['$' for help]", "[MSG:'$H'|'$X' to unlock]", "$22=1", "$27=1.000", "<Alarm|MPos:0.000,0.000,0.000|WCO:0.000,0.000,0.000>"] {
                l.handle_line(s);
            }
            l.unlock();
            for s in ["ok", "<Idle|MPos:0.000,0.000,0.000|WCO:0.000,0.000,0.000>", "<Idle|MPos:0.000,0.000,0.000>"] {
                l.handle_line(s);
            }
            l.send_command(cmd);
            for s in [answer, "<Idle|MPos:0.000,0.000,0.000>", "<Idle|MPos:0.000,0.000,0.000>", "<Idle|MPos:0.000,0.000,0.000>"] {
                l.handle_line(s);
            }
            assert!(!l.lift_line().contains("G53"), "{cmd} answered with {answer}: {}", l.lift_line());
        }
    }

    /// Which way an axis counts is only known from positions after homing: before, zero is where the power came on.
    #[test]
    fn the_direction_of_an_axis_is_learned_after_homing() {
        let mut l = Link { transport: Some(Transport::Sim(Box::default())), ..Link::default() };
        l.travel = Vec3 { x: 15.8, y: 15.8, z: 3.7 };
        for s in ["Grbl 1.1h ['$' for help]", "[MSG:'$H'|'$X' to unlock]", "$22=1", "$27=1.000", "<Idle|MPos:0.000,0.000,-20.000|WCO:0.000,0.000,0.000>"] {
            l.handle_line(s);
        }
        l.home();
        for s in ["<Home|MPos:0.000,0.000,-20.000>", "ok", "<Idle|MPos:1.000,1.000,90.000>", "<Idle|MPos:1.000,1.000,90.000>", "<Idle|MPos:1.000,1.000,90.000>"] {
            l.handle_line(s);
        }
        let z: f64 = l.lift_line().split('Z').nth(1).unwrap().parse().unwrap();
        assert!(z > 3.0, "the lift goes to machine Z {z}, the bottom of a machine that counts up");
    }

    #[test]
    fn probing_and_the_outline_stop_the_spindle_first() {
        for what in ["probe", "outline", "grid"] {
            let (mut l, mut t) = at_zero("G20 G90\nM3 S9000\nG1 X1 Y1 F20\nM5\n");
            l.spindle(true, 8000);
            settle(&mut l, &mut t);
            assert!(l.sim().unwrap().spindle_on());
            match what {
                "probe" => l.probe_z(0.5, 1.0, 5.0, 0.2),
                "outline" => l.outline(),
                _ => l.probe_grid(2, 2, 0.2, 0.2, 5.0),
            }
            for _ in 0..10 {
                t += 0.02;
                l.update(t);
            }
            assert!(!l.sim().unwrap().spindle_on(), "{what} with the spindle running");
        }
    }

    /// Heights probed against one zero are wrong against another.
    #[test]
    fn a_probed_surface_goes_with_its_zero() {
        let map = || Some(gcarve_core::heightmap::HeightMap::points(0.0, 0.0, 4.0, 4.0, 2, 2).0);
        for axes in ["XY", "X", "Z", "XYZ"] {
            let (mut l, _) = at_zero("G20 G90\nM3 S9000\nG1 X1 Y1 F20\nM5\n");
            l.height_map = map();
            l.zero_axes(axes);
            assert!(l.height_map.is_none(), "zeroed {axes}");
        }
        let (mut l, _) = at_zero("G20\nM3 S9000\nG1 X1 F20\nM5\n");
        l.height_map = map();
        l.disconnect();
        assert!(l.height_map.is_none(), "disconnected");
    }

    /// Stock grbl says nothing more after a hard or soft limit: the screen must not go on showing Run or Idle.
    #[test]
    fn a_limit_alarm_shows_at_once() {
        for alarm in ["ALARM:1", "ALARM:2"] {
            let mut l = Link { transport: Some(Transport::Sim(Box::default())), ..Link::default() };
            l.handle_line("Grbl 1.1h ['$' for help]");
            l.handle_line("<Idle|MPos:0.000,0.000,0.000|WCO:0.000,0.000,0.000>");
            l.handle_line(alarm);
            assert!(l.alarm(), "{alarm}: the screen says {}", l.state());
        }
    }

    /// A whole job as somebody runs it, the hub's list: start, pause, resume, bit change, stop, resume at the offered line,
    /// and the window closed in the middle, at the end, and with nothing going on. A Stop is one reset, never two, and a
    /// job that ends by itself gets none.
    #[test]
    fn a_whole_job_with_every_interruption() {
        let banners = |l: &Link| l.log.iter().filter(|s| s.starts_with("Grbl")).count();
        let close = |l: &mut Link, t: f64| {
            let clock = std::cell::Cell::new(t);
            l.shut_down(|| {
                clock.set(clock.get() + 0.05);
                clock.get()
            });
            clock.get()
        };
        let part = |bit: &str, y: f64| {
            let mut p = format!("({bit})\nT1 M6\nM3 S9000\nG0 Z0.2\nG0 X0 Y{y}\nG1 Z-0.05 F40\n");
            for k in 0..40 {
                p += &format!("G1 X{:.2} F60\n", if k % 2 == 0 { 1.0 } else { 0.0 });
            }
            p + "G0 Z0.2\nM5\n"
        };
        let program = format!("G20 G90\n{}{}M30\n", part("1/4 End Mill", 0.0), part("60 V-Bit", 1.0).replace("T1", "T2"));
        let second = program.lines().position(|l| l.contains("T2")).unwrap() + 1;
        let (mut l, mut t) = at_zero(&program);
        assert!(l.start(1), "{}", l.last_error);
        run(&mut l, &mut t, |l| l.tool_wait().is_some());
        l.continue_after_tool();
        run(&mut l, &mut t, |l| l.st.wpos().x > 0.5 && l.st.wpos().z < 0.0);
        // pause, resume
        l.pause();
        run(&mut l, &mut t, |l| l.held());
        let at = l.st.wpos();
        for _ in 0..20 {
            t += 0.05;
            l.update(t);
        }
        assert!((l.st.wpos().x - at.x).abs() < 1e-6, "it moves while it is held");
        l.resume();
        // the bit change
        run(&mut l, &mut t, |l| l.tool_wait().is_some_and(|w| w.contains("V-Bit")));
        assert!(!l.sim().unwrap().spindle_on());
        // stopped at the question: the offer asks for that bit again
        assert_eq!(l.suggested_resume_line() as usize, second);
        l.continue_after_tool();
        run(&mut l, &mut t, |l| l.progress_line() as usize > second + 12);
        let before = banners(&l);
        l.stop();
        run(&mut l, &mut t, |l| !l.stopping() && l.idle());
        assert_eq!(banners(&l), before + 1, "one Stop, one reset");
        let from = l.stopped_line.expect("an offer to resume");
        assert!(from > second && l.bit_for_line(from - 1).is_some_and(|b| b.contains("V-Bit")), "line {from}");
        assert!(l.bit_for_line(second - 3).is_some_and(|b| b.contains("End Mill")));
        assert!(l.work_zero_set() && l.start(from), "{}", l.last_error);
        run(&mut l, &mut t, |l| l.st.wpos().z < 0.0 && l.st.wpos().x > 0.3);
        assert!((l.st.wpos().y - 1.0).abs() < 1e-3, "in the second bit's part");
        // the window closed in the middle: one Stop
        let before = banners(&l);
        t = close(&mut l, t);
        assert!(!l.streaming && !l.sim().unwrap().spindle_on() && l.sim().unwrap().queued() == 0 && !l.stop_alert);
        assert_eq!(banners(&l), before + 1);
        // once more to its own end, then closed: nothing is sent any more
        settle(&mut l, &mut t);
        assert!(l.start(from), "{}", l.last_error);
        run(&mut l, &mut t, |l| !l.streaming);
        settle(&mut l, &mut t);
        assert!(!l.active(), "the job is over: spindle {} state {}", l.st.rpm, l.state());
        close(&mut l, t);
        assert_eq!(banners(&l), before + 1, "a Stop after a job that had ended");
    }

    #[test]
    fn nothing_else_starts_between_two_probed_points() {
        let (mut l, mut t) = at_zero("G20 G90\nM3 S9000\nG1 X1 Y1 F20\nM5\n");
        l.probe_grid(2, 2, 0.2, 0.2, 5.0);
        assert!(l.leveling.is_some());
        l.st.state = "Idle".into();
        l.c.fresh = 5;
        assert!(!l.start_check().0.is_empty() && !l.ready(), "Start, Zero and Park wait until the surface is probed");
        l.stop();
        settle(&mut l, &mut t);
        l.probing = true;
        l.st.state = "Idle".into();
        assert!(!l.start_check().0.is_empty() && !l.ready());
    }

    /// Disconnect right after Stop (over the network, where bytes wait for the next round): the reset still goes out.
    #[test]
    fn a_disconnect_after_stop_still_sends_the_reset() {
        use std::io::Read;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut l = Link::default();
        l.connect_tcp("127.0.0.1", server.local_addr().unwrap().port());
        let (mut machine, _) = server.accept().unwrap();
        let mut t = 0.0;
        while !l.log.iter().any(|s| s.starts_with("Connected")) {
            std::thread::sleep(std::time::Duration::from_millis(5));
            t += 0.01;
            l.update(t);
            assert!(t < 20.0);
        }
        l.st.state = "Run".into();
        l.stop();
        l.disconnect();
        let mut got = Vec::new();
        machine.read_to_end(&mut got).unwrap();
        let (hold, reset) = (got.iter().position(|b| *b == grbl::HOLD), got.iter().position(|b| *b == grbl::RESET));
        assert!(hold.is_some() && reset > hold, "{got:?}");
    }

    /// A surface probing cut off by a lost connection must not go on by itself after the next Connect.
    #[test]
    fn a_lost_connection_ends_the_surface_probing() {
        let (map, pts) = gcarve_core::heightmap::HeightMap::points(0.0, 0.0, 1.0, 1.0, 2, 2);
        let mut l = Link { transport: Some(Transport::Sim(Box::default())), leveling: Some(Leveling { map, pts, i: 0, wait: Some(1), clear: 0.2, depth: 0.5, feed: 5.0, hit: 0.0 }), ..Link::default() };
        l.lost("unplugged");
        assert!(l.leveling().is_none());
    }

    /// tests/control_smoke + the --dialog control-run flow: connect, home, jog, zero, start check, stream, hold/resume,
    /// stop (reset in motion = ALARM:3), resume from a line.
    #[test]
    fn full_program_through_the_sim() {
        let mut l = Link::default();
        let mut t = 0.0;
        // no M5 at the end: the start check warns and Control appends it
        let mut prog = String::from("G90 G20\nM3 S18000\nG0 X0 Y0 Z0.2\n");
        for i in 0..120 {
            prog += &format!("G1 X{} Y{:.3} Z-0.1 F300\n", if i % 2 == 1 { 4 } else { 0 }, f64::from(i) * 0.05);
        }
        prog += "G0 Z0.5\n";
        assert!(l.load_program("demo.nc", &prog));
        let (e, _) = l.start_check();
        assert!(e.iter().any(|e| e.contains("Not connected")));
        l.connect_sim();
        settle(&mut l, &mut t);
        assert!(l.alarm() && !l.start(1));
        l.home();
        settle(&mut l, &mut t);
        assert!(l.idle());
        assert!(l.travel_from_controller && (l.travel.y - 96.0).abs() < 1e-6, "{:?}", l.travel);
        l.jog(10.0, 10.0, -3.0, 3000.0);
        settle(&mut l, &mut t);
        l.zero_axes("XYZ");
        settle(&mut l, &mut t);
        l.jog(0.0, 0.0, 1.0, 3000.0);
        settle(&mut l, &mut t);
        let (errors, warnings) = l.start_check();
        assert!(errors.is_empty(), "{errors:?}");
        assert!(warnings.iter().any(|w| w.contains("M5")) && !warnings.iter().any(|w| w.contains("zero")), "{warnings:?}");
        assert!(l.start(1));
        assert_eq!(l.streamed_total(), l.program.lines.len() + 1); // + M5
        // hold mid-run: the machine stops; resume finishes
        run(&mut l, &mut t, |l| l.progress_line() > 20);
        l.pause();
        run(&mut l, &mut t, |l| l.hold());
        let x = l.st.mpos.x;
        for _ in 0..20 {
            t += 0.05;
            l.update(t);
        }
        assert!(l.hold() && (l.st.mpos.x - x).abs() < 1e-9);
        l.resume();
        run(&mut l, &mut t, |l| !l.streaming);
        assert!(l.last_error.is_empty() && l.idle(), "{}", l.last_error);
        assert!(!l.sim().unwrap().spindle_on() && l.st.rpm == 0.0);
        assert!(l.log.iter().any(|s| s.starts_with("Program finished")));
        // stop while cutting: hold, then the reset once it stands still: no ALARM:3, the position is kept,
        // streaming over, spindle off
        assert!(l.start(1));
        run(&mut l, &mut t, |l| l.progress_line() > 80);
        let resume_at = l.suggested_resume_line();
        l.stop();
        l.resume(); // pressed in the gap before the reset: must not set the machine moving again
        settle(&mut l, &mut t);
        settle(&mut l, &mut t);
        assert!(!l.log.iter().any(|s| s.contains("ALARM:3")) && !l.streaming && !l.sim().unwrap().spindle_on(), "{}", l.log.join("\n"));
        assert_eq!(l.stopped_line, Some(resume_at as usize), "the stop is remembered for Resume from line");
        // resume from a line after re-homing keeps the zero (sim keeps WCO across reset)
        l.home();
        settle(&mut l, &mut t);
        assert!(resume_at > 1 && l.start(resume_at as usize), "{}", l.last_error);
        assert!(l.log.iter().any(|s| s.starts_with("Resuming at line")) && l.stopped_line.is_none());
        run(&mut l, &mut t, |l| l.progress_line() > resume_at + 5 || !l.streaming);
        assert!(l.progress_line() > resume_at, "a resumed run counts the file's own line numbers");
        run(&mut l, &mut t, |l| !l.streaming);
        assert!(l.last_error.is_empty(), "{}", l.last_error);
        let w = l.st.wpos();
        assert!((w.z - 0.5).abs() < 1e-3 && !l.sim().unwrap().spindle_on());
        // touch plate: Z zero = plate top reads the plate thickness, then lift
        l.go_to_work_zero();
        settle(&mut l, &mut t);
        l.probe_z(0.75, 6.0, 50.0, 0.25);
        run(&mut l, &mut t, |l| !l.probing);
        settle(&mut l, &mut t);
        assert!(!l.probing && l.last_error.is_empty(), "{}\n{}", l.last_error, l.log.join("\n"));
        assert!((l.st.wpos().z - 1.0).abs() < 1e-3, "z {}", l.st.wpos().z); // plate top at 0.75, lifted 0.25
        // a WinCNC file is refused
        l.load_program("old.tap", "[ comment ]\nF100 XY\nG1 X1\n");
        assert!(l.start_check().0.iter().any(|e| e.contains("WinCNC")));
    }

    /// Ticket #40 end to end: a FoxAlien Masuter 3S (stock grbl: X / Y count down from home, 15.8 × 15.8 × 3.7 in,
    /// mm reports) runs an inch job lying at X -11.46..-3.65, Y -13.05..-0.76 in machine coordinates.
    #[test]
    fn a_machine_that_counts_down_from_home_runs_an_inch_job_to_the_end() {
        use gcarve_core::grbl::{GrblSim, SimConfig};
        let cfg = SimConfig { travel: Vec3 { x: 15.8, y: 15.8, z: 3.7 }, count_down: true, probe_z: f64::NAN, ..SimConfig::default() };
        let mut l = Link { transport: Some(Transport::Sim(Box::new(GrblSim::new(cfg)))), ..Link::default() };
        let mut t = 0.0;
        settle(&mut l, &mut t);
        l.home();
        settle(&mut l, &mut t);
        assert!(l.idle() && l.travel_from_controller && (l.travel.x - 15.8).abs() < 1e-3, "{:?}\n{}", l.travel, l.log.join("\n"));
        // work zero at machine X -11.46, Y -13.05, Z -2.6 (the board's corner and top)
        l.jog(-11.46, -13.05, -2.6, 3000.0);
        settle(&mut l, &mut t);
        assert!((l.st.mpos.x + 11.46).abs() < 1e-3 && (l.st.mpos.y + 13.05).abs() < 1e-3, "{:?}", l.st.mpos);
        l.zero_axes("XYZ");
        settle(&mut l, &mut t);
        // the job: 7.81 × 12.29 in, cuts 0.2 deep from a 1.4 in lift (machine Z -2.4..-1.2 as in the ticket)
        let mut prog = String::from("G20 G90\nG0 Z1.4\nM3 S12000\nG0 X0 Y0\n");
        for i in 0..8 {
            let y = 12.29 * f64::from(i) / 7.0;
            prog += &format!("G1 Z-0.2 F30\nG1 X7.81 Y{y:.3} F80\nG0 Z1.4\nG0 X0 Y{y:.3}\n");
        }
        prog += "M5\nG0 Z1.4\n";
        assert!(l.load_program("foxalien.nc", &prog));
        let (errors, warnings) = l.start_check();
        assert!(errors.is_empty(), "{errors:?}");
        assert!(!warnings.iter().any(|w| w.contains("travel")), "{warnings:?}");
        assert!(l.start(1), "{}", l.last_error);
        run(&mut l, &mut t, |l| !l.streaming);
        assert!(l.last_error.is_empty() && !l.log.iter().any(|s| s.contains("ALARM")), "{}\n{}", l.last_error, l.log.join("\n"));
        assert!(l.log.iter().any(|s| s.starts_with("Program finished")));
        // the machine went where the ticket says: X up to -3.65, Y up to -0.76, all inside the travel
        assert!((l.st.mpos.x + 11.46).abs() < 1e-3 && (l.st.mpos.y + 0.76).abs() < 1e-2, "{:?}", l.st.mpos);
        // a job that runs past the back of the machine is still refused
        l.load_program("too-long.nc", "G20 G90\nM3 S12000\nG0 X0 Y0 Z1\nG1 Z-0.1 F30\nG1 Y14 F80\nM5\n");
        assert!(!l.start_check().0.is_empty());
    }

    #[test]
    fn the_travel_check_takes_machines_that_count_down_from_home() {
        // FoxAlien Masuter 3S: 15.8 in of X / Y, job at X -11.46..-3.65
        assert!(fits(-11.46, -3.65, 15.8, None) && fits(-13.05, -0.76, 15.8, None) && fits(-2.4, -1.2, 3.7, None));
        assert!(fits(1.0, 15.0, 15.8, None)); // counting up still fits
        assert!(!fits(-1.0, 3.0, 15.8, None) && !fits(-16.0, -1.0, 15.8, None) && !fits(2.0, 16.0, 15.8, None));
        // once the axis has shown its direction, the other side of home is outside
        assert!(!fits(-7.0, -2.0, 15.8, Some(true)) && !fits(1.0, 15.0, 15.8, Some(false)) && fits(-7.0, -2.0, 15.8, Some(false)) && fits(1.0, 15.0, 15.8, Some(true)));
    }

    #[test]
    fn lifts_and_park_keep_to_what_the_controller_said_about_itself() {
        let mut l = Link { transport: Some(Transport::Sim(Box::default())), ..Link::default() };
        l.travel = Vec3 { x: 15.8, y: 15.8, z: 3.7 };
        // homing off: machine zero is only where the power came on. Never G53, never down, and no Park.
        l.handle_line("<Idle|MPos:0.000,0.000,0.000|WCO:0.000,0.000,-25.400>"); // work Z reads 1 in
        assert_eq!(l.lift_line(), "G20 G90 G0 Z1.0000");
        l.park();
        assert!(l.last_error.contains("homing"), "{}", l.last_error);
        l.load_program("a.nc", "G20\nM3 S9000\nG1 X1 Z-0.1 F10\nM5\n");
        assert_eq!(l.lift_line(), "G20 G90 G0 Z1.0000");
        assert!(l.start_check().1.iter().any(|w| w.contains("Homing is off")));
        // homing on, stock grbl: home is the pull-off short of the switch, and the space counts down
        for s in ["$22=1", "$27=2.540", "<Idle|MPos:-200.000,-2.540,-2.540>"] {
            l.handle_line(s);
        }
        assert_eq!(l.lift_line(), "G20 G53 G0 Z-0.1000");
        // at the back already, Y reads the pull-off: Park must still know this machine counts down
        assert!(l.c.neg[0] && l.c.neg[1] && !l.c.pos_y);
        let (errors, warnings) = file_notes(&["G1 X1 F10".into(), "G41 D1".into(), "M7".into(), format!("G1 X{}", "1".repeat(90))]);
        assert!(errors.len() == 2 && errors[0].contains("G41") && errors[1].contains("79"), "{errors:?}");
        assert!(warnings.len() == 2 && warnings[0].contains("G20") && warnings[1].contains("M7"), "{warnings:?}");
        // an arc whose end is 0.02 in off its circle is refused by grbl mid-job: found at load. A clean one passes.
        l.load_program("arc.nc", "G20 G90\nM3 S9000\nG1 X1 Y0 F30\nG2 X0 Y-1 I-1 J0\nG2 X-1.02 Y0 I0 J1\nM5\n");
        assert!(l.start_check().0.iter().any(|e| e.contains("Line 5")), "{:?}", l.start_check().0);
        l.load_program("arc.nc", "G20 G90\nM3 S9000\nG1 X1 Y0 F30\nG2 X0 Y-1 I-1 J0\nM5\n");
        assert!(!l.start_check().0.iter().any(|e| e.contains("arc")));
    }

    /// Stop on a real (pseudo) serial port: one that is full, one that is slow, one whose machine goes deaf, one that
    /// disappears. Stop never waits, no line of the job follows it, and when nothing shows that it arrived the screen
    /// is told to say so.
    #[cfg(all(unix, feature = "serial"))]
    #[test]
    fn stop_goes_out_at_once_whatever_the_port_does() {
        use serialport::TTYPort;
        use std::io::{Read, Write};
        use std::time::{Duration, Instant};
        let tick = |l: &mut Link, t0: Instant| {
            l.update(t0.elapsed().as_secs_f64());
            std::thread::sleep(Duration::from_millis(5));
        };
        // a job running on a fresh port; the far end is the machine
        let running = |t0: Instant| {
            let (mut far, mut near) = TTYPort::pair().unwrap();
            never_block(&mut near);
            serialport::SerialPort::set_timeout(&mut far, Duration::from_millis(1)).unwrap();
            let mut l = Link { transport: Some(Transport::Serial { port: Box::new(near), name: "pty".into(), outbox: Vec::new() }), ..Link::default() };
            let mut prog = String::from("G20 G90\nM3 S9000\nG0 Z0.2\nG0 X0 Y0\nG1 Z-0.1 F20\n");
            (0..500).for_each(|i| prog += &format!("G1 X{}.5 Y{} F60\n", i % 9, i % 7));
            l.load_program("a.nc", &(prog + "G0 Z0.2\nM5\n"));
            far.write_all(b"<Idle|MPos:0.000,0.000,0.000>\r\n").unwrap();
            while !l.idle() {
                tick(&mut l, t0);
            }
            assert!(l.start(1), "{}", l.last_error);
            tick(&mut l, t0);
            assert!(l.streaming);
            (far, l)
        };
        let read = |far: &mut TTYPort, most: usize| {
            let mut b = vec![0; most];
            let n = far.read(&mut b).unwrap_or(0);
            b.truncate(n);
            b
        };
        let alert = |l: &mut Link, t0: Instant, from: Instant| {
            while !l.stop_alert {
                assert!(from.elapsed().as_secs_f64() < 3.0, "nothing said: {:?}", l.log);
                tick(l, t0);
            }
            from.elapsed()
        };

        // full: the machine took nothing for minutes. Stop is handed to the port at once, ahead of the job.
        let t0 = Instant::now();
        let (mut far, mut l) = running(t0);
        for _ in 0..100_000 {
            l.write(b"G1 X1\n"); // (single status bytes would take minutes to fill it; Linux takes 64 KB)
            if l.stuck() {
                break;
            }
        }
        assert!(l.stuck());
        let t = Instant::now();
        l.stop();
        let took = t.elapsed();
        assert!(took < Duration::from_millis(100), "Stop took {took:?}");
        println!("full port: Stop left GCarve in {took:?}, alert after {:?}", alert(&mut l, t0, t));
        std::thread::sleep(Duration::from_millis(600));
        tick(&mut l, t0);
        let mut got = Vec::new();
        while let b @ [_, ..] = &read(&mut far, 512)[..] {
            got.extend_from_slice(b);
        }
        // (at most what the machine's side of the port had already taken stands before it)
        let at = got.iter().position(|&b| b == grbl::RESET).expect("the reset is out");
        assert!(!got[at..].contains(&b'G'), "a line of the job after the Stop: {:?}", String::from_utf8_lossy(&got[at..]));
        // it hears again: the alert goes by itself
        far.write_all(b"\r\nGrbl 1.1h ['$' for help]\r\n").unwrap();
        let t = Instant::now();
        while l.stop_alert && t.elapsed().as_secs() < 2 {
            tick(&mut l, t0);
        }
        assert!(!l.stop_alert);
        let t = Instant::now();
        l.disconnect();
        assert!(t.elapsed() < Duration::from_millis(900), "Disconnect took {:?}", t.elapsed());

        // slow (960 bytes a second), a machine that answers: the hold is there after what GRBL's buffer holds
        let t0 = Instant::now();
        let (mut far, mut l) = running(t0);
        let machine = std::thread::spawn(move || {
            let (mut got, mut hold, t) = (Vec::new(), None, Instant::now());
            while t.elapsed().as_secs() < 3 && !got.contains(&grbl::RESET) {
                let b = read(&mut far, 5);
                if b.contains(&b'!') {
                    hold = Some(Instant::now());
                }
                for &c in &b {
                    let _ = match c {
                        b'?' if hold.is_some() => far.write_all(b"<Hold:0|MPos:0.000,0.000,0.000>\r\n"),
                        b'?' => far.write_all(b"<Run|MPos:0.000,0.000,0.000>\r\n"),
                        grbl::RESET => far.write_all(b"\r\nGrbl 1.1h ['$' for help]\r\n"),
                        _ => Ok(()),
                    };
                }
                got.extend_from_slice(&b);
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(200));
            (hold.expect("the hold arrived"), got)
        });
        for _ in 0..4 {
            tick(&mut l, t0);
        }
        let t = Instant::now();
        l.stop();
        while l.stopping() {
            tick(&mut l, t0);
        }
        println!("slow port: Stop confirmed after {:?}", t.elapsed());
        assert!(!l.stop_alert && t.elapsed().as_secs_f64() < 1.0, "{:?}", l.log);
        let (hold, got) = machine.join().unwrap();
        println!("slow port: the hold reached the machine after {:?}", hold.duration_since(t));
        let at = got.iter().position(|&b| b == b'!').unwrap();
        assert!(!got[at..].contains(&b'G'), "{:?}", String::from_utf8_lossy(&got));

        // gone in the middle, just after Stop, and while the job runs
        for stopped in [true, false] {
            let t0 = Instant::now();
            let (far, mut l) = running(t0);
            if stopped {
                l.stop();
            }
            drop(far);
            let t = Instant::now();
            println!("port gone (Stop pressed: {stopped}): alert after {:?}", alert(&mut l, t0, t));
            assert!(!l.connected() && !l.last_error.is_empty());
        }
    }

    /// single-byte commands go ahead of lines a full port still holds, in the order they were given
    #[test]
    fn a_hold_overtakes_lines_and_not_the_resume_before_it() {
        let mut out = b"G1 X1\n".to_vec();
        for b in [grbl::RESUME, grbl::HOLD] {
            queue_out(&mut out, &[b], true);
        }
        queue_out(&mut out, b"G1 X2\n", false);
        assert_eq!(out, b"~!G1 X1\nG1 X2\n");
    }

    /// Stop on a machine that answers: no alert, and it is confirmed soon
    #[test]
    fn a_stop_that_arrives_says_nothing() {
        let (mut l, mut t) = (Link::default(), 0.0);
        l.load_program("a.nc", "G20 G90\nM3 S9000\nG0 Z0.2\nG0 X0 Y0\nG1 Z-0.1 F20\nG1 X40 F20\nG0 Z0.2\nM5\n");
        l.connect_sim();
        settle(&mut l, &mut t);
        l.home();
        settle(&mut l, &mut t);
        l.jog(10.0, 10.0, -3.0, 3000.0);
        settle(&mut l, &mut t);
        for running in [true, false] {
            if running {
                l.zero_axes("XYZ");
                settle(&mut l, &mut t);
                assert!(l.start(1), "{}", l.last_error);
                run(&mut l, &mut t, |l| l.st.state == "Run" && l.st.valid);
            }
            l.stop();
            assert!(l.stopping());
            run(&mut l, &mut t, |l| !l.stopping());
            assert!(!l.stop_alert, "{:?}", l.log);
        }
        // Stop during homing: the controller answers nothing until the reset
        l.home();
        l.stop();
        run(&mut l, &mut t, |l| !l.stopping());
        assert!(!l.stop_alert, "{:?}", l.log);
    }

    /// Closing while the machine homes left it running (found 2026-12-30 with the finished build, a real socket and the
    /// mouse): grbl says nothing while it homes, and a report asked for just before $H came in after it and stood there
    /// as "Alarm" for the whole run. The same gap is there for a moment after every line that moves something.
    #[test]
    fn a_late_report_does_not_hide_that_the_machine_moves() {
        for (line, late) in [("$H", "Alarm"), ("$H", "Idle"), ("$h", "Alarm"), ("$HX", "Idle"), ("G0 X10", "Idle"), ("$J=G91 X10 F100", "Idle"), ("G38.2 Z-1 F5", "Idle"), ("G4 P60", "Idle"), ("T1 M6", "Idle"), ("G65 P100", "Idle")] {
            let (mut l, mut t) = (Link::default(), 0.0);
            l.connect_sim();
            settle(&mut l, &mut t);
            assert!(!l.active(), "standing after connect");
            if line == "$H" { l.home() } else { l.send_command(line) }
            for n in 0..12 {
                l.handle_line(&format!("<{late}|MPos:0.000,0.000,0.000|FS:0,0>"));
                assert!(l.active(), "{line}: {late} asked for before it");
                assert!(n > 8 || !line.to_uppercase().starts_with("$H") || (!l.idle() && !l.alarm()), "{line} shows {}", l.state());
            }
            l.handle_line("[MSG:Homing]"); // talk is no answer
            assert!(l.active(), "{line}");
            if line == "$H" { l.home() } else { l.send_command(line) } // its display starts again
            l.stop();
            assert!(!line.to_uppercase().starts_with("$H") || l.c.reset_sent, "{line}: grbl takes no hold while it homes, the reset goes at once");
        }
        let (mut l, mut t) = (Link::default(), 0.0);
        l.connect_sim();
        settle(&mut l, &mut t);
        l.home();
        l.handle_line("ALARM:9");
        assert!(l.alarm() && !l.active(), "homing failed: it stands, and Unlock works");
        // answered and standing: nothing holds the window open any more, and nothing is sent to a machine at rest
        for (line, active) in [("$H", true), ("G0 X10", true), ("G38.2 Z-1 F5", true), ("G4 P60", true), ("$$", false), ("$X", false), ("G10 L20 P1 X0", false)] {
            let (mut l, mut t) = (Link::default(), 0.0);
            l.connect_sim();
            settle(&mut l, &mut t);
            l.send_command(line);
            assert_eq!(l.active(), active, "{line}");
            l.handle_line("ok");
            l.handle_line("<Idle|MPos:0.000,0.000,0.000|FS:0,0>");
            l.handle_line("<Idle|MPos:0.000,0.000,0.000|FS:0,0>");
            assert!(!l.active(), "{line} is done");
        }
    }

    /// "G3 I-0.5 J0" is a circle for some controls; stock grbl stops there, the bit in the wood.
    #[test]
    fn a_circle_without_an_end_point_does_not_start() {
        let (mut l, mut t) = (Link::default(), 0.0);
        let file = |c: &str| format!("G20 G90\nM3 S9000\nG0 X1 Y1 Z0.2\nG1 Z-0.1 F20\n{c} F30\nG0 Z0.2\nM5\n");
        l.connect_sim();
        settle(&mut l, &mut t);
        l.load_program("c.nc", &file("G3 I-0.5 J0"));
        assert!(l.start_check().0.iter().any(|e| e.contains("Line 5")), "{:?}", l.start_check().0);
        l.load_program("c.nc", &file("G3 Z-0.2 I-0.5 J0")); // a turn of a bored hole
        assert!(l.start_check().0.iter().any(|e| e.contains("Line 5")), "{:?}", l.start_check().0);
        l.load_program("c.nc", &file("G3 X1 I-0.5 J0"));
        assert!(!l.start_check().0.iter().any(|e| e.contains("Line 5")), "{:?}", l.start_check().0);
    }

    /// Stop pressed again and again must not put the reset off, and Start is refused until the Stop has arrived
    #[test]
    fn stop_twice_and_start_again() {
        let (mut l, mut t) = (Link::default(), 0.0);
        l.load_program("a.nc", "G20 G90\nM3 S9000\nG0 Z0.2\nG0 X0 Y0\nG1 Z-0.1 F20\nG1 X40 F20\nG0 Z0.2\nM5\n");
        l.connect_sim();
        settle(&mut l, &mut t);
        l.home();
        settle(&mut l, &mut t);
        l.jog(10.0, 10.0, -3.0, 3000.0);
        settle(&mut l, &mut t);
        l.zero_axes("XYZ");
        settle(&mut l, &mut t);
        assert!(l.start(1), "{}", l.last_error);
        run(&mut l, &mut t, |l| l.st.state == "Run" && l.st.valid);
        l.stop();
        let (at, unsure) = (l.c.stop_at, l.c.unsure_at);
        assert!(at.is_some());
        l.c.now += 0.7;
        l.stop();
        assert_eq!((l.c.stop_at, l.c.unsure_at), (at, unsure));
        l.st.state = "Idle".into(); // even then
        assert!(!l.start(1) && !l.streaming, "Start before the Stop arrived");
        l.jog(1.0, 0.0, 0.0, 100.0);
        l.send_command("G0 X1");
        assert!(!l.log.iter().any(|s| s == "> G0 X1"));
        run(&mut l, &mut t, |l| !l.stopping());
        settle(&mut l, &mut t);
        // and then it starts from its first line
        assert!(l.start(1), "{}", l.last_error);
        run(&mut l, &mut t, |l| !l.streaming);
        assert!(l.log.iter().any(|s| s.starts_with("Program finished")) && !l.stop_alert, "{}", l.log.join("\n"));
    }

    /// The computer sleeps during a job: it stays held on waking, and goes on only with Resume
    #[test]
    fn a_job_is_held_after_the_computer_slept() {
        let mut l = Link { transport: Some(Transport::Sim(Box::default())), streaming: true, ..Link::default() };
        l.streamer.load(&["G1 X1 F10"]);
        l.streamer.start();
        l.st.state = "Run".into();
        l.slept(1000.0); // the first round is no jump
        l.slept(1000.1);
        assert!(!l.asleep);
        l.slept(5000.0);
        assert!(l.held() && l.log.iter().any(|s| s.contains("asleep")));
        // even when the board, idle by then, takes no notice of the hold: no line goes out before Resume
        l.st.state = "Idle".into();
        l.pump();
        assert_eq!(l.streamer.room(), 127);
        l.resume();
        l.pump();
        assert!(!l.held() && l.streamer.room() < 127);
    }

    #[cfg(feature = "serial")]
    /// a port like Windows': a write to a full one takes its 50 ms and then reports what went (nothing)
    struct Full(std::sync::Arc<std::sync::Mutex<(usize, Vec<u8>)>>);
    #[cfg(feature = "serial")]
    mod full {
        use super::Full;
        use serialport::{ClearBuffer, DataBits, FlowControl, Parity, Result, SerialPort, StopBits};
        impl std::io::Read for Full {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::TimedOut.into())
            }
        }
        impl std::io::Write for Full {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                let mut g = self.0.lock().unwrap();
                let n = b.len().min(g.0);
                if n < b.len() {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                g.0 -= n;
                g.1.extend_from_slice(&b[..n]);
                Ok(n)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        #[rustfmt::skip]
        impl SerialPort for Full {
            fn name(&self) -> Option<String> { None }
            fn baud_rate(&self) -> Result<u32> { Ok(115200) }
            fn data_bits(&self) -> Result<DataBits> { Ok(DataBits::Eight) }
            fn flow_control(&self) -> Result<FlowControl> { Ok(FlowControl::None) }
            fn parity(&self) -> Result<Parity> { Ok(Parity::None) }
            fn stop_bits(&self) -> Result<StopBits> { Ok(StopBits::One) }
            fn timeout(&self) -> std::time::Duration { std::time::Duration::from_millis(50) }
            fn set_baud_rate(&mut self, _: u32) -> Result<()> { Ok(()) }
            fn set_data_bits(&mut self, _: DataBits) -> Result<()> { Ok(()) }
            fn set_flow_control(&mut self, _: FlowControl) -> Result<()> { Ok(()) }
            fn set_parity(&mut self, _: Parity) -> Result<()> { Ok(()) }
            fn set_stop_bits(&mut self, _: StopBits) -> Result<()> { Ok(()) }
            fn set_timeout(&mut self, _: std::time::Duration) -> Result<()> { Ok(()) }
            fn write_request_to_send(&mut self, _: bool) -> Result<()> { Ok(()) }
            fn write_data_terminal_ready(&mut self, _: bool) -> Result<()> { Ok(()) }
            fn read_clear_to_send(&mut self) -> Result<bool> { Ok(true) }
            fn read_data_set_ready(&mut self) -> Result<bool> { Ok(true) }
            fn read_ring_indicator(&mut self) -> Result<bool> { Ok(false) }
            fn read_carrier_detect(&mut self) -> Result<bool> { Ok(true) }
            fn bytes_to_read(&self) -> Result<u32> { Ok(0) }
            fn bytes_to_write(&self) -> Result<u32> { Ok(self.0.lock().unwrap().1.len() as u32) }
            fn clear(&self, _: ClearBuffer) -> Result<()> { *self.0.lock().unwrap() = (1000, Vec::new()); Ok(()) }
            fn try_clone(&self) -> Result<Box<dyn SerialPort>> { unreachable!() }
            fn set_break(&self) -> Result<()> { Ok(()) }
            fn clear_break(&self) -> Result<()> { Ok(()) }
        }
    }
    #[cfg(feature = "serial")]
    #[test]
    fn stop_on_a_full_port_whose_writes_wait() {
        let wire = std::sync::Arc::new(std::sync::Mutex::new((0, Vec::new())));
        let mut l = Link { transport: Some(Transport::Serial { port: Box::new(Full(wire.clone())), name: "full".into(), outbox: Vec::new() }), streaming: true, ..Link::default() };
        l.st.state = "Run".into();
        l.streamer.load(&["G1 X1 F10", "G1 X2", "G1 X3"]);
        l.streamer.start();
        l.update(0.02);
        assert!(l.stuck());
        let t = std::time::Instant::now();
        l.stop();
        println!("Windows-like full port: Stop left GCarve in {:?}", t.elapsed());
        assert!(t.elapsed().as_millis() < 100);
        for k in 0..30 {
            l.update(0.1 * f64::from(k));
        }
        let out = wire.lock().unwrap().1.clone();
        assert!(out.contains(&grbl::RESET) && !out.contains(&b'G'), "{:?}", String::from_utf8_lossy(&out));
        assert!(l.stop_alert);
    }

    /// Lines that waited for the next round when the computer went to sleep (over the network that is every round) stay
    /// here on waking, behind the hold, until Resume
    #[test]
    fn lines_queued_before_a_sleep_wait_for_resume() {
        use std::io::Read;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut l = Link::default();
        l.connect_tcp("127.0.0.1", server.local_addr().unwrap().port());
        let (mut machine, _) = server.accept().unwrap();
        machine.set_read_timeout(Some(std::time::Duration::from_millis(60))).unwrap();
        let mut t = 0.0;
        let mut round = |l: &mut Link, n: usize| {
            for _ in 0..n {
                std::thread::sleep(std::time::Duration::from_millis(5));
                t += 0.02;
                l.update(t);
            }
        };
        while !l.log.iter().any(|s| s.starts_with("Connected")) {
            round(&mut l, 1);
        }
        round(&mut l, 5);
        let mut read = || {
            let (mut all, mut b) = (Vec::new(), [0; 512]);
            while let Ok(n @ 1..) = machine.read(&mut b) {
                all.extend_from_slice(&b[..n]);
            }
            all
        };
        read();
        l.streamer.load(&["G1 X1 F10", "G1 X2", "G1 X3"]);
        l.streamer.start();
        (l.streaming, l.st.state) = (true, "Run".into());
        l.pump(); // booked, and waiting in the outbox
        l.c.wall -= 3600.0;
        round(&mut l, 20);
        let got = read();
        assert!(l.held() && got.contains(&grbl::HOLD) && got.contains(&grbl::STATUS) && !got.contains(&b'G'), "{:?}", String::from_utf8_lossy(&got));
        l.resume();
        round(&mut l, 5);
        let got = String::from_utf8_lossy(&read()).replace('?', "");
        assert_eq!(got, "~G1X1F10\nG1X2\nG1X3\n");
    }
}

/// What the audit of 2026-12-31 found open in 0.1.95
#[cfg(all(test, not(target_arch = "wasm32")))]
mod audit_1231 {
    use super::Link;

    /// frames of 0.05 s until `done`
    fn run(l: &mut Link, t: &mut f64, done: impl Fn(&Link) -> bool) {
        for _ in 0..100_000 {
            *t += 0.05;
            l.update(*t);
            if done(l) {
                return;
            }
        }
        panic!("timed out: {} '{}'\n{}", l.state(), l.last_error, l.log.join("\n"));
    }

    fn settle(l: &mut Link, t: &mut f64) {
        for _ in 0..3 {
            *t += 0.05;
            l.update(*t);
        }
        run(l, t, |l| l.idle() || l.alarm());
    }

    /// the simulator (its X and Y count up from home, 60 x 96 in), homed, the zero at machine 5, 5, -2
    fn at_zero(program: &str) -> (Link, f64) {
        let (mut l, mut t) = (Link::default(), 0.0);
        l.load_program("a.nc", program);
        l.connect_sim();
        settle(&mut l, &mut t);
        l.home();
        settle(&mut l, &mut t);
        l.jog(5.0, 5.0, -2.0, 3000.0);
        settle(&mut l, &mut t);
        l.zero_axes("XYZ");
        settle(&mut l, &mut t);
        (l, t)
    }

    /// lines that move, from the offered line up to the last one the controller took
    fn moves_gone_back(program: &str, at_least: i32) -> usize {
        let (mut l, mut t) = at_zero(program);
        assert!(l.start(1), "{}", l.last_error);
        run(&mut l, &mut t, |l| l.progress_line() >= at_least);
        let at = l.progress_line();
        l.stop();
        let from = l.stopped_line.expect("an offer to resume");
        program.lines().skip(from - 1).take((at as usize + 1).saturating_sub(from)).filter(|l| l.starts_with("G1")).count()
    }

    fn zigzag(comments: usize) -> String {
        let mut p = String::from("G20 G90\nM3 S9000\nG0 Z0.2\nG0 X0 Y0\nG1 Z-0.05 F40\n");
        for k in 0..150 {
            p += &format!("G1 X{:.2} F60\n{}", if k % 2 == 0 { 1.0 } else { 0.0 }, "(note)\n".repeat(comments));
        }
        p + "G0 Z0.2\nM5\n"
    }

    /// CODE-REVIEW-2026-12-21, open: a network link that goes silent (cable, Wi-Fi, the board's power) shows the last state.
    #[test]
    fn a_controller_that_says_nothing_any_more_is_said() {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicU8, Ordering};
        let phase = std::sync::Arc::new(AtomicU8::new(0)); // 0 answers, 1 silent, 2 over
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let p = phase.clone();
        let board = std::thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            s.set_read_timeout(Some(std::time::Duration::from_millis(5))).unwrap();
            let mut buf = [0u8; 1024];
            while p.load(Ordering::Relaxed) < 2 {
                let n = s.read(&mut buf).unwrap_or(0);
                if p.load(Ordering::Relaxed) == 0 && buf[..n].contains(&b'?') {
                    let _ = s.write_all(b"<Idle|MPos:0.000,0.000,0.000|FS:0,0|WCO:0.000,0.000,0.000>\r\n");
                }
            }
        });
        let (mut l, mut t) = (Link::default(), 0.0);
        l.connect_tcp("127.0.0.1", port);
        let mut frames = |l: &mut Link, n: usize, until_idle: bool| {
            for _ in 0..n {
                t += 0.05;
                l.update(t);
                std::thread::sleep(std::time::Duration::from_millis(2));
                if until_idle && l.idle() {
                    break;
                }
            }
        };
        frames(&mut l, 2000, true);
        let answered = l.idle();
        phase.store(1, Ordering::Relaxed);
        frames(&mut l, 20, false); // what was on its way still arrives
        let said = l.log.len();
        frames(&mut l, 200, false); // ten seconds of the link's clock
        let quiet = l.idle() && l.last_error.is_empty() && l.log.len() == said && !l.stop_alert;
        phase.store(2, Ordering::Relaxed);
        l.disconnect();
        let _ = board.join();
        assert!(answered, "the board's first reports arrive");
        assert!(!quiet, "ten seconds without a report, and the screen still shows Idle and where the machine was");
    }

    /// REVIEW-2026-12-30 D12 (on the open list): the 20 lines gone back count comments, grbl's 16 planned moves don't.
    #[test]
    fn resume_goes_back_past_the_planned_moves_of_a_file_full_of_comments() {
        let n = moves_gone_back(&zigzag(3), 200);
        assert!(n >= 16, "{n} moves back, grbl had 16 of them still to cut");
    }

    /// CODE-REVIEW-2026-12-21, open: grblHAL plans about 35 moves ahead: resumed 20 lines back, 15 moves are never cut.
    #[test]
    fn resume_goes_back_past_what_grblhal_plans() {
        let n = moves_gone_back(&zigzag(0), 80);
        assert!(n >= 35, "{n} moves back");
    }

    /// REVIEW-2026-12-30 D12 (on the open list): which way the axes count is known, and the travel check takes either.
    #[test]
    fn the_travel_check_uses_the_direction_the_axes_were_seen_to_count_in() {
        let (l, _) = at_zero("G20 G90\nM3 S9000\nG0 X-12 Y0 Z0.2\nG1 Z-0.1 F20\nG1 X-7 F60\nG0 Z0.2\nM5\n");
        assert!(l.st.mpos.x > 4.9, "it counts up from home");
        let (errors, _) = l.start_check();
        assert!(errors.iter().any(|e| e.contains("travel")), "machine X -7 to -2 on an axis that runs 0 to 60: {errors:?}");
    }

    /// Stock grbl says nothing more after a limit: that is an alarm to unlock, not a controller that died.
    #[test]
    fn an_alarm_with_nothing_after_it_stays_an_alarm() {
        let mut l = Link::default();
        l.connect_sim();
        let mut t = 0.0;
        settle(&mut l, &mut t);
        l.home();
        settle(&mut l, &mut t);
        l.incoming(b"ALARM:1\r\n");
        assert!(l.alarm() && l.c.heard.is_none(), "{}", l.state());
        // the same after a homing run that took long and failed
        (l.c.heard, l.c.home_wait) = (Some(t - 30.0), true);
        l.incoming(b"ALARM:9\r\n");
        assert!(l.c.heard.is_none() && l.last_error.contains("ALARM 9"), "{}", l.last_error);
    }
}
