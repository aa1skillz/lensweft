//! Which column of one table belongs to which column of another, from what is
//! in them. A name says little: both tables can have a Date that means another
//! day. Without a clear answer there is none, and the user chooses.
use super::*;
use crate::catalog::fold_search;
use lensweft_runtime::csv::DataTable;
use std::collections::{HashSet, hash_map::RandomState};
use std::hash::BuildHasher;

/// Wider tables are looked at no further than this.
const COLUMNS: usize = 40;

/// Two columns that belong together, by their names.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Found {
    pub(super) names: [String; 2],
    /// Some cells are the same only when capital letters do not count.
    pub(super) ignore_case: bool,
    /// How many different values the second column has, and how many of them
    /// are in the first.
    pub(super) of: usize,
    pub(super) shared: usize,
}

struct Cells {
    name: String,
    /// The different values without the spaces around them, as they are and
    /// without capital letters.
    exact: HashSet<u64>,
    folded: HashSet<u64>,
    /// Cells that are not empty.
    filled: usize,
    /// Days, amounts and small numbers are often the same by chance.
    chance: bool,
}

impl Cells {
    /// Nearly every row has a value of its own, so a value tells the row.
    fn tells_rows(&self) -> bool {
        self.folded.len() * 20 >= self.filled * 19
    }
}

fn columns(
    table: &DataTable,
    hash: &RandomState,
    stopped: &dyn Fn() -> bool,
) -> Option<Vec<Cells>> {
    let names: Vec<_> = table.columns().map(|column| column.name).collect();
    let mut all = Vec::new();
    for (at, name) in names.iter().enumerate().take(COLUMNS) {
        // The form could not say which of the two is meant.
        if names.iter().filter(|other| *other == name).count() > 1 {
            continue;
        }
        let mut cells = Cells {
            name: (*name).to_owned(),
            exact: HashSet::new(),
            folded: HashSet::new(),
            filled: 0,
            chance: !data_page::readings(table, at, stopped)?.is_empty(),
        };
        for (line, row) in table.rows().iter().enumerate() {
            if line % 1024 == 0 && stopped() {
                return None;
            }
            let cell = row.cells().get(at).map_or("", |cell| cell.trim());
            if cell.is_empty() {
                continue;
            }
            cells.filled += 1;
            cells.exact.insert(hash.hash_one(cell));
            cells.folded.insert(hash.hash_one(cell.to_lowercase()));
        }
        if !cells.folded.is_empty() {
            all.push(cells);
        }
    }
    Some(all)
}

struct Match<'a> {
    sides: [&'a Cells; 2],
    shared: usize,
    /// Of a hundred values of the column with fewer, those that the other has.
    share: usize,
    same_name: bool,
}

