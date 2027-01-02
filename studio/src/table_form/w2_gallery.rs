//! Mounted witnesses for the staged table forms.
use super::*;
use crate::ui::form_controls::field::gallery::{draw, w2_frame, w2_locales};

const ORDERS: &str =
    "Order,Customer,Amount\nA-1,North,1500\nA-3,North,20\nA-2,South,20\nA-4,West,3\n";
const PAYMENTS: &str =
    "Order,Amount,Paid on\nA-1,1500,2026-12-01\nA-4,2,2026-12-02\nB-9,5,2026-12-03\n";

fn open_in<'a>(
    app: &'a mut TestAppContext,
    folder: &std::path::Path,
    selector: &'static str,
    one_source: bool,
    locale: Locale,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    let long_header = ORDERS.replace("Amount", "Amount from paid customer orders");
    let orders = if selector == "picker-group-authorized" {
        &long_header
    } else {
        ORDERS
    };
    let (studio, cx) = join_tests::two_files(app, folder, [orders, PAYMENTS]);
    cx.simulate_resize(size(px(1366.), px(720.)));
    cx.simulate_scale_factor_change(1.);
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        if one_source {
            s.document.editable_mut().unwrap().selected = Some(Id::new("read_orders").unwrap());
        }
        s.workbench.prefs[Side::Right as usize].open = true;
        s.workbench.prefs[Side::Right as usize].size = 340;
        w.focus(&s.focus, c);
        c.notify();
    });
    settle(cx);
    picker(cx);
    if cx.debug_bounds(selector).is_none() {
        let named = match selector {
            "picker-compare-authorized" => join::compare::NAME,
            "picker-choose-columns-authorized" => Msg::Source("Choose columns", "Chọn cột"),
            "picker-rename-columns-authorized" => Msg::Source("Rename columns", "Đổi tên cột"),
            "picker-add-column-authorized" => Msg::Source("Add a column", "Thêm cột"),
            _ => panic!("missing {selector}"),
        };
        cx.simulate_input(locale.label(named));
        settle(cx);
    }
    click(cx, selector);
    assert!(cx.debug_bounds("table-form").is_some());
    (studio, cx)
}

pub(super) fn capture(studio: &Entity<Studio>, cx: &mut VisualTestContext, name: &str) {
    cx.executor().advance_clock(Duration::from_secs(7));
    settle(cx);
    studio.update_in(cx, |s, w, c| w.focus(&s.focus, c));
    let locale = form(studio, cx, |form, _| form.place.locale);
    w2_frame(cx, (name, locale), |dark, cx| {
        studio.update(cx, |s, c| s.apply_theme(dark, c));
        draw(cx);
        let fields = cx.debug_bounds("table-form-fields").unwrap();
        assert_eq!(fields.size.width, px(340.));
        if name == "group-rows" {
            let column = cx.debug_bounds("work-2-column").unwrap();
            let name_field = cx.debug_bounds("work-2-name").unwrap();
            assert!(column.size.width >= px(150.));
            assert!(column.bottom() <= name_field.top());
            for selector in [
                "work-1-name",
                "work-1-remove",
                "work-2-name",
                "work-2-remove",
            ] {
                let control = cx.debug_bounds(selector).expect(selector);
                assert!(
                    control.right() <= fields.right() - px(16.),
                    "{selector} crosses the form inset"
                );
            }
        }
        cx.debug_bounds("table-form").unwrap()
    });
}

#[gpui::test]
fn mounted_w2_sort(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    for &locale in w2_locales() {
        sort_case(app, locale);
    }
}

