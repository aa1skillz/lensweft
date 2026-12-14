//! On-demand help for the selected preflight problem. Keep step identifiers
//! in the heading and use only static Studio labels for the advice.
use super::*;
use lensweft_editor::TextField;

fn guidance(diagnostic: &Diagnostic, l: Locale) -> [Option<&'static str>; 3] {
    let fix = match &diagnostic.problem {
        Problem::Empty => l.label([
            "Add a Log step from Actions. Enter a short message in Properties, then press F5 again.",
            "Thêm bước Log từ Hành động. Nhập thông báo ngắn trong Thuộc tính rồi nhấn lại F5.",
        ]),
        Problem::Blank(_) => l.label([
            "Choose Show step and enter a Log message in Properties. Spaces alone do not count. A hidden message in the results is not an error.",
            "Chọn Xem bước rồi nhập thông báo Log trong Thuộc tính. Chỉ nhập khoảng trắng là chưa đủ. Thông báo bị ẩn trong kết quả không phải là lỗi.",
        ]),
        Problem::BlankInput(_, TextField::Source) => l.label([
            "Choose Edit field. Enter source text with at least one nonspace character or select a Text input. This repairs the draft but does not enable Text simulation.",
            "Chọn Sửa trường. Nhập văn bản gốc có ít nhất một ký tự khác khoảng trắng hoặc chọn biến đầu vào Text. Sửa bản nháp không bật mô phỏng Text.",
        ]),
        Problem::BlankInput(_, TextField::Find) => l.label([
            "Choose Edit field. Enter the text to find or select a Text input. A single space is a valid search. Leave the replacement empty to remove matches.",
            "Chọn Sửa trường. Nhập chuỗi cần tìm hoặc chọn biến đầu vào Text. Có thể tìm một dấu cách. Để trống chuỗi thay thế nếu muốn xóa phần khớp.",
        ]),
        Problem::TooManyNodes(_) => l.label([
            "The check stopped at this step. Count each If and both branches toward 64 steps. Try a smaller draft and check again for later problems.",
            "Việc kiểm tra dừng ở bước này. Giới hạn 64 bước tính cả từng If và hai nhánh. Thử với bản nháp nhỏ hơn rồi kiểm tra lại các bước sau.",
        ]),
        Problem::TooMuchText(_) => l.label([
            "The check stopped at this Log. Shorten messages across both branches to 8192 UTF-8 bytes in total, then check again. Accented letters can take several bytes.",
            "Việc kiểm tra dừng ở Log này. Rút ngắn thông báo ở cả hai nhánh xuống tổng cộng 8192 byte UTF-8 rồi kiểm tra lại. Một chữ có dấu có thể chiếm nhiều byte.",
        ]),
        Problem::Unsupported(_, "csv.read") => l.label([
            "Read CSV cannot run in simulation. Changing the path will not enable it. To test branch choices, use a separate draft with a Log in place of the CSV step.",
            "Không thể mô phỏng Đọc CSV. Đổi đường dẫn không bật được bước này. Để thử cách chọn nhánh, dùng bản nháp riêng với Log thay cho bước đọc CSV.",
        ]),
        Problem::Unsupported(_, action) if action.starts_with("file.") => l.label([
            "File actions cannot run in simulation. No file permission is needed. To check the path through an If, use a Log instead in a separate draft.",
            "Không thể mô phỏng thao tác tệp. Không cần cấp quyền truy cập tệp. Để thử nhánh If, hãy dùng Log thay thế trong một bản nháp riêng.",
        ]),
        Problem::Unsupported(_, _) => l.label([
            "This action is unavailable in simulation. To check branch choices, use a separate draft with a Log in its place. This does not test the action itself.",
            "Không thể mô phỏng hành động này. Để thử cách chọn nhánh, dùng bản nháp riêng với Log thay thế. Cách này không kiểm tra bản thân hành động.",
        ]),
    };
    let branch = match diagnostic.location {
        Location::Main => None,
        Location::Active(_) => Some(l.label([
            "On path means this branch would be chosen, not that it ran. ← If shows the nearest condition.",
            "Nhánh được chọn chưa chạy. ← If đưa bạn đến điều kiện gần nhất.",
        ])),
        Location::Inactive(_) => Some(l.label([
            "Inactive branches are checked too. ← If shows the first condition that skips this branch. Changing that condition will not clear this problem.",
            "Nhánh không được chọn vẫn được kiểm tra. ← If đưa bạn đến điều kiện đầu tiên bỏ qua nhánh này. Đổi điều kiện không khắc phục được vấn đề.",
        ])),
    };
    let scope = l.label([
        "F5 checks the draft. Simulation is a separate step for literal Log and If only. It grants no access.",
        "F5 kiểm tra bản nháp. Mô phỏng là bước riêng, chỉ hỗ trợ Log và If với giá trị cố định, không cấp quyền truy cập.",
    ]);
    [Some(fix), branch, Some(scope)]
}

pub(super) struct Guide {
    pub(super) heading: String,
    pub(super) scroll: ScrollHandle,
    items: [Option<&'static str>; 3],
}

impl Guide {
    pub(super) fn items(&self) -> impl Iterator<Item = &'static str> {
        self.items.into_iter().flatten()
    }

    pub(super) fn view(&self, theme: Theme) -> impl IntoElement {
        div()
            .id("test-help-list")
            .role(Role::List)
            .aria_label(self.heading.clone())
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .children(self.items().enumerate().map(|(index, text)| {
                div()
                    .id(("test-help-item", index))
                    .debug_selector(move || format!("test-help-item-{index}"))
                    .role(Role::ListItem)
                    .aria_label(text)
                    .flex()
                    .flex_none()
                    .gap_2()
                    .child(div().text_color(rgb(theme.accent)).child("•"))
                    .child(div().flex_1().min_w_0().child(text))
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
                l.label(["Show problems (F1)", "Xem danh sách vấn đề (F1)"])
            } else {
                l.label(["Help for this problem (F1)", "Gợi ý cho vấn đề này (F1)"])
            })
            .child(if open {
                l.label(["F1 · List", "F1 · Đóng"])
            } else {
                l.label(["F1 · Help", "F1 · Gợi ý"])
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
            let mut heading = l.label(["Help", "Gợi ý"]).to_owned();
            if let Some(id) = panel.target(l) {
                heading.push_str(" · ");
                heading.push_str(id.as_str());
            }
            Some(Guide {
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
                    let text = guidance(&diagnostic, locale)
                        .into_iter()
                        .flatten()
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
