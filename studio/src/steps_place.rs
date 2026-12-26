//! What lies beside and between the rows of Steps: one rail for the main way,
//! one for each branch, and thin places for a new step.
use super::{
    flowchart_node_output::Flows,
    flowchart_paint::WIRE_DIPS,
    steps_indent::Indent,
    steps_projection::{Carries, Rails},
    *,
};
use gpui::{Bounds, PathBuilder, fill, size};
use std::cell::Cell;

/// The height of a place between two rows.
pub(super) const THIN: f32 = 10.;
/// How far a place reaches over its rows while something is dragged, so that
/// a drop is as easy to aim as a press.
const REACH: f32 = 11.;
const DOT: f32 = 11.;
const PLUS: f32 = 22.;
/// How far a rail bends on its way into a branch.
const BEND: f32 = 8.;

/// Where a gap is drawn, and so how.
#[derive(Clone, Copy)]
pub(super) enum GapPlace {
    /// On a line of the canvas: its ink and the zoom.
    Line(u32, f32),
    /// Between two rows of Steps, or after the last one of a branch.
    Row {
        level: Indent,
        last: bool,
        /// Below the end of a branch, which takes drops of its own.
        below_branch: bool,
    },
}

/// Set while a drop on this place would land.
pub(super) type Lands = Rc<Cell<bool>>;

/// A small plus at rest. With the pointer, the keyboard or a drop there, or when an
/// action in the panel aims at it, it is a line
/// across the list with a plus on the rail.
fn thin_place(
    (focus, aimed): (FocusHandle, bool),
    lands: Lands,
    show_add: bool,
    level: Indent,
    theme: Theme,
) -> impl IntoElement {
    let near = Rc::new(Cell::new(false));
    let plus_shows = near.clone();
    let focused = focus.clone();
    canvas(
        move |bounds, window, cx| {
            // The plus lies over the rail and the rows below it. Only one
            // place can need it, so the others cost nothing.
            if aimed || bounds.contains(&window.mouse_position()) || focused.is_focused(window) {
                let mut plus = canvas(
                    |_, _, _| {},
                    move |bounds, (), window, _| {
                        if plus_shows.get() {
                            paint_plus(bounds.center(), true, theme, window);
                        }
                    },
                )
                .size(px(PLUS))
                .into_any_element();
                plus.layout_as_root(size(px(PLUS), px(PLUS)).into(), window, cx);
                let middle = point(bounds.left() + px(level.rail()), bounds.center().y);
                let visible = window.content_mask();
                let corner = middle - point(px(PLUS / 2.), px(PLUS / 2.));
                window.defer_draw(plus, corner, 0, Some(visible));
            }
            window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal)
        },
        move |bounds, hitbox, window, cx| {
            let lands = lands.take() && hitbox.is_hovered(window);
            near.set(if cx.has_active_drag() {
                lands
            } else {
                // After a click on the heading of a branch too: that moves the
                // focus to its first place, and Enter adds a step there.
                aimed || hitbox.is_hovered(window) || focus.is_focused(window)
            });
            #[cfg(all(test, target_os = "linux", debug_assertions))]
            record(near.get());
            if near.get() {
                let start = bounds.left() + px(level.start());
                let line = Bounds::new(
                    point(start, bounds.center().y - px(1.5)),
                    size(bounds.right() - start, px(3.)),
                );
                window.paint_quad(fill(line, rgb(theme.accent)));
            } else if show_add && !cx.has_active_drag() {
                let middle = point(bounds.left() + px(level.rail()), bounds.center().y);
                paint_plus(middle, false, theme, window);
            }
        },
    )
    .absolute()
    // Over the border too: it has to answer the pointer exactly where the
    // button around it asks for a new frame.
    .inset(px(-1.))
}

fn paint_plus(middle: Point<Pixels>, active: bool, theme: Theme, window: &mut Window) {
    let around = |width: f32, height: f32| {
        Bounds::new(
            middle - point(px(width / 2.), px(height / 2.)),
            size(px(width), px(height)),
        )
    };
    let (side, bar, ground, ink) = if active {
        (PLUS, 10., theme.accent, theme.accent_on)
    } else {
        (THIN, 8., theme.workspace, theme.muted)
    };
    window.paint_quad(fill(around(side, side), rgb(ground)).corner_radii(px(side / 2.)));
    window.paint_quad(fill(around(bar, 1.5), rgb(ink)));
    window.paint_quad(fill(around(1.5, bar), rgb(ink)));
}

/// What stands beside the rails in one row.
pub(super) enum Beside<'a> {
    Step { node: &'a Node, selected: bool },
    Branch,
    Place,
}

struct Piece {
    x: f32,
    /// From and to, as parts of the height of the row and DIPs added to it.
    span: (f32, f32),
    shift: (f32, f32),
    ink: u32,
    dashed: bool,
}

