use super::*;
use RowState::{Different, OnlyFirst, OnlySecond, Same};

/// Halfway between the two tables.
const MIDDLE: f32 = HEIGHT / 2.;

fn weave(states: Vec<RowState>, omitted: bool) -> Weave {
    Weave::new(Strands::Rows(states.into()), omitted)
}

#[test]
fn every_thread_leads_to_its_row_and_back() {
    let all = vec![Same, Different, Same, OnlyFirst, OnlySecond, Same];
    let whole = weave(all.clone(), false);
    for at in 0..all.len() {
        assert_eq!(whole.place_of(at), Some(at));
        assert_eq!(whole.of_place(at), Some(at));
    }
    // The step left the equal ones out, so only the others have a row.
    let few = weave(all, true);
    assert_eq!(
        [0, 1, 3, 4, 5].map(|at| few.place_of(at)),
        [None, Some(0), Some(1), Some(2), None]
    );
    assert_eq!(
        [0, 1, 2, 3].map(|place| few.of_place(place)),
        [Some(1), Some(3), Some(4), None]
    );
    // A press on an equal one goes to the row that follows, or to the last.
    assert_eq!(few.place_after(0), Some(0));
    assert_eq!(few.place_after(2), Some(1));
    assert_eq!(few.place_after(5), Some(2));
    assert_eq!(weave(vec![Same; 3], true).place_after(1), None);
}

#[test]
fn the_keys_go_from_one_difference_to_the_next() {
    let few = weave(
        vec![Same, Different, Same, OnlyFirst, Different, Same],
        true,
    );
    let walk = |only: Option<RowState>, back: bool| {
        let mut at = None;
        let mut seen = Vec::new();
        while let Some(next) = few.beside(at, back, only) {
            seen.push(next);
            at = Some(next);
        }
        seen
    };
    assert_eq!(walk(None, false), [1, 3, 4]);
    assert_eq!(walk(None, true), [4, 3, 1]);
    // With one kind chosen the others are passed over.
    assert_eq!(walk(Some(Different), false), [1, 4]);
    assert!(walk(Some(OnlySecond), false).is_empty());
}

#[test]
fn a_press_finds_the_thread_under_it() {
    let few = weave(vec![Different; 10], false);
    // Ten threads stand 40 px apart, each in the middle of its place.
    assert_eq!(few.grouped(400.), 1);
    for at in 0..10 {
        assert_eq!(
            few.at((at as f32 * 40. + 20., MIDDLE), (400., HEIGHT)),
            Some(at)
        );
    }
    // A short cloth ends before the band does.
    assert_eq!(few.at((900., MIDDLE), (1000., HEIGHT)), None);
}

#[test]
fn forty_thousand_rows_are_all_in_a_group() {
    let mut states = vec![Same; 40_000];
    for at in [0, 12_345, 12_347, 39_999] {
        states[at] = Different;
    }
    let cloth = weave(states, true);
    let width = 1200.;
    let gap = cloth.gap(width);
    assert_eq!(cloth.grouped(width), 100);
    let groups = cloth.groups(width, gap);
    let rows: u32 = groups.iter().flat_map(|group| group.counts).sum();
    assert_eq!(rows, 40_000);
    // A group with one difference among a hundred equal rows still shows it,
    // and a press there goes to the first of them.
    let marked = groups.iter().filter(|group| group.counts[0] > 0);
    let marked: Vec<_> = marked.map(|group| (group.counts[0], group.leads)).collect();
    assert_eq!(marked, [(1, 0), (2, 12_345), (1, 39_999)]);
    assert_eq!(
        cloth.at((12_346. * gap, MIDDLE), (width, HEIGHT)),
        Some(12_345)
    );
    // The same width asks for no new work.
    assert!(Rc::ptr_eq(&groups, &cloth.groups(width, gap)));
}

#[test]
fn without_the_pairs_only_the_rows_of_the_result_are_known() {
    let rows = weave(vec![Different, OnlyFirst], true);
    assert!(!rows.is_known());
    assert_eq!(rows.sizes, [2, 2]);
}