/// The pair that the cells speak for, or none when they leave a doubt.
pub(super) fn found(tables: [&DataTable; 2], stopped: &dyn Fn() -> bool) -> Option<Found> {
    let hash = RandomState::new();
    let left = columns(tables[0], &hash, stopped)?;
    let right = columns(tables[1], &hash, stopped)?;
    let mut all = Vec::new();
    for one in &left {
        for other in &right {
            if stopped() {
                return None;
            }
            if one.chance != other.chance || !(one.tells_rows() || other.tells_rows()) {
                continue;
            }
            let shared = one.folded.intersection(&other.folded).count();
            let share = shared * 100 / one.folded.len().min(other.folded.len());
            let same_name = fold_search(one.name.trim()) == fold_search(other.name.trim());
            // One value in common can be chance as well.
            let enough = shared >= 2 || (same_name && share == 100);
            if enough && share >= if one.chance { 95 } else { 50 } {
                all.push(Match {
                    sides: [one, other],
                    shared,
                    share,
                    same_name,
                });
            }
        }
    }
    // Codes and names say more than days and numbers, however many of those fit.
    if all.iter().any(|one| !one.sides[0].chance) {
        all.retain(|one| !one.sides[0].chance);
    }
    let best = all.iter().max_by_key(|one| (one.share, one.same_name))?;
    let [one, other] = best.sides;
    // Numbers that fit need the name to say the same.
    if one.chance && !best.same_name {
        return None;
    }
    let rival = |rival: &&Match<'_>| {
        !std::ptr::eq(*rival, best)
            && rival.share + 20 > best.share
            && (one.chance || rival.same_name || !best.same_name)
    };
    if all.iter().any(|one| rival(&one)) {
        return None;
    }
    Some(Found {
        names: [one.name.clone(), other.name.clone()],
        ignore_case: one.exact.intersection(&other.exact).count() < best.shared,
        of: other.folded.len(),
        shared: best.shared,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guess(left: &str, right: &str) -> Option<(String, String, bool)> {
        let table = |text: &str| result_export::tests::read_table(text.as_bytes());
        let found = found([&table(left), &table(right)], &|| false)?;
        let [left, right] = found.names;
        Some((left, right, found.ignore_case))
    }

    const ORDERS: &str = "Order,Customer,Date,Amount\n\
        DH-001,An,2026-12-01,1.250.000\nDH-002,Binh,2026-12-01,480.000\n\
        DH-003,Hoang,2026-12-03,2.000.000\nDH-004,Dung,2026-12-05,990.000\n\
        DH-005,Minh,2026-12-08,3.100.000\nDH-006,Ha,2026-12-09,150.000\n";

    fn is(found: Option<(String, String, bool)>, left: &str, right: &str, case: bool) {
        assert_eq!(found, Some((left.into(), right.into(), case)));
    }

    #[test]
    fn the_order_number_wins_over_a_date_with_the_same_name() {
        let payments = "Date,For order,Paid\n2026-12-01,DH-001,1.000.000\n\
            2026-12-02, dh-002,480.000\n2026-12-03,DH-099,70.000\n\
            2026-12-09,DH-001,250.000\n2026-12-10,DH-006,150.000\n";
        is(guess(ORDERS, payments), "Order", "For order", true);
        is(guess(payments, ORDERS), "For order", "Order", true);
    }

    #[test]
    fn a_name_alone_or_a_day_alone_is_no_answer() {
        // Every day is in the other table, and still another table has more.
        assert_eq!(
            guess(ORDERS, "Date,Truck\n2026-12-01,T1\n2026-12-02,T2\n"),
            None
        );
        assert_eq!(guess(ORDERS, "Order,Truck\nX-1,T1\nX-2,T2\n"), None);
        assert_eq!(guess(ORDERS, "Order,Truck\n"), None);
    }

    #[test]
    fn numbers_need_the_same_name_and_no_other_pair_that_fits() {
        let customers = "Id,Name\n1,An\n2,Binh\n3,Dung\n4,Ha\n";
        is(
            guess("Id,Note\n2,x\n3,y\n4,z\n", customers),
            "Id",
            "Id",
            false,
        );
        assert_eq!(guess("Customer,Note\n2,x\n3,y\n4,z\n", customers), None);
        // Both the number of the order and that of the customer fit.
        assert_eq!(guess("Id,Customer\n1,4\n2,3\n3,1\n", customers), None);
    }

    #[test]
    fn two_pairs_that_fit_alike_leave_the_choice_open() {
        let left = "Code,Old code,Item\nA,B,1\nB,A,2\nC,C,3\n";
        assert_eq!(guess(left, "Part,Box\nA,x\nB,y\nC,z\n"), None);
        // Then the name decides.
        is(
            guess(left, "Code,Box\nA,x\nB,y\nC,z\n"),
            "Code",
            "Code",
            false,
        );
    }

    #[test]
    fn a_column_with_few_values_joins_nothing() {
        let left = "Region,Shop\nNorth,S1\nNorth,S2\nSouth,S3\nSouth,S4\n";
        let right = "Region,Driver\nNorth,D1\nNorth,D2\nSouth,D3\nSouth,D4\n";
        assert_eq!(guess(left, right), None);
    }
}