/// The rails of one row. `quiet` is a branch that the last run did not take,
/// for the level of this row and, at a heading, for the branch it opens.
pub(super) fn rails(
    level: Indent,
    rails: Rails<'_>,
    beside: Beside<'_>,
    quiet: (bool, bool),
    flows: &Flows,
    theme: Theme,
) -> impl IntoElement {
    let logic = theme.wire(crate::style::Family::Logic);
    let ink = |carries| match carries {
        _ if quiet.0 => theme.border,
        Carries::From(node) => flows.ink(Some(node), theme),
        Carries::Branch => logic,
        Carries::Nothing => theme.border,
    };
    let mut pieces: Vec<_> = rails
        .passing
        .iter()
        .map(|level| Piece {
            x: level.rail(),
            span: (0., 1.),
            shift: (0., 0.),
            ink: theme.border,
            dashed: false,
        })
        .collect();
    // What leads into the branch follows the bend. What passes starts there.
    let turn = if matches!(beside, Beside::Branch) {
        -BEND
    } else {
        0.
    };
    for (carries, span, shift) in [
        (rails.above, (0., 0.5), (0., turn)),
        (rails.below, (0.5, 1.), (turn, 0.)),
    ] {
        pieces.extend(carries.map(|carries| Piece {
            x: level.rail(),
            span,
            shift,
            ink: ink(carries),
            dashed: quiet.0,
        }));
    }
    let bend = matches!(beside, Beside::Branch).then(|| {
        let ink = if quiet.1 { theme.edge } else { logic };
        (level.rail(), level.child().rail(), ink, quiet.1)
    });
    let dot = match beside {
        Beside::Step { node, selected } => {
            let ink = if quiet.0 {
                theme.edge
            } else {
                flows.ink(Some(node), theme)
            };
            Some((level.rail(), ink, selected))
        }
        _ => None,
    };
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let height = bounds.size.height;
            for piece in &pieces {
                let x = bounds.left() + px(piece.x);
                let top = bounds.top() + height * piece.span.0 + px(piece.shift.0);
                let end = bounds.top() + height * piece.span.1 + px(piece.shift.1);
                if piece.dashed {
                    let mut path = PathBuilder::stroke(px(WIRE_DIPS)).dash_array(&[px(3.), px(3.)]);
                    path.move_to(point(x, top));
                    path.line_to(point(x, end));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgb(piece.ink));
                    }
                } else {
                    let left = x - px(WIRE_DIPS / 2.);
                    let line = Bounds::new(point(left, top), size(px(WIRE_DIPS), end - top));
                    window.paint_quad(fill(line, rgb(piece.ink)));
                }
            }
            if let Some((from, to, ink, dashed)) = bend {
                let (from, to) = (bounds.left() + px(from), bounds.left() + px(to));
                let middle = bounds.center().y;
                let bend = px(BEND).min((to - from) / 2.);
                let mut path = PathBuilder::stroke(px(WIRE_DIPS));
                if dashed {
                    path = path.dash_array(&[px(3.), px(3.)]);
                }
                path.move_to(point(from, middle - bend));
                path.curve_to(point(from + bend, middle), point(from, middle));
                path.line_to(point(to - bend, middle));
                path.curve_to(point(to, middle + bend), point(to, middle));
                path.line_to(point(to, bounds.bottom()));
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgb(ink));
                }
            }
            if let Some((x, ink, selected)) = dot {
                let middle = point(bounds.left() + px(x), bounds.center().y);
                let half = point(px(DOT / 2.), px(DOT / 2.));
                let ground = if selected {
                    theme.accent
                } else {
                    theme.workspace
                };
                window.paint_quad(
                    fill(
                        Bounds::new(middle - half, size(px(DOT), px(DOT))),
                        rgb(ground),
                    )
                    .corner_radii(px(DOT / 2.))
                    .border_widths(px(WIRE_DIPS))
                    .border_color(rgb(if selected {
                        theme.accent
                    } else {
                        ink
                    })),
                );
            }
        },
    )
    .absolute()
    .inset_0()
}

/// The kind of a result in one word.
pub(super) fn kind(ty: lensweft_editor::Scalar, locale: Locale) -> &'static str {
    use lensweft_editor::Scalar;
    locale.label(match ty {
        Scalar::DataTable => Msg::Source("Table", "Bảng"),
        Scalar::Text => Msg::Source("Text", "Văn bản"),
        Scalar::Integer => Msg::Source("Number", "Số"),
        Scalar::Boolean => Msg::Source("Yes or no", "Đúng/Sai"),
        Scalar::Date => Msg::Source("Date", "Ngày"),
        Scalar::List => Msg::Source("List", "Danh sách"),
        Scalar::Record => Msg::Source("Record", "Bản ghi"),
        Scalar::FilePath => Msg::Source("File", "Tệp"),
        Scalar::FolderPath => Msg::Source("Folder", "Thư mục"),
        other => return variables::type_label(other),
    })
}

