//! Run sheet state and the reserved height used by the run progress view.
use super::*;

/// The run outcome and page switcher.
pub(super) const HEAD: f32 = metrics::BAR;
const VIEWER_BAR: f32 = 48.;
const LEAST: f32 = 168.;
/// What the workflow above keeps, and what it keeps in a low window.
const ABOVE: [f32; 2] = [220., 160.];
pub(super) struct Sheet {
    /// The tab Results is open. Data knows by itself.
    pub(super) results: bool,
    pub(super) last: lower_panel::Tab,
    /// A newly delivered run has not yet been inspected.
    pub(super) unread: bool,
    /// The user gave it the room of the workflow too.
    pub(super) full: bool,
    /// The window is too low for both.
    pub(super) low: bool,
    /// Picking a value by hand pauses following on that tab only.
    pub(super) follow: [bool; 2],
    pub(super) panel: FocusHandle,
    pub(super) tabs: [FocusHandle; 2],
    pub(super) chip: FocusHandle,
}

impl Sheet {
    pub(super) fn new(cx: &App) -> Self {
        let stop = || cx.focus_handle().tab_stop(true);
        Self {
            results: false,
            last: lower_panel::Tab::Data,
            unread: false,
            full: false,
            low: false,
            follow: [true; 2],
            panel: cx.focus_handle(),
            tabs: std::array::from_fn(|_| stop()),
            chip: stop(),
        }
    }
}

/// `rows` and `items` are the most that the results can show at once, so the
/// height stays while the user looks from one table to the next.
fn natural(rows: usize, items: usize, screen: f32) -> f32 {
    let most = (screen * 0.42).clamp(260., 440.);
    // The names of the columns, and room for the bar that scrolls sideways.
    let table = VIEWER_BAR + (rows + 1) as f32 * metrics::ROW_COMPACT + 14.;
    let list = 40. + items as f32 * (results::ITEM + 2.);
    (HEAD + table.max(list)).clamp(208., most).floor()
}

fn most(screen: f32) -> f32 {
    let above = ABOVE[usize::from(screen < 800.)];
    (screen - above).min(screen * 0.72).max(LEAST).floor()
}

impl Studio {
    /// Results has one line of words to show.
    fn lower_is_line(&self) -> bool {
        self.lower_tab() == Some(lower_panel::Tab::Results)
            && match &self.results {
                Some(results) => results.is_empty() && !results.shows_pages(),
                None => !self.has_run_list(),
            }
    }

    pub(super) fn lower_height(&self, window: &Window) -> f32 {
        let screen = f32::from(window_frame::screen_size(window).height);
        let results = self.results.as_ref().filter(|_| !self.data_open());
        if self.lower_is_line() {
            // It needs no room of a table.
            108.
        } else if let Some(chosen) = self.choices.sheet {
            f32::from(chosen).clamp(LEAST, most(screen))
        } else if let Some(results) = results.filter(|results| !results.shows_pages()) {
            let (rows, items) = results.extent();
            natural(rows, items, screen)
        } else {
            (screen * 0.42).clamp(260., 440.).floor()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{most, natural};

    #[test]
    fn few_rows_take_little_room_and_many_rows_not_all_of_it() {
        assert_eq!(natural(1, 0, 1000.), 208.);
        assert!(natural(6, 0, 1000.) > natural(4, 0, 1000.));
        assert_eq!(natural(10_000, 2, 1000.), 420.);
        assert_eq!(natural(2, 40, 700.), 294.);
        assert_eq!(most(1040.), 748.);
        assert_eq!(most(640.), 460.);
    }
}
