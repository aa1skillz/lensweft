//! O1 private, read-only fixture boundary. Not a file.read grant or an OOXML
//! validator for arbitrary input. Calamine receives only digest-pinned members.
use calamine::{DataRef, Reader, SheetType, SheetVisible, Xlsx};
use lensweft_wait::{Deadline, WaitControl, WaitError};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};
use zip::ZipArchive;

pub(super) const PACK_SHA: &str =
    "0aa638205b404585e36801883da264d4a36242faa23ababf47fababda29346bf";
const PACK_BYTES: usize = 194813;
pub(super) const MEMBER_BYTES: usize = 5500;
const SHEET: &str = "Ledger";
const PARTS: [&str; 10] = [
    "[Content_Types].xml",
    "_rels/.rels",
    "xl/_rels/workbook.xml.rels",
    "xl/worksheets/sheet1.xml",
    "xl/workbook.xml",
    "xl/sharedStrings.xml",
    "xl/styles.xml",
    "xl/theme/theme1.xml",
    "docProps/core.xml",
    "docProps/app.xml",
];

#[derive(Debug, PartialEq)]
pub(super) enum Reject {
    Limit,
    Package,
    Scope,
    Occupied,
    #[cfg(target_os = "linux")]
    Busy,
    #[cfg(target_os = "linux")]
    Worker,
    #[cfg(target_os = "linux")]
    Cleanup,
    Workbook,
    Sheet,
    InvalidRange,
    PartialRange,
    OutsideRange,
    Numeric,
    Temporal,
    CellError,
    Stale,
    Interrupted(WaitError),
    Shape,
    Formula,
    Literal,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Source<'a> {
    pub member: &'a str,
    pub digest: &'a str,
}

#[derive(Clone, Copy)]
pub(super) struct Request<'a> {
    pub source: Source<'a>,
    pub sheet: &'a str,
    pub range: Option<&'a str>,
    pub payment: bool,
    pub rows: u32,
}

#[derive(Clone, Copy)]
pub(super) struct Permit<'a> {
    pub source: Source<'a>,
    pub exact_range: Option<&'a str>,
    pub deadline: Deadline,
    pub control: &'a WaitControl,
    // The authority, not the reader, owns the original binding and revision.
    // Must remain false after that revision is withdrawn.
    pub current: &'a dyn Fn() -> bool,
}

impl Permit<'_> {
    pub(super) fn check(&self) -> Result<(), Reject> {
        self.control.check().map_err(Reject::Interrupted)?;
        let current = (self.current)();
        self.control.check().map_err(Reject::Interrupted)?;
        if !current {
            return Err(Reject::Stale);
        }
        if self.deadline.remaining().is_zero() {
            return Err(Reject::Interrupted(WaitError::TimedOut));
        }
        Ok(())
    }

    pub(super) fn admit(&self, request: Request<'_>) -> Result<(), Reject> {
        self.check()?;
        let name = self.source.member;
        if !(1..=32).contains(&name.len())
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            || self.source.digest.len() != 64
            || !self.source.digest.bytes().all(|b| b.is_ascii_hexdigit())
            || request.source != self.source
            || request.sheet != SHEET
            || self.exact_range != request.range
            || !(1..=8).contains(&request.rows)
        {
            return Err(Reject::Scope);
        }
        if request.range.is_some() {
            crate::selection::revalidate(request)?;
        }
        Ok(())
    }
}

