//! While one table or value is chosen in Data, the steps that give or use it
//! stand out in the flowchart.
use super::*;
use crate::style::Family;
use std::collections::HashSet;

pub(in crate::studio) struct Lit {
    name: String,
    family: Family,
    gives: HashSet<Id>,
    uses: HashSet<Id>,
}

impl Lit {
    /// "Makes Orders" for a step that fills it, "Uses Orders" for one that
    /// reads it, or none.
    /// A step that is folded speaks for the ones inside it.
    pub(in crate::studio) fn words(
        &self,
        steps: &[Node],
        folded: bool,
        locale: Locale,
    ) -> Option<String> {
        fn within(node: &Node, of: &HashSet<Id>, folded: bool) -> bool {
            let mut arms = node.arms();
            of.contains(node.id())
                || folded && arms.any(|(_, arm)| arm.iter().any(|one| within(one, of, true)))
        }
        let any = |of| steps.iter().any(|step| within(step, of, folded));
        let verb = match (any(&self.gives), any(&self.uses)) {
            (true, true) => ["Makes and uses", "Tạo và dùng"],
            (true, false) => ["Makes", "Tạo"],
            (false, true) => ["Uses", "Dùng"],
            _ => return None,
        };
        let verb = locale.label(Msg::Source(verb[0], verb[1]));
        Some(format!("{verb} {}", self.name))
    }

    pub(in crate::studio) fn family(&self) -> Family {
        self.family
    }
}

impl Studio {
    /// Only what a person chose in the list lights its steps up, and only when
    /// there is a step to light.
    pub(in crate::studio) fn lit_data(&self, draft: &Draft) -> Option<Lit> {
        let page = { self.data.0.as_deref() }.filter(|_| self.data_shows())?;
        let chosen = page
            .hovered
            .as_ref()
            .or_else(|| page.chosen.as_ref().filter(|_| page.lit))?;
        let mut all = draft.document().variables().iter();
        let variable = all.find(|one| one.id == *chosen)?;
        let uses = uses(draft.document()).remove(chosen)?;
        let ids = |steps: Vec<&Node>| steps.into_iter().map(|one| one.id().clone()).collect();
        Some(Lit {
            name: variable.name.clone(),
            family: view::type_tile(variable.ty).1,
            gives: ids(uses.writers),
            uses: ids(uses.readers),
        })
    }
}
