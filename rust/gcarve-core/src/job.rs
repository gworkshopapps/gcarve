//! Toolpath IR: what the CAM code produces and post-processors consume (C++ `core/job.h`). Units are inches.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MoveType {
    #[default]
    Rapid, // G0
    Linear, // G1
    ArcCw,  // G2
    ArcCcw, // G3
}

/// One move. Missing axes keep their previous value (modal). `i`/`j` = arc centre offset from the start (XY only).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Move {
    pub kind: MoveType,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub z: Option<f64>,
    pub i: f64,
    pub j: f64,
}

impl Move {
    pub fn rapid(x: Option<f64>, y: Option<f64>, z: Option<f64>) -> Self {
        Move { kind: MoveType::Rapid, x, y, z, ..Default::default() }
    }
    pub fn linear(x: Option<f64>, y: Option<f64>, z: Option<f64>) -> Self {
        Move { kind: MoveType::Linear, x, y, z, ..Default::default() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toolpath {
    pub name: String,
    /// overrides the operation's tool when >= 0 (e.g. the v-carve clearance pass)
    pub tool: i32,
    pub feed_xy: f64, // inches/min
    pub feed_z: f64,
    pub moves: Vec<Move>,
    /// cutter compensation the post writes round the cutting moves: 41 = G41 (cutter left), 42 = G42, 0 = none
    pub comp: u8,
    /// the plug of an Inlay toolpath: cut from a second board, so it never shares a file with the pocket
    pub plug: bool,
    /// A 3D toolpath: its bit cuts from above everywhere, so it may be lifted out and let down again anywhere along the
    /// cut (a long file in parts). Not so in a keyhole or T-slot, a thread, or a cut with cutter compensation.
    pub from_above: bool,
    /// Every stretch counts on the ones before it (adaptive clearing): the order of the cuts is part of the plan and is
    /// never changed for a shorter way.
    pub planned: bool,
}

/// No bit override by default (`tool` -1 = the operation's bit): 0 would send the moves to the first bit's file.
impl Default for Toolpath {
    fn default() -> Self {
        Toolpath { name: String::new(), tool: -1, feed_xy: 0.0, feed_z: 0.0, moves: Vec::new(), comp: 0, plug: false, from_above: false, planned: false }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub filename: String,
    /// preformatted by the caller, e.g. "09:09 PM, Tuesday December 17 2024"
    pub timestamp: String,
    /// e.g. `48.000" x 48.000" x 0.484"`
    pub material: String,
    /// e.g. `V-Bit (90 deg 0.5")`
    pub tool: String,
    pub rpm: i32,
    pub toolpaths: Vec<Toolpath>,
    /// header text: "Material Surface" or "Table"
    pub z_zero: String,
    /// extra header comment lines (e.g. the air-cut warning)
    pub notes: Vec<String>,
    /// tool-changer slot of the bit (T number in tool-change posts); 0 = numbered in order
    pub slot: i32,
    /// rotary job: the moves' Y is the A axis in degrees, written as A by the posts
    pub a_axis: bool,
    /// rotary along the machine's Y: the posts write the X words (the length) as Y and the Y words as A
    pub a_along_y: bool,
    /// the job's lift height (Job Setup "Lift for moves", inches above Z zero): the posts' {SAFEZ}
    pub safe_z: f64,
    /// board width, height, thickness (inches): {XLENGTH} {YLENGTH} {ZLENGTH}
    pub board: [f64; 3],
    /// Job Setup's park position (X / Y from the XY zero, inches): the posts' {XH} {YH} unless the post sets its own
    pub home: Option<[f64; 2]>,
    /// a plasma torch's job: [pierce height, pierce delay (s), cut height]; such a job is only ever written by
    /// `plasma::post`
    pub plasma: Option<[f64; 3]>,
    /// the torch's kerf width, inches
    pub kerf: f64,
    /// plasma air-cut / ghost run: the file traces the cuts with the torch never switched on
    pub torch_off: bool,
    /// the board on the machine: sheet, tile, an inlay's plug (1). A tool-change file holds one board's jobs only; the
    /// fourth number is the toolpath with "one file per toolpath" (0 = off), the last the part of a file split by time
    /// (`split::split_jobs`, 0 = whole): both start a new file the same way
    pub board_id: [i32; 5],
    /// work offset 54..=59 (Material::fixture), 0 = as the post writes it
    pub fixture: u8,
    /// where the board lies on the table (Material::table_shift): added to the moves once, by `cam::lay_on_table`
    pub table_at: Option<[f64; 2]>,
}

impl Default for Job {
    fn default() -> Self {
        Job {
            filename: String::new(),
            timestamp: String::new(),
            material: String::new(),
            tool: String::new(),
            rpm: 18000,
            toolpaths: Vec::new(),
            z_zero: "Material Surface".into(),
            notes: Vec::new(),
            slot: 0,
            a_axis: false,
            a_along_y: false,
            safe_z: 0.8,
            board: [0.0; 3],
            home: None,
            plasma: None,
            kerf: 0.0,
            torch_off: false,
            fixture: 0,
            table_at: None,
            board_id: [0; 5],
        }
    }
}