fn sort_case(app: &mut TestAppContext, locale: Locale) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = open_in(app, dir.path(), "picker-sort-authorized", true, locale);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    choose(&studio, cx, part(0, Part::Column), 2);
    choose(&studio, cx, part(0, Part::Reading), 2);
    choose(&studio, cx, Open::Option(0), 1);
    click(cx, "sort-add-key");
    choose(&studio, cx, part(1, Part::Column), 0);
    assert_eq!(sort_tests::rows(&studio, cx).0[1], "A-2,South,20");
    let words = sort_tests::rows(&studio, cx).1;
    assert_eq!(
        words,
        locale.label(Msg::Source(
            "4 rows in the new order",
            "4 hàng theo thứ tự mới"
        ))
    );
    capture(&studio, cx, "sort-rows");
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
}

#[gpui::test]
fn mounted_w2_group(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    for &locale in w2_locales() {
        group_case(app, locale);
    }
}

fn group_case(app: &mut TestAppContext, locale: Locale) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = open_in(app, dir.path(), "picker-group-authorized", true, locale);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    choose(&studio, cx, part(0, Part::Column), 1);
    presses::press(cx, "group-add-work");
    choose(&studio, cx, part(2, Part::Column), 2);
    choose(&studio, cx, part(2, Part::Reading), 1);
    assert_eq!(
        sort_tests::rows(&studio, cx).0,
        ["North,2,1520", "South,1,20", "West,1,3"]
    );
    capture(&studio, cx, "group-rows");
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
}

#[gpui::test]
fn mounted_w2_join(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    for &locale in w2_locales() {
        join_case(app, locale);
    }
}

fn join_case(app: &mut TestAppContext, locale: Locale) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = open_in(app, dir.path(), "picker-join-authorized", false, locale);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    wait(cx);
    assert_eq!(
        first_row(&studio, cx),
        ["A-1", "North", "1500", "2026-12-01"]
    );
    capture(&studio, cx, "join-tables");
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
}

#[gpui::test]
fn mounted_w2_compare(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    for &locale in w2_locales() {
        compare_case(app, locale);
    }
}

fn compare_case(app: &mut TestAppContext, locale: Locale) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = open_in(app, dir.path(), "picker-compare-authorized", false, locale);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    wait(cx);
    form(&studio, cx, |form, _| assert!(form.preview.shown.is_some()));
    capture(&studio, cx, "compare-tables");
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
}

#[gpui::test]
fn mounted_w2_map_columns(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    for &locale in w2_locales() {
        map_columns_case(app, locale);
    }
}

fn map_columns_case(app: &mut TestAppContext, locale: Locale) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = open_in(
        app,
        dir.path(),
        "picker-choose-columns-authorized",
        true,
        locale,
    );
    let before = studio.read_with(cx, |s, _| snapshot(s));
    presses::press(cx, "shape-source-tick-1");
    assert_eq!(sort_tests::rows(&studio, cx).0[0], "A-1,1500");
    capture(&studio, cx, "choose-columns");
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);

    let (studio, cx) = open_in(
        app,
        dir.path(),
        "picker-rename-columns-authorized",
        true,
        locale,
    );
    let before = studio.read_with(cx, |s, _| snapshot(s));
    shape_tests::write_in(&studio, cx, |shape| &shape.items[2].name, "Order total");
    assert_eq!(sort_tests::rows(&studio, cx).0[0], "A-1,North,1500");
    capture(&studio, cx, "rename-columns");
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);

    let (studio, cx) = open_in(
        app,
        dir.path(),
        "picker-add-column-authorized",
        true,
        locale,
    );
    let before = studio.read_with(cx, |s, _| snapshot(s));
    choose(&studio, cx, part(0, Part::Column), 3);
    choose(&studio, cx, part(1, Part::Column), 0);
    shape_tests::write_in(
        &studio,
        cx,
        |shape| &shape.items[0].what.pieces()[1].given,
        "1.1",
    );
    shape_tests::write_in(&studio, cx, |shape| &shape.items[0].name, "Total");
    assert_eq!(sort_tests::rows(&studio, cx).0[0], "A-1,North,1500,1650");
    capture(&studio, cx, "add-column");
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
}
