//! What one run may read and hold. The lab, the previews and the journal keep
//! their own, much smaller limits.
use crate::ReadError;

/// The largest CSV file or workbook that a step reads.
pub const MAX_TABLE_FILE_BYTES: usize = 32 * 1024 * 1024;
/// The largest file that becomes one Text value.
pub const MAX_TEXT_FILE_BYTES: usize = 1024 * 1024;
/// The most cells of one table, empty ones and the header included.
pub const MAX_TABLE_CELLS: usize = 2_000_000;
/// The most text that the cells of one table hold together.
pub const MAX_TABLE_TEXT: usize = MAX_TABLE_FILE_BYTES;
/// The most columns of one table, as in Excel.
pub const MAX_TABLE_COLUMNS: usize = 16_384;
/// The most memory for the tables and file contents of one run, as estimated.
pub const MAX_RUN_DATA: usize = 512 * 1024 * 1024;

/// What there is too much of.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Quantity {
    FileBytes,
    DecodedBytes,
    TableColumns,
    TableCells,
    TableText,
    /// Estimated memory for the tables and file contents of the whole run.
    RunData,
}

/// How much there is, and how much is allowed. Never what it is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Excess {
    pub what: Quantity,
    pub found: u64,
    pub limit: u64,
}

impl Quantity {
    pub(crate) fn within(self, found: u64, limit: usize) -> Result<(), Excess> {
        let limit = limit as u64;
        if found > limit {
            return Err(Excess {
                what: self,
                found,
                limit,
            });
        }
        Ok(())
    }
}

impl From<Excess> for ReadError {
    fn from(excess: Excess) -> Self {
        Self::OverLimit(excess)
    }
}