/// How much of a row a pane has room for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Columns {
    Step,
    Result,
    Kind,
}

impl Columns {
    /// The deepest row decides, because the columns are one down the list.
    pub(super) fn fit(pane: i32, rows: &[steps_projection::Row<'_>]) -> Self {
        let deepest = rows
            .iter()
            .map(|row| row.level().offset())
            .fold(0., f32::max);
        match pane as f32 - deepest {
            ..440. => Self::Step,
            440.0..640. => Self::Result,
            _ => Self::Kind,
        }
    }
}

/// The names of what a step puts out, in one column down the list.
pub(super) fn results(
    step: &str,
    results: &[(String, lensweft_editor::Scalar)],
    columns: Columns,
    locale: Locale,
    theme: Theme,
) -> Option<Div> {
    let ((name, ty), more) = results.split_first()?;
    if columns == Columns::Step {
        return None;
    }
    let selector = format!("steps-result-{step}");
    let tile = variables::type_tile(*ty);
    let name = match more.len() {
        0 => name.clone(),
        more => format!("{name} +{more}"),
    };
    Some(
        div()
            .flex()
            .flex_none()
            .items_center()
            .max_w(gpui::relative(0.4))
            .child(
                div()
                    .debug_selector(move || selector)
                    .flex()
                    .items_center()
                    .min_w_0()
                    .h(px(24.))
                    .px_2()
                    .gap(px(6.))
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .bg(rgb(theme.panel))
                    .text_size(px(metrics::CAPTION))
                    .child(
                        tile.icon
                            .glyph(theme.tone(tile.family).ink)
                            .flex_none()
                            .size(px(14.)),
                    )
                    .child(div().min_w_0().truncate().child(name)),
            )
            .when(columns == Columns::Kind, |row| {
                row.child(last_column(kind(*ty, locale), theme))
            }),
    )
}

fn last_column(word: &'static str, theme: Theme) -> Div {
    div()
        .flex_none()
        .w(px(72.))
        .text_size(px(metrics::CAPTION))
        .text_color(rgb(theme.muted))
        .text_right()
        .truncate()
        .child(word)
}

impl Studio {
    pub(super) fn step_row_height(&self) -> f32 {
        if self.comfortable {
            metrics::STEP_ROW_COMFORTABLE
        } else {
            metrics::STEP_ROW
        }
    }

    /// The last run is over and did not take this branch.
    pub(super) fn run_passed_by(&self, sequence: &Sequence<'_>) -> bool {
        if !sequence.nodes.is_empty() {
            return sequence.nodes.iter().all(|node| {
                self.run_terminal_mark(node.id())
                    == Some(in_memory_run::run_summary::TerminalMark::NotTaken)
            });
        }
        // An empty branch leaves no step to ask, so the answer of its
        // condition tells. In a loop that is only the answer for the last item.
        let looped = sequence
            .scope
            .iter()
            .any(|step| matches!(step.branch, Branch::Body | Branch::Try | Branch::Catch));
        sequence.scope.last().is_some_and(|step| {
            !looped
                && self
                    .run_taken_branch(&step.parent)
                    .is_some_and(|taken| taken != step.branch)
        })
    }

    /// The button of a thin place, over the free height between its rows.
    pub(super) fn thin_gap(
        &self,
        element: Stateful<Div>,
        slot: &lensweft_editor::InsertionSlot,
        focus: (FocusHandle, bool),
        lands: Lands,
        (level, below_branch): (Indent, bool),
        (theme, cx): (Theme, &Context<Self>),
    ) -> Stateful<Div> {
        // Only a place that can take the drop reaches over its neighbours.
        let aimed = cx.has_active_drag()
            && self
                .reorder
                .as_ref()
                .is_none_or(|press| press.source.accepts_gap(slot));
        let below = if aimed { REACH } else { 0. };
        // Both places would light up over the end of a branch.
        let above = if below_branch { 0. } else { below };
        element
            .absolute()
            .left_0()
            .right_0()
            .top(px(-above))
            .h(px(above + THIN + below))
            .child(thin_place(
                focus,
                lands,
                self.in_memory.is_none() && self.placing.is_none(),
                level,
                theme,
            ))
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
thread_local! {
    static PLACES: std::cell::RefCell<Vec<bool>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
fn record(near: bool) {
    PLACES.with_borrow_mut(|places| places.push(near));
}

/// Which thin places were drawn since the last call, in reading order.
#[cfg(all(test, target_os = "linux", debug_assertions))]
pub(super) fn take_places() -> Vec<bool> {
    PLACES.take()
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "steps_place_test.rs"]
mod tests;
