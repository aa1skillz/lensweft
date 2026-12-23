//! Which item a loop is on, read from Runtime's iteration numbers only.
//! No item value reaches this file or any text it makes.
use super::*;
use lensweft_runtime::runtime_v1::{Event, Failure, MAX_EXECUTED_STEPS, MAX_LOOP_ITEMS, Phase};

/// The loops around a step, outermost first. A loop counts itself.
pub(super) fn loops_around(draft: &Draft, node: &Id) -> Vec<Id> {
    let Some((sequence, index)) = draft.root().locate(node) else {
        return Vec::new();
    };
    let mut loops: Vec<_> = sequence
        .scope
        .iter()
        .filter(|step| step.branch == lensweft_editor::Branch::Body)
        .map(|step| step.parent.clone())
        .collect();
    if let Node::ForEach { id, .. } = &sequence.nodes[index] {
        loops.push(id.clone());
    }
    loops
}

/// The latest item number and total of every loop seen so far.
#[derive(Default)]
pub(super) struct Position {
    items: HashMap<Id, (usize, usize)>,
    next: usize,
}

impl Position {
    pub(super) fn observe(&mut self, event: &Event) {
        match event.phase {
            Phase::Iteration { number, total } => {
                self.items.insert(event.node.clone(), (number, total));
            }
            // An inner loop starts again for every outer item.
            Phase::Started => {
                self.items.remove(&event.node);
            }
            _ => {}
        }
    }

    /// Live updates can be dropped. After a gap an older number may be wrong,
    /// so show none until each loop reports its next item.
    pub(super) fn observe_live(&mut self, ordinal: usize, event: &Event) {
        if ordinal != self.next {
            self.items.clear();
        }
        self.next = ordinal + 1;
        self.observe(event);
    }

    pub(super) fn of(&self, loops: &[Id]) -> Vec<(usize, usize)> {
        loops
            .iter()
            .filter_map(|id| self.items.get(id).copied())
            .collect()
    }
}

/// "item 3 of 12", with outer loops first: "item 1 of 2 › item 3 of 12".
pub(super) fn text(items: &[(usize, usize)], locale: Locale) -> Option<String> {
    (!items.is_empty()).then(|| {
        items
            .iter()
            .map(|(number, total)| match locale {
                Locale::En => format!("item {number} of {total}"),
                Locale::Vi => format!("phần tử {number}/{total}"),
            })
            .collect::<Vec<_>>()
            .join(" › ")
    })
}

/// A loop limit in plain words, naming the loop that hit it.
pub(super) fn limit(failure: Failure, name: &str, locale: Locale) -> Option<String> {
    let (items, steps) = (
        locale.quantity(MAX_LOOP_ITEMS),
        locale.quantity(MAX_EXECUTED_STEPS),
    );
    Some(match (failure, locale) {
        (Failure::LoopItemLimit, Locale::En) => {
            format!("The loop “{name}” has more than {items} items. Use a shorter list.")
        }
        (Failure::LoopItemLimit, Locale::Vi) => {
            format!("Vòng lặp “{name}” có hơn {items} phần tử. Hãy dùng danh sách ngắn hơn.")
        }
        (Failure::ExecutedStepLimit, Locale::En) => format!(
            "The run stopped in the loop “{name}” after {steps} steps. Use a shorter list or fewer steps inside the loop."
        ),
        (Failure::ExecutedStepLimit, Locale::Vi) => format!(
            "Lượt chạy dừng trong vòng lặp “{name}” sau {steps} bước. Hãy dùng danh sách ngắn hơn hoặc bớt bước trong vòng lặp."
        ),
        (Failure::Limit, Locale::En) => format!(
            "The run stopped in the loop “{name}” because its data grew too large. Use a shorter list or smaller values."
        ),
        (Failure::Limit, Locale::Vi) => format!(
            "Lượt chạy dừng trong vòng lặp “{name}” vì dữ liệu quá lớn. Hãy dùng danh sách ngắn hơn hoặc giá trị nhỏ hơn."
        ),
        _ => return None,
    })
}

impl Studio {
    /// Item number and total for a loop's own card, live or after the run.
    pub(super) fn run_loop_progress(&self, node: &Id) -> Option<String> {
        self.in_memory.as_ref()?.loop_progress(self, node)
    }
}
