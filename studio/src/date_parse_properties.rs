//! Read-only saved Date Parse configuration metadata. No literal/timezone
//! resolution and no saved editor mode for this optional input.
use super::*;
use crate::catalog::action_factory::{self, ActionIdentity};
use lensweft_editor::{Input, Scope};

impl Studio {
    pub(super) fn saved_date_parse_timezone_summary(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
    ) -> Option<Stateful<Div>> {
        let Action::Catalog(node) = action else {
            return None;
        };
        if (action.id(), action.version()) != ("date.parse", 1) {
            return None;
        }
        let projection = action_factory::present(ActionIdentity {
            id: "date.parse",
            version: 1,
        })
        .ok()?;
        let [_, _, timezone, _] = projection.date_parse_insert_fields()?;
        let variables = draft.document().variables();
        let label = self
            .locale
            .label(Msg::Source("Time zone (read-only)", "Múi giờ (chỉ xem)"));
        let summary = match node.bindings().inputs.get(timezone.key) {
            None => self
                .locale
                .label(Msg::Source("Not configured", "Chưa cấu hình"))
                .to_owned(),
            Some(input) => {
                projection.validate_opaque_text_input(timezone, node.bindings(), variables)?;
                match input {
                    Input::Text(_) => self
                        .locale
                        .label(Msg::Source(
                            "Literal configured",
                            "Đã cấu hình giá trị cố định",
                        ))
                        .to_owned(),
                    Input::Variable(id) => {
                        let variable = variables.iter().find(|v| &v.id == id)?;
                        let scope = self.locale.label(match variable.scope {
                            Scope::Input => Msg::Source("Workflow input", "Đầu vào quy trình"),
                            Scope::Local => Msg::Source("Local", "Cục bộ"),
                            Scope::Output => Msg::Source("Workflow output", "Đầu ra quy trình"),
                        });
                        format!(
                            "{} · {scope}",
                            file_form::variable_label(variable, &file_form::name_counts(variables))
                        )
                    }
                    _ => return None,
                }
            }
        };
        Some(
            div()
                .id("saved-date-parse-timezone-summary")
                .debug_selector(|| "saved-date-parse-timezone-summary".into())
                .role(Role::Label)
                .aria_label(format!("{label} · {summary}"))
                .flex()
                .flex_col()
                .min_w_0()
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.muted))
                .child(label)
                .child(div().min_w_0().truncate().child(summary)),
        )
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::json;

    #[gpui::test]
    fn saved_date_parse_properties_describes_exact_timezone_binding_without_editing_it(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(420.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            let wire = serde_json::to_vec(&json!({
                "schema_version":1,"workflow_id":"date_parse_info","name":"Synthetic","revision":7,
                "resources":[],"subflows":[],"layout":{"positions":{}},
                "variables":[
                    {"id":"tz_input","name":"Authored zone","type":"Text","scope":"input"},
                    {"id":"date_out","name":"Result","type":"Date","scope":"output"}
                ],
                "body":[{"id":"parse_step","kind":"action","action":"date.parse","version":1,
                    "inputs":{
                        "text":{"kind":"literal","value":{"type":"Text","value":"hidden date literal"}},
                        "format":{"kind":"literal","value":{"type":"Text","value":"dd/MM/yyyy"}},
                        "timezone":{"kind":"variable","id":"tz_input"}
                    },"outputs":{"date":"date_out"}}]
            })).unwrap();
            let OpenedWorkflow::Editable(doc) = decode(&wire).unwrap() else {
                panic!("exact Date Parse v1 fixture");
            };
            let before = studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(doc))),
                    "fixture",
                    w,
                    app,
                );
                s.document.editable_mut().unwrap().selected = Some(Id::new("parse_step").unwrap());
                if !s.show_panel(Panel::Properties, w) {
                    s.workbench.drawer = Some(Side::Right);
                }
                w.activate_window();
                app.notify();
                s.document.editable().unwrap().workflow_bytes()
            });
            let settle = |test: &mut VisualTestContext| {
                for _ in 0..3 {
                    test.run_until_parked();
                    test.update(|w, app| {
                        w.simulate_next_frame(app);
                        w.refresh();
                        w.draw(app).clear(app);
                    });
                }
            };
            settle(test);
            assert!(
                test.debug_bounds("saved-date-parse-timezone-summary")
                    .is_some(),
                "DATE_PARSE_TIMEZONE_DISCLOSURE_MISSING"
            );
            test.update(|w, app| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let label = locale.label(Msg::Source("Time zone (read-only)", "Múi giờ (chỉ xem)"));
                let scope = locale.label(Msg::Source("Workflow input", "Đầu vào quy trình"));
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    let text = node["aria"]["label"].as_str().unwrap_or("");
                    node["aria"]["role"] == "Label"
                        && text.starts_with(label)
                        && text.contains("Authored zone")
                        && text.contains(scope)
                }));
                let s = studio.read(app);
                let d = s.document.editable().unwrap();
                assert!(s.picker.is_none());
                assert_eq!(d.workflow_bytes(), before);
                assert_eq!(d.editor().undo_depth(), 0);
            });
            assert!(test.debug_bounds("edit-date-parse-timezone").is_none());
        }
    }
}
