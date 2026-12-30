//! JavaScript runs in a process of its own.
//! See [python] for the separate, full-user-rights CPython backend.
//!
//! The script gets the values that the person picked and gives values back. It
//! has no file, network, module, process or timer. The process is there so that
//! a stop always works: some built-in functions of the engine cannot be
//! interrupted from inside. It is an ordinary process of the user, so a fault in
//! the engine itself is not held back by the operating system.
mod engine;
pub mod python;
mod runner;

use serde::{Deserialize, Serialize};
use std::time::Duration;

pub use engine::worker_if_asked;
pub use runner::Runner;

pub const DEFAULT_TIME: Duration = Duration::from_secs(10);
pub const MAX_TIME: Duration = Duration::from_secs(5 * 60);
pub const MAX_CODE_BYTES: usize = 256 * 1024;
pub const MAX_LOGS: usize = 100;
/// Characters of one line of the log.
pub const MAX_LOG_CHARS: usize = 2_000;
/// All that goes in, or comes back, as it is sent.
pub const MAX_DATA_BYTES: usize = 64 * 1024 * 1024;
const MAX_MEMORY: usize = 256 * 1024 * 1024;
/// The largest whole number that JavaScript holds exactly, and its negative.
pub const MAX_WHOLE: i64 = (1 << 53) - 1;

/// A cell of a table. A date is its text form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cell {
    Text(String),
    Whole(i64),
    YesNo(bool),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Data {
    Text(String),
    Whole(i64),
    YesNo(bool),
    /// `2027-08-02`. The script sees this text.
    Date(String),
    List(Vec<String>),
    Table(Table),
    /// The text of any JSON.
    Json(String),
}

/// What the person says a result is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Text,
    Whole,
    YesNo,
    Date,
    List,
    Table,
    Json,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Script {
    pub code: String,
    pub inputs: Vec<(String, Data)>,
    pub results: Vec<(String, Kind)>,
    /// At most `MAX_TIME`.
    pub time: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Problem {
    /// The code cannot be read as JavaScript.
    Syntax {
        message: String,
        line: Option<u32>,
    },
    /// The code ended with an error of its own.
    Threw {
        message: String,
        line: Option<u32>,
    },
    /// It waits for something that never comes.
    NeverEnds,
    TimeLimit,
    MemoryLimit,
    /// It gave back something else than `{ name: value }`.
    NoResults,
    MissingResult(String),
    /// A name that no result has, and the kind that its value would fit.
    UnknownResult {
        name: String,
        kind: Option<Kind>,
    },
    WrongKind(String),
    /// Row counted from 1.
    WrongCell {
        result: String,
        row: usize,
        column: String,
    },
    /// The step names the columns of this result, and its rows have not this one.
    MissingColumn {
        result: String,
        column: String,
    },
    /// The rows have a column that the step does not name.
    UnknownColumn {
        result: String,
        column: String,
    },
    /// JSON that is longer than a run can hold.
    TooLong(String),
    /// A whole number that JavaScript cannot hold exactly.
    InexactNumber(String),
    /// Studio's portable integer boundary, independent of Python integer precision.
    PythonInexactNumber(String),
    /// Text with half of a character, such as an emoji that was cut in two.
    HalfCharacter,
    /// The rows of this result have a column without a name, or with a name that
    /// is too long to save.
    ColumnName(String),
    TooMuchData,
    TooMuchCode,
    Stopped,
    CannotStart,
    /// The process ended without an answer.
    Broken,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    /// What the script wrote with `console`, also when it failed.
    pub logs: Vec<String>,
    /// Some lines were left out or cut.
    pub logs_cut: bool,
    /// One value for each declared result, in that order.
    pub outcome: Result<Vec<Data>, Problem>,
}

/// One line of the worker's output.
#[derive(Serialize, Deserialize)]
enum Said {
    Log(String),
    LogsCut,
    End(Result<Vec<Data>, Problem>),
}
