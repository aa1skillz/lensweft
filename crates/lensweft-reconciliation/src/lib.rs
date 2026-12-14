//! Pure business projections over complete, bounded csv.read snapshots.
//! No path, grant, workflow dispatch or publication authority.
use lensweft_runtime::csv::DataTable;
use rust_decimal::Decimal;
use std::collections::BTreeMap;

pub mod payroll;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Invoice,
    Payment,
}

/// Row indexes are zero-based within the original snapshot. No cell values in errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidTolerance,
    InvalidSchema(Side),
    MissingKey { side: Side, row: usize },
    InvalidAmount { side: Side, row: usize },
    Overflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Matched,
    Difference,
    DuplicateInvoice,
    DuplicatePayment,
    DuplicateBoth,
    MissingPayment,
    OrphanPayment,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub row: usize,
    pub amount: Decimal,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Group<'a> {
    pub invoice_id: &'a str,
    pub invoices: Vec<Entry>,
    pub payments: Vec<Entry>,
    pub outcome: Outcome,
    /// Includes every row even when pairing is ambiguous.
    pub totals: Totals,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Report<'a> {
    pub matched: Vec<Group<'a>>,
    pub exceptions: Vec<Group<'a>>,
    pub matched_totals: Totals,
    pub exception_totals: Totals,
    pub totals: Totals,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Totals {
    pub invoices: Decimal,
    pub payments: Decimal,
    /// Signed invoice sum minus payment sum.
    pub difference: Decimal,
}

// R2 Decimal syntax, narrowed to the B02 fixture's two-place monetary scale.
// from_str_exact alone also accepts non-contract forms such as underscores.
fn money(text: &str) -> Option<Decimal> {
    // Sign, 27 integral digits, decimal point and two fractional digits.
    if text.len() > 31 {
        return None;
    }
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, "00"));
    if whole.is_empty()
        || (whole.starts_with('0') && whole.len() > 1)
        || !(1..=2).contains(&fraction.len())
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let mut value = Decimal::from_str_exact(text).ok()?;
    value.rescale(2);
    (value.scale() == 2).then_some(value)
}

// Each input has scale 2. Widen the 96-bit mantissas during aggregation so
// credits cancel debits even when an intermediate sum would exceed Decimal.
// The snapshot byte limit bounds row count well below the i128 capacity.
fn sum(mut amounts: impl Iterator<Item = Decimal>) -> Result<Decimal, Error> {
    let cents = amounts.try_fold(0i128, |total, amount| {
        debug_assert_eq!(amount.scale(), 2);
        total.checked_add(amount.mantissa()).ok_or(Error::Overflow)
    })?;
    Decimal::try_from_i128_with_scale(cents, 2).map_err(|_| Error::Overflow)
}

impl Totals {
    fn new(invoices: Decimal, payments: Decimal) -> Result<Self, Error> {
        Ok(Self {
            invoices,
            payments,
            // Decimal may lower the scale on overflow. Never accept rounding.
            difference: invoices
                .checked_sub(payments)
                .filter(|v| v.scale() == 2)
                .ok_or(Error::Overflow)?,
        })
    }

    fn for_groups(groups: &[Group<'_>]) -> Result<Self, Error> {
        Self::new(
            sum(groups.iter().map(|g| g.totals.invoices))?,
            sum(groups.iter().map(|g| g.totals.payments))?,
        )
    }
}

#[derive(Default)]
struct Rows {
    invoices: Vec<Entry>,
    payments: Vec<Entry>,
}

fn collect<'a>(
    table: &'a DataTable,
    side: Side,
    groups: &mut BTreeMap<&'a str, Rows>,
) -> Result<(), Error> {
    let mut names = table.columns().map(|column| column.name);
    let (key, amount) = match (names.next(), names.next(), names.next()) {
        (Some("invoice_id"), Some("amount"), None) => (0, 1),
        (Some("amount"), Some("invoice_id"), None) => (1, 0),
        _ => return Err(Error::InvalidSchema(side)),
    };
    for (row, record) in table.rows().iter().enumerate() {
        // csv.read already validated record width and non-null Text cells.
        let id = record.cells()[key].as_str();
        if id.trim().is_empty() {
            return Err(Error::MissingKey { side, row });
        }
        let amount = money(&record.cells()[amount]).ok_or(Error::InvalidAmount { side, row })?;
        let rows = groups.entry(id).or_default();
        let entries = match side {
            Side::Invoice => &mut rows.invoices,
            Side::Payment => &mut rows.payments,
        };
        entries.push(Entry { row, amount });
    }
    Ok(())
}

/// One-to-one by exact Text ID. Both partitions sort by ID, preserving source
/// order within each group. Tolerance is inclusive and nonnegative. Reject
/// invalid input atomically, including invalid amounts inside duplicate groups.
pub fn reconcile<'a>(
    invoices: &'a DataTable,
    payments: &'a DataTable,
    tolerance: &str,
) -> Result<Report<'a>, Error> {
    let tolerance = money(tolerance)
        .filter(|v| *v >= Decimal::ZERO)
        .ok_or(Error::InvalidTolerance)?;
    let mut groups = BTreeMap::new();
    collect(invoices, Side::Invoice, &mut groups)?;
    collect(payments, Side::Payment, &mut groups)?;

    let mut matched = Vec::new();
    let mut exceptions = Vec::new();
    for (invoice_id, Rows { invoices, payments }) in groups {
        let totals = Totals::new(
            sum(invoices.iter().map(|r| r.amount))?,
            sum(payments.iter().map(|r| r.amount))?,
        )?;
        let outcome = match (invoices.len(), payments.len()) {
            (2.., 2..) => Outcome::DuplicateBoth,
            (2.., _) => Outcome::DuplicateInvoice,
            (_, 2..) => Outcome::DuplicatePayment,
            (0, _) => Outcome::OrphanPayment,
            (_, 0) => Outcome::MissingPayment,
            (1, 1) if totals.difference.abs() <= tolerance => Outcome::Matched,
            (1, 1) => Outcome::Difference,
        };
        let group = Group {
            invoice_id,
            invoices,
            payments,
            outcome,
            totals,
        };
        if outcome == Outcome::Matched {
            matched.push(group);
        } else {
            exceptions.push(group);
        }
    }
    let matched_totals = Totals::for_groups(&matched)?;
    let exception_totals = Totals::for_groups(&exceptions)?;
    let totals = Totals::new(
        sum([matched_totals.invoices, exception_totals.invoices].into_iter())?,
        sum([matched_totals.payments, exception_totals.payments].into_iter())?,
    )?;
    Ok(Report {
        matched,
        exceptions,
        matched_totals,
        exception_totals,
        totals,
    })
}