fn bounded(
    input: impl Read,
    limit: usize,
    mut check: impl FnMut() -> Result<(), Reject>,
) -> Result<Vec<u8>, Reject> {
    let mut reader = input.take(limit as u64 + 1);
    let mut bytes = Vec::new();
    let mut chunk = [0; 1024];
    loop {
        check()?;
        let n = reader.read(&mut chunk).map_err(|_| Reject::Package)?;
        if n == 0 {
            check()?;
            return Ok(bytes);
        }
        if bytes.len() + n > limit {
            return Err(Reject::Limit);
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
}

// A staging buffer only, not a public DataTable constructor or second registry.
// The first pair is always the validated header in physical source order.
pub(super) struct Snapshot<'a> {
    original: Permit<'a>,
    pairs: Vec<[String; 2]>,
}

impl<'a> Snapshot<'a> {
    // Use the original authority, control and absolute deadline at both
    // boundaries. A caller cannot provide a replacement permit or borrow rows
    // past the final check. The consumer must not disclose intermediate data.
    pub fn project<T>(&self, consume: impl FnOnce(&[[String; 2]]) -> T) -> Result<T, Reject> {
        self.original.check()?;
        let output = consume(&self.pairs);
        self.original.check()?;
        Ok(output)
    }

    pub fn exact_range(&self) -> Option<&str> {
        self.original.exact_range
    }

    // The only worker-result constructor. The scope and the whole ordered
    // projection must agree with the independent oracle before any caller
    // may inspect a value. This cannot admit general-purpose input.
    #[cfg(target_os = "linux")]
    pub(super) fn verified_reply(
        original: Permit<'a>,
        request: Request<'_>,
        pairs: Vec<[String; 2]>,
    ) -> Result<Self, Reject> {
        original.admit(request)?;
        crate::selection::revalidate(request)?;
        if pairs.len() != request.rows as usize + 1 {
            return Err(Reject::Shape);
        }
        let (_, expected) = crate::oracle(request.source.member);
        let mut digest = Sha256::new();
        for (row, pair) in pairs.iter().enumerate() {
            original.check()?;
            for (column, value) in pair.iter().enumerate() {
                digest.update([row as u8 + 1, column as u8 + 1]);
                digest.update(
                    u32::try_from(value.len())
                        .map_err(|_| Reject::Limit)?
                        .to_be_bytes(),
                );
                digest.update(value.as_bytes());
            }
        }
        if format!("{:x}", digest.finalize()) != expected {
            return Err(Reject::Stale);
        }
        original.check()?;
        Ok(Self { original, pairs })
    }

    // DataTable row/column ordinals -> one-based original Excel coordinates.
    pub fn origin(
        &self,
        row: usize,
        col: usize,
    ) -> Option<(Source<'a>, &'static str, usize, usize)> {
        if row >= self.pairs.len() - 1 || col >= 2 {
            return None;
        }
        Some((self.original.source, SHEET, row + 2, col + 1))
    }
}

// Outer digest authenticates member names, relationships and all compressed
// streams *before* parsing. No path entry point or arbitrary workbook API.
pub(super) struct Pack(ZipArchive<Cursor<Vec<u8>>>);

impl Pack {
    pub fn verified(input: impl Read) -> Result<Self, Reject> {
        let bytes = bounded(input, PACK_BYTES, || Ok(()))?;
        if bytes.len() != PACK_BYTES || format!("{:x}", Sha256::digest(&bytes)) != PACK_SHA {
            return Err(Reject::Package);
        }
        Ok(Self(
            ZipArchive::new(Cursor::new(bytes)).map_err(|_| Reject::Package)?,
        ))
    }

    pub fn read<'a>(
        &mut self,
        request: Request<'_>,
        permit: &Permit<'a>,
    ) -> Result<Snapshot<'a>, Reject> {
        let bytes = self.acquire(request, permit)?;
        let pairs = decode(&bytes, request, || permit.check())?;
        Ok(Snapshot {
            original: *permit,
            pairs,
        })
    }

    pub(super) fn acquire(
        &mut self,
        request: Request<'_>,
        permit: &Permit<'_>,
    ) -> Result<Vec<u8>, Reject> {
        permit.admit(request)?;
        let source = request.source;
        let path = format!(
            "Lensweft-Office/evidence/fx/fixtures/{}.xlsx",
            source.member
        );
        let file = self.0.by_name(&path).map_err(|_| Reject::Package)?;
        let bytes = bounded(file, MEMBER_BYTES, || permit.check())?;
        if format!("{:x}", Sha256::digest(&bytes)) != source.digest {
            return Err(Reject::Stale);
        }

        Ok(bytes)
    }
}

