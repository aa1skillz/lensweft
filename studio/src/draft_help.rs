//! On-demand help for the selected preflight problem. Keep step identifiers
//! in the heading and use only static Studio labels for the advice.
use super::*;
use crate::catalog::Msg;
use lensweft_editor::TextField;

#[derive(Clone, Copy)]
struct Advice {
    title: &'static str,
    text: &'static str,
}

fn guidance(diagnostic: &Diagnostic, l: Locale) -> [Option<Advice>; 3] {
    let fix = match &diagnostic.problem {
        Problem::Empty => l.label(Msg::HelpEmpty),
        Problem::Blank(_) => l.label(Msg::HelpMessage),
        Problem::BlankInput(_, TextField::Source) => l.label(Msg::HelpSource),
        Problem::BlankInput(_, TextField::Find) => l.label(Msg::HelpFind),
        Problem::TooManyNodes(_) => l.label(Msg::HelpStepLimit),
        Problem::TooMuchText(_) => l.label(Msg::HelpLogLimit),
        Problem::Unsupported(_, "csv.read") => l.label(Msg::HelpCsv),
        Problem::Unsupported(_, action) if action.starts_with("file.") => l.label(Msg::HelpFile),
        Problem::Unsupported(_, _) => l.label(Msg::HelpUnsupported),
    };
    let branch = match diagnostic.location {
        Location::Main => None,
        Location::Active(_) => Some(Advice {
            title: l.label(Msg::DraftActive),
            text: l.label(Msg::HelpActive),
        }),
        Location::Inactive(_) => Some(Advice {
            title: l.label(Msg::DraftInactive),
            text: l.label(Msg::HelpInactive),
        }),
    };
    [
        Some(Advice {
            title: problem_category(&diagnostic.problem, l),
            text: fix,
        }),
        branch,
        Some(Advice {
            title: "F5",
            text: l.label(Msg::HelpSimulation),
        }),
    ]
}

pub(super) struct Guide {
    // A new visit must not inherit pending pointer state from a retired one.
    pub(super) visit: FocusHandle,
    pub(super) heading: String,
    pub(super) scroll: ScrollHandle,
    items: [Option<Advice>; 3],
}

impl Guide {
    #[cfg(test)]
    pub(super) fn items(&self) -> impl Iterator<Item = &'static str> {
        self.items.into_iter().flatten().map(|item| item.text)
    }

    pub(super) fn view(&self, theme: Theme) -> impl IntoElement {
        let rows = self.items.into_iter().flatten().enumerate();
        div()
            .id("test-help-list")
            .role(Role::List)
            .aria_label(self.heading.clone())
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .children(rows.map(|(index, item)| {
                div()
                    .id(("test-help-item", index))
                    .debug_selector(move || format!("test-help-item-{index}"))
                    .role(Role::ListItem)
                    .aria_label(format!("{} · {}", item.title, item.text))
                    .flex()
                    .flex_col()
                    .flex_none()
                    .min_w_0()
                    .gap_1()
                    .when(index > 0, |row| {
                        row.border_t_1().border_color(rgb(theme.border)).pt_2()
                    })
                    .child(
                        div()
                            .text_color(rgb(theme.accent))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(item.title),
                    )
                    .child(div().min_w_0().child(item.text))
            }))
    }

    // Keep the original list and its selected step at the same scroll offset.
    pub(super) fn scroll_key(&self, key: &str) -> bool {
        let y = self.scroll.offset().y;
        let end = -self.scroll.max_offset().y;
        let target = match key {
            "home" => px(0.),
            "end" => end,
            "up" => y + px(20.),
            "down" => y - px(20.),
            "pageup" => y + self.scroll.bounds().size.height,
            "pagedown" => y - self.scroll.bounds().size.height,
            _ => return false,
        };
        self.scroll
            .set_offset(point(px(0.), target.clamp(end, px(0.))));
        true
    }
}

impl Panel {
    pub(super) fn help_button(
        &self,
        l: Locale,
        theme: Theme,
        cx: &Context<Studio>,
    ) -> impl IntoElement {
        let open = self.guide.is_some();
        button(theme, "test-help")
            .debug_selector(|| "test-help".into())
            .px_2()
            .track_focus(&self.help)
            .aria_expanded(open)
            .aria_keyshortcuts("F1")
            .aria_label(if open {
                l.label(Msg::HelpShowProblems)
            } else {
                l.label(Msg::HelpShowDetail)
            })
            .child(if open {
                l.label(Msg::HelpListShortcut)
            } else {
                l.label(Msg::HelpShortcut)
            })
            .on_click(cx.listener(|studio, _, _, cx| studio.toggle_test_help(cx)))
    }
}

impl Studio {
    pub(super) fn toggle_test_help(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.test_panel else {
            return;
        };
        let Some(diagnostic) = panel.selected_problem() else {
            return;
        };
        panel.guide = if panel.guide.is_some() {
            None
        } else {
            let l = self.locale;
            let mut heading = l.label(Msg::HelpTitle).to_owned();
            if let Some(id) = panel.target(l) {
                heading.push_str(" · ");
                heading.push_str(id.as_str());
            }
            Some(Guide {
                visit: cx.focus_handle(),
                heading,
                scroll: ScrollHandle::new(),
                items: guidance(diagnostic, l),
            })
        };
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::BranchStep;

    #[test]
    fn help_uses_only_bounded_static_labels() {
        let id = Id::new("not_in_help").unwrap();
        let step = BranchStep {
            parent: id.clone(),
            branch: Branch::Then,
        };
        for problem in [
            Problem::Empty,
            Problem::Blank(id.clone()),
            Problem::BlankInput(id.clone(), TextField::Source),
            Problem::BlankInput(id.clone(), TextField::Find),
            Problem::TooManyNodes(id.clone()),
            Problem::TooMuchText(id.clone()),
            Problem::Unsupported(id.clone(), "csv.read"),
            Problem::Unsupported(id.clone(), "file.exists"),
            Problem::Unsupported(id.clone(), "example.not_in_help"),
        ] {
            let mut diagnostic = Diagnostic {
                problem,
                location: Location::Main,
            };
            for location in [
                Location::Main,
                Location::Active(step.clone()),
                Location::Inactive(step.clone()),
            ] {
                diagnostic.location = location;
                for locale in [Locale::En, Locale::Vi] {
                    let items = guidance(&diagnostic, locale);
                    assert_eq!(
                        items[0].unwrap().title,
                        problem_category(&diagnostic.problem, locale)
                    );
                    let expected_branch = match diagnostic.location {
                        Location::Main => None,
                        Location::Active(_) => Some(locale.label(Msg::DraftActive)),
                        Location::Inactive(_) => Some(locale.label(Msg::DraftInactive)),
                    };
                    assert_eq!(items[1].map(|item| item.title), expected_branch);
                    assert_eq!(items[2].unwrap().title, "F5");
                    let text = items
                        .into_iter()
                        .flatten()
                        .map(|item| item.text)
                        .collect::<Vec<_>>()
                        .join("\n");
                    assert!(text.len() <= 768 && text.contains("F5"));
                    assert!(!text.contains(id.as_str()));
                    assert!(
                        text.chars()
                            .all(|c| c.is_alphanumeric() || " \n.,-←".contains(c))
                    );
                }
            }
        }
    }
}