// Child ingress is even narrower than Pack::read: only the six exact known
// members can reach a workbook parser. Never trust a digest from the wire.
#[cfg(target_os = "linux")]
pub(super) fn decode_worker(
    bytes: &[u8],
    request: Request<'_>,
    progress: impl FnMut() -> Result<(), Reject>,
) -> Result<Vec<[String; 2]>, Reject> {
    crate::selection::revalidate(request)?;
    if bytes.len() > MEMBER_BYTES {
        return Err(Reject::Limit);
    }
    if format!("{:x}", Sha256::digest(bytes)) != request.source.digest {
        return Err(Reject::Stale);
    }
    decode(bytes, request, progress)
}

fn decode(
    bytes: &[u8],
    request: Request<'_>,
    mut check: impl FnMut() -> Result<(), Reject>,
) -> Result<Vec<[String; 2]>, Reject> {
    // Meter declared and actual bytes. A known outer digest additionally
    // constrains Calamine's internal passes over the same immutable bytes.
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| Reject::Package)?;
    if archive.len() != PARTS.len() {
        return Err(Reject::Package);
    }
    let mut remaining = 16384;
    for name in PARTS {
        check()?;
        let part = archive.by_name(name).map_err(|_| Reject::Package)?;
        let declared = part.size();
        let limit = remaining.min(8192);
        if declared > limit as u64 {
            return Err(Reject::Limit);
        }
        let actual = bounded(part, limit, &mut check)?.len();
        if actual as u64 != declared {
            return Err(Reject::Package);
        }
        remaining -= actual;
    }

    check()?;
    let mut book = Xlsx::new(Cursor::new(bytes)).map_err(|_| Reject::Package)?;
    let [sheet] = book.sheets_metadata() else {
        return Err(Reject::Shape);
    };
    if sheet.name != SHEET
        || sheet.visible != SheetVisible::Visible
        || sheet.typ != SheetType::WorkSheet
    {
        return Err(Reject::Shape);
    }
    let mut cells = book
        .worksheet_cells_reader(SHEET)
        .map_err(|_| Reject::Package)?;
    let rows = request.rows;
    let dim = cells.dimensions();
    if dim.start != (0, 0) || dim.end != (rows, 1) {
        return Err(Reject::Shape);
    }
    let header = if request.payment {
        ["amount", "invoice_id"]
    } else {
        ["invoice_id", "amount"]
    };
    let mut pairs = Vec::new();
    let mut budget = lensweft_runtime::MAX_BYTES;
    for row in 0..=rows {
        let mut pair = [String::new(), String::new()];
        for (col, label) in header.iter().enumerate() {
            check()?;
            let cell = cells
                .next_cell_with_formula_metadata()
                .map_err(|_| Reject::Package)?
                .ok_or(Reject::Shape)?;
            if cell.pos != (row, col as u32) {
                return Err(Reject::Shape);
            }
            if cell.formula.is_some() {
                return Err(Reject::Formula);
            }
            let value = literal(cell.value)?;
            if row == 0 && value != *label {
                return Err(Reject::Shape);
            }
            // Include the I0 oracle adapter's one separator per cell.
            budget = budget.checked_sub(value.len() + 1).ok_or(Reject::Limit)?;
            pair[col] = value.to_owned();
        }
        pairs.push(pair);
    }
    if cells
        .next_cell_with_formula_metadata()
        .map_err(|_| Reject::Package)?
        .is_some()
    {
        return Err(Reject::Shape);
    }
    drop(cells);
    // These calls advance distinct iterators. A single default style
    // makes the format invariant explicit for every physical coordinate.
    let mut styles = book
        .worksheet_cells_reader(SHEET)
        .map_err(|_| Reject::Package)?;
    for i in 0..2 * (rows + 1) {
        check()?;
        let (cell, style) = styles
            .next_cell_with_style_id()
            .map_err(|_| Reject::Package)?
            .ok_or(Reject::Shape)?;
        if cell.get_position() != (i / 2, i % 2) || style != 0 {
            return Err(Reject::Shape);
        }
    }
    if styles
        .next_cell_with_style_id()
        .map_err(|_| Reject::Package)?
        .is_some()
    {
        return Err(Reject::Shape);
    }
    check()?;
    Ok(pairs)
}

fn literal(value: DataRef<'_>) -> Result<&str, Reject> {
    // No conversion of numeric IDs or money, dates, blanks or formula caches.
    let text = match value {
        DataRef::SharedString(text) => text,
        DataRef::Float(_) | DataRef::Int(_) => return Err(Reject::Numeric),
        DataRef::DateTime(_) | DataRef::DateTimeIso(_) | DataRef::DurationIso(_) => {
            return Err(Reject::Temporal)
        }
        DataRef::Error(_) => return Err(Reject::CellError),
        _ => return Err(Reject::Literal),
    };
    if text.trim().is_empty() || text.contains([',', '"', '\r', '\n']) {
        return Err(Reject::Literal);
    }
    Ok(text)
}

#[test]
fn admission_fails_before_zip() {
    assert_eq!(bounded(&b"abc"[..], 3, || Ok(())).unwrap().len(), 3);
    assert!(matches!(Pack::verified(&b""[..]), Err(Reject::Package)));
    assert!(matches!(
        Pack::verified(vec![0; PACK_BYTES].as_slice()),
        Err(Reject::Package)
    ));
    assert!(matches!(
        Pack::verified(vec![0; PACK_BYTES + 1].as_slice()),
        Err(Reject::Limit)
    ));
}

#[test]
fn no_lossy_inference() {
    use calamine::{ExcelDateTime, ExcelDateTimeType};
    for (serial, epoch) in [(60., false), (46023., false), (44561., true)] {
        let date = ExcelDateTime::new(serial, ExcelDateTimeType::DateTime, epoch);
        assert_eq!(literal(DataRef::DateTime(date)), Err(Reject::Temporal));
    }
    for cell in [
        DataRef::DateTimeIso("2026-01-01".into()),
        DataRef::DurationIso("PT1S".into()),
    ] {
        assert_eq!(literal(cell), Err(Reject::Temporal));
    }
    assert_eq!(
        literal(DataRef::Error(calamine::CellErrorType::NA)),
        Err(Reject::CellError)
    );
    for cell in [DataRef::Int(7), DataRef::Float(0.1)] {
        assert_eq!(literal(cell), Err(Reject::Numeric));
    }
    for cell in [DataRef::Bool(false), DataRef::Empty] {
        assert_eq!(literal(cell), Err(Reject::Literal));
    }
    for text in ["007", "01/2026", "9007199254740993.01", "Đơn", "Đo\u{31b}n"] {
        assert_eq!(literal(DataRef::SharedString(text)), Ok(text));
    }
}

#[test]
fn bounded_read_checks_each_chunk_and_eof() {
    use std::cell::Cell;
    let bytes = [0u8; 2048];
    for step in 1..=4 {
        let calls = Cell::new(0);
        let result = bounded(bytes.as_slice(), bytes.len(), || {
            calls.set(calls.get() + 1);
            if calls.get() == step {
                Err(Reject::Stale)
            } else {
                Ok(())
            }
        });
        assert_eq!(result, Err(Reject::Stale));
        assert_eq!(calls.get(), step);
    }
}

#[test]
fn projection_does_not_reset_expired_deadline() {
    use lensweft_wait::StopSignal;
    let control = StopSignal::default().control();
    let deadline = Deadline::after(std::time::Duration::from_millis(1)).unwrap();
    let snapshot = Snapshot {
        original: Permit {
            exact_range: None,
            source: Source {
                member: "synthetic",
                digest: PACK_SHA,
            },
            deadline,
            control: &control,
            current: &|| true,
        },
        pairs: vec![["invoice_id".to_owned(), "amount".to_owned()]],
    };
    let result = snapshot.project(|_| {
        std::thread::sleep(deadline.remaining());
        123
    });
    assert_eq!(result, Err(Reject::Interrupted(WaitError::TimedOut)));
}
