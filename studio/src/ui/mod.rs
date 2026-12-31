//! Studio owns picker commands and draft state. HeroGPUI edits the search query only.
pub(crate) mod dialog;
pub mod parts;
pub(crate) mod prompt;
pub(crate) mod rows;
use crate::catalog::Msg;
use crate::{
    catalog::Locale,
    style::{Icon, Theme, metrics},
};
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, Global, IntoElement, KeyBinding,
    KeyBindingContextPredicate, KeyContext, Subscription, px, rgb,
};
use gpui_component::Theme as KitTheme;
use herogpui_components::{Input, InputState};
use herogpui_theme::{Theme as HeroTheme, ThemeProvider};

pub(crate) const KIT_SURFACE: &str = "LensweftKit";
const LOCAL_TABLE_ESCAPE: &str = "LensweftLocalTableEscape";
const KIT_WIDGETS: [&str; 3] = ["Input", "DataTable", "Dialog"];

struct StudioKitStartup(bool);
impl Global for StudioKitStartup {}

/// A widget must also mount below a LensweftKit key context to use Kit keys.
pub(crate) fn studio_kit_ready(cx: &App) -> bool {
    cx.try_global::<StudioKitStartup>()
        .is_some_and(|state| state.0)
}

/// A read-only table dialog with an explicit raw Escape owner. Kit's table
/// Cancel action is dispatched before KeyDown can distinguish held keys.
pub(crate) fn studio_kit_local_table_escape_context() -> KeyContext {
    let mut context = KeyContext::default();
    context.add(KIT_SURFACE);
    context.add(LOCAL_TABLE_ESCAPE);
    context
}

fn studio_kit_bindings(bindings: &[KeyBinding], cx: &App) -> Option<Vec<KeyBinding>> {
    let os = cx.platform_info().os;
    let mut seen = [false; KIT_WIDGETS.len()];
    let mut scoped = Vec::new();
    for binding in bindings {
        let Some(predicate) = binding.predicate() else {
            continue;
        };
        let KeyBindingContextPredicate::Identifier(context) = predicate.as_ref() else {
            continue;
        };
        let Some(index) = KIT_WIDGETS
            .iter()
            .position(|name| *name == context.as_str())
        else {
            continue;
        };
        seen[index] = true;
        let source = binding
            .keystrokes()
            .iter()
            .map(|key| key.unparse(os))
            .collect::<Vec<_>>()
            .join(" ");
        use KeyBindingContextPredicate::{And, Descendant, Identifier, Not};
        let surface = Identifier(KIT_SURFACE.into());
        let surface = if context.as_str() == "DataTable"
            && source == "escape"
            && binding
                .action()
                .as_any()
                .is::<gpui_component::dialog::Cancel>()
        {
            And(
                Box::new(surface),
                Box::new(Not(Box::new(Identifier(LOCAL_TABLE_ESCAPE.into())))),
            )
        } else {
            surface
        };
        let context = Descendant(Box::new(surface), Box::new(predicate.as_ref().clone()));
        let mut rebuilt = KeyBinding::load(
            &source,
            binding.action().boxed_clone(),
            Some(context.into()),
            false,
            binding.action_input(),
            cx,
        )
        .ok()?;
        if rebuilt.keystrokes() != binding.keystrokes() {
            return None;
        }
        if let Some(meta) = binding.meta() {
            rebuilt.set_meta(meta);
        }
        scoped.push(rebuilt);
    }
    seen.into_iter().all(|widget| widget).then_some(scoped)
}

/// Install Kit once on the normal app path, before opening a window. Kit's
/// initializer also installs window-wide debug and context-menu shortcuts.
/// Keep only the native bindings for the opted-in widgets, nested below their
/// explicit surface. Workbench and Hero input share some of Kit's names.
pub(crate) fn init_studio_kit(cx: &mut App) {
    if cx.has_global::<StudioKitStartup>() {
        return;
    }
    if cx.has_global::<KitTheme>() {
        // A foreign initializer owns that registry and keymap. Do not redo it
        // or make an unverified Kit installation reachable from Studio.
        cx.set_global(StudioKitStartup(false));
        return;
    }
    // A test looks at where things come to rest. The ones about the way there
    // turn the motion on.
    #[cfg(test)]
    cx.set_reduce_motion(true);
    let keymap = cx.key_bindings();
    let original: Vec<_> = keymap.borrow().bindings().cloned().collect();
    gpui_component::init(cx);
    let added: Vec<_> = keymap
        .borrow()
        .bindings()
        .skip(original.len())
        .cloned()
        .collect();
    let scoped = studio_kit_bindings(&added, cx);
    // Still in the same App update (no input can observe the temporary map).
    cx.clear_key_bindings();
    cx.bind_keys(original);
    if let Some(scoped) = scoped {
        cx.bind_keys(scoped);
        project_studio_kit_theme(false, Theme::LIGHT, cx);
        cx.set_global(StudioKitStartup(true));
    } else {
        // Refuse the new surfaces, but retain the original app in full.
        cx.set_global(StudioKitStartup(false));
    }
}

fn project_studio_kit_theme(dark: bool, palette: Theme, cx: &mut App) {
    // Reuse the shared Code Editor projection, including its mode, gutter,
    // cursor and focus colors. Extend it here for the normal Studio table.
    crate::code_editor::project_theme(dark, cx);
    KitTheme::update(cx, |theme| {
        let colors = &mut theme.colors;
        colors.background = rgb(palette.workspace).into();
        colors.foreground = rgb(palette.ink).into();
        colors.border = rgb(palette.border).into();
        colors.ring = rgb(palette.focus).into();
        colors.primary = rgb(palette.ink).into();
        colors.primary_foreground = rgb(palette.accent_on).into();
        colors.table = rgb(palette.workspace).into();
        colors.table_head = rgb(palette.workspace).into();
        colors.table_head_foreground = rgb(palette.ink).into();
        // The Kit draws the columns apart in the head with it too, so the rows
        // bring their own line.
        colors.table_row_border = gpui::transparent_black();
        colors.table_active = rgb(palette.selection).into();
        colors.table_active_border = rgb(palette.focus).into();
        colors.table_hover = rgb(palette.hover).into();
        colors.muted_foreground = rgb(palette.muted).into();
        colors.warning = rgb(palette.warning).into();
    });
}

/// The colours on screen, for a view that outlives a change of the theme.
struct Shown(Theme);

impl gpui::Global for Shown {}

pub fn shown_theme(cx: &App) -> Option<Theme> {
    cx.try_global::<Shown>().map(|shown| shown.0)
}

pub fn apply_theme(dark: bool, cx: &mut App) {
    let (base, colors) = if dark {
        (HeroTheme::dark(), Theme::DARK)
    } else {
        (HeroTheme::light(), Theme::LIGHT)
    };
    cx.set_global(Shown(colors));
    let mut theme = HeroTheme::builder("lensweft", base)
        .background(rgb(colors.workspace).into())
        .foreground(rgb(colors.ink).into())
        .accent(rgb(colors.accent).into())
        .focus(rgb(colors.focus).into())
        .field(rgb(colors.workspace).into(), rgb(colors.ink).into())
        .field_border(rgb(colors.field_edge).into())
        .field_placeholder(rgb(colors.muted).into())
        .field_radius(px(metrics::CONTROL_RADIUS))
        .build();
    // R4 fields are outlined, not raised. Hero ships a zero-width border and a
    // shadow, which left the border colour above unpainted.
    theme.layout.field_border_width = px(1.);
    theme.layout.field_shadow.clear();
    if cx.has_global::<ThemeProvider>() {
        herogpui_theme::set_theme(theme, cx);
    } else {
        ThemeProvider::init_with(theme, cx);
    }
    if studio_kit_ready(cx) {
        project_studio_kit_theme(dark, colors, cx);
    }
}

pub struct ActionSearch {
    state: Entity<InputState>,
    _watch: Subscription,
}

impl ActionSearch {
    pub fn new<T: 'static>(cx: &mut Context<T>) -> Self {
        let state = cx.new(|cx| InputState::new(cx));
        let watch = cx.observe(&state, |_, _, cx| cx.notify());
        Self {
            state,
            _watch: watch,
        }
    }

    /// The search for an action: a field with the glass in front.
    pub fn field(
        &self,
        locale: Locale,
        theme: Theme,
        id: &'static str,
    ) -> impl IntoElement + use<> {
        self.glass_field(locale.label(Msg::SearchActions), theme, id)
    }

    /// A search field with the glass in front.
    pub(crate) fn glass_field(
        &self,
        label: &'static str,
        theme: Theme,
        id: &'static str,
    ) -> impl IntoElement + use<> {
        self.input(label, id)
            .start_content(Icon::Search.glyph(theme.muted))
    }

    /// The same as one more card on a ground of dots. The line comes with the
    /// keyboard.
    pub(crate) fn quiet_glass_field(
        &self,
        label: &'static str,
        theme: Theme,
        id: &'static str,
        focused: bool,
    ) -> gpui::Div {
        use gpui::{ParentElement as _, Styled as _};
        let ring = gpui::BoxShadow::new(px(0.), px(0.), rgb(theme.focus).into());
        gpui::div()
            .rounded(px(metrics::CONTROL_RADIUS))
            .bg(rgb(theme.node))
            .shadow(match focused {
                true => vec![ring.spread_radius(px(2.))],
                false => theme.floats(),
            })
            .child(
                self.input(label, id)
                    .is_bare(true)
                    .start_content(Icon::Search.glyph(theme.muted)),
            )
    }

    pub(crate) fn labeled_field(
        &self,
        label: &'static str,
        id: &'static str,
    ) -> impl IntoElement + use<> {
        self.input(label, id)
    }

    fn input(&self, label: &'static str, id: &'static str) -> Input {
        Input::new(&self.state)
            .accessibility_id(id)
            .aria_label(label)
            .placeholder(label)
            .full_width()
            .height(px(metrics::BUTTON))
            .text_size(px(metrics::BODY))
            .radius(px(metrics::CONTROL_RADIUS))
    }

    pub fn value<'a>(&self, cx: &'a App) -> &'a str {
        self.state.read(cx).value()
    }

    pub fn is_composing(&self, cx: &App) -> bool {
        self.state.read(cx).is_composing()
    }

    /// Replace a currently displayed query only for an explicit recovery.
    /// A stale caller or an unfinished native composition keeps its text.
    pub(crate) fn replace_if_current(&self, original: &str, value: &str, cx: &mut App) -> bool {
        if self.is_composing(cx) || self.value(cx) != original {
            return false;
        }
        self.state.update(cx, |state, cx| {
            state.set_value(value);
            cx.notify();
        });
        true
    }

    #[cfg(test)]
    pub fn selection(&self, cx: &App) -> Option<(usize, usize)> {
        self.state.read(cx).selection()
    }
}

impl Focusable for ActionSearch {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use gpui::{Keystroke, TestAppContext};

    gpui::actions!(
        studio_kit_bootstrap,
        [ExistingStudioEscape, ExistingSettingsTab]
    );

    fn keymap(cx: &App) -> Vec<String> {
        cx.key_bindings()
            .borrow()
            .bindings()
            .map(|binding| format!("{binding:?}"))
            .collect()
    }

    fn resolves<A: gpui::Action>(cx: &App, key: &'static str, stack: &[&str]) -> bool {
        let stack: Vec<_> = stack
            .iter()
            .map(|context| KeyContext::parse(context).unwrap())
            .collect();
        let (bindings, _) = cx
            .key_bindings()
            .borrow()
            .bindings_for_input(&[Keystroke::parse(key).unwrap()], &stack);
        bindings
            .iter()
            .any(|binding| binding.action().as_any().is::<A>())
    }

    #[gpui::test]
    fn studio_kit_bootstrap_quarantines_keys_and_keeps_existing_order(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.bind_keys([
                KeyBinding::new("escape", ExistingStudioEscape, Some("Studio")),
                KeyBinding::new("tab", ExistingSettingsTab, Some("Appearance")),
            ]);
            let original = keymap(cx);
            init_studio_kit(cx);
            assert!(studio_kit_ready(cx));
            let initialized = keymap(cx);
            assert!(initialized.len() > original.len() && initialized.starts_with(&original));
            init_studio_kit(cx);
            assert_eq!(keymap(cx), initialized);

            let keymap = cx.key_bindings();
            use KeyBindingContextPredicate::{And, Descendant, Identifier, Not};
            let standard = Identifier(KIT_SURFACE.into());
            let owned = And(
                Box::new(standard.clone()),
                Box::new(Not(Box::new(Identifier(LOCAL_TABLE_ESCAPE.into())))),
            );
            let mut exceptions = 0;
            for binding in keymap.borrow().bindings().skip(original.len()) {
                let predicate = binding.predicate();
                let Some(Descendant(parent, child)) = predicate.as_deref() else {
                    panic!("unscoped Kit binding: {binding:?}");
                };
                assert!(matches!(child.as_ref(), Identifier(name)
                    if KIT_WIDGETS.contains(&name.as_str())));
                if parent.as_ref() != &standard {
                    assert_eq!(parent.as_ref(), &owned);
                    assert_eq!(child.as_ref(), &Identifier("DataTable".into()));
                    assert!(
                        binding
                            .action()
                            .as_any()
                            .is::<gpui_component::dialog::Cancel>()
                    );
                    assert_eq!(binding.keystrokes().len(), 1);
                    assert_eq!(
                        binding.keystrokes()[0].unparse(cx.platform_info().os),
                        "escape"
                    );
                    exceptions += 1;
                }
            }
            assert_eq!(exceptions, 1);
            assert!(resolves::<ExistingStudioEscape>(
                cx,
                "escape",
                &["Studio", "Input"]
            ));
            assert!(resolves::<ExistingSettingsTab>(
                cx,
                "tab",
                &["Studio", "Appearance"]
            ));
            assert!(!resolves::<gpui_component::input::Escape>(
                cx,
                "escape",
                &["Studio", "Input"],
            ));
            assert!(!resolves::<gpui_component::input::IndentInline>(
                cx,
                "tab",
                &["Studio", "Appearance", "Input"],
            ));
            assert!(!resolves::<gpui_component::dialog::Cancel>(
                cx,
                "escape",
                &["Studio", "DataTable"],
            ));
            assert!(resolves::<gpui_component::input::Enter>(
                cx,
                "enter",
                &["Studio", KIT_SURFACE, "Input"],
            ));
            assert!(resolves::<gpui_component::input::Escape>(
                cx,
                "escape",
                &["Studio", KIT_SURFACE, "Input"],
            ));
            assert!(resolves::<gpui_component::dialog::Cancel>(
                cx,
                "escape",
                &["Studio", KIT_SURFACE, "DataTable"],
            ));
            assert!(resolves::<gpui_component::dialog::Cancel>(
                cx,
                "escape",
                &["Studio", KIT_SURFACE, "Dialog"],
            ));
            let marked = format!("{KIT_SURFACE} {LOCAL_TABLE_ESCAPE}");
            assert!(!resolves::<gpui_component::dialog::Cancel>(
                cx,
                "escape",
                &["Studio", &marked, "DataTable"],
            ));
            assert!(resolves::<gpui_component::dialog::Cancel>(
                cx,
                "escape",
                &["Studio", &marked, "Dialog"],
            ));
            assert!(resolves::<gpui_component::input::Escape>(
                cx,
                "escape",
                &["Studio", &marked, "Input"],
            ));
        });
    }

    #[gpui::test]
    fn studio_kit_projection_tracks_the_same_theme_as_hero(cx: &mut TestAppContext) {
        cx.update(|cx| {
            init_studio_kit(cx);
            assert!(studio_kit_ready(cx));
            for (dark, expected) in [
                (false, Theme::LIGHT),
                (true, Theme::DARK),
                (false, Theme::LIGHT),
            ] {
                apply_theme(dark, cx);
                let kit = KitTheme::global(cx);
                let hero = &ThemeProvider::get(cx).theme().colors;
                assert_eq!(kit.mode.is_dark(), dark);
                assert_eq!(kit.colors.background, hero.background);
                assert_eq!(kit.colors.foreground, hero.foreground);
                assert_eq!(kit.colors.ring, hero.focus);
                assert_eq!(kit.colors.ring, gpui::Hsla::from(rgb(expected.focus)));
                assert_eq!(kit.colors.table, gpui::Hsla::from(rgb(expected.workspace)));
                assert_eq!(
                    kit.colors.table_head,
                    gpui::Hsla::from(rgb(expected.workspace))
                );
                assert_eq!(
                    kit.colors.table_active,
                    gpui::Hsla::from(rgb(expected.selection))
                );
                assert_eq!(kit.colors.table_active_border, hero.focus);
                assert_eq!(
                    kit.highlight_theme.style.editor_background,
                    Some(gpui::Hsla::from(rgb(expected.canvas))),
                );
            }
        });
    }

    #[gpui::test]
    fn studio_kit_does_not_take_over_foreign_initialization(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::theme::init(cx);
            cx.bind_keys([KeyBinding::new(
                "escape",
                ExistingStudioEscape,
                Some("Studio"),
            )]);
            let original = keymap(cx);
            let foreign = KitTheme::global(cx).mode;
            init_studio_kit(cx);
            assert!(!studio_kit_ready(cx));
            apply_theme(true, cx);
            assert_eq!(KitTheme::global(cx).mode, foreign);
            assert_eq!(keymap(cx), original);
            assert_eq!(
                ThemeProvider::get(cx).theme().colors.focus,
                gpui::Hsla::from(rgb(Theme::DARK.focus)),
            );
        });
    }
}

/// What a screen reader is told, for a test that looks for words in it. The
/// numbers that the platform gives the nodes and the time of the frame are not
/// words: 20 digits hold "0001" now and then.
#[cfg(test)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn spoken(tree: Option<String>) -> String {
    let tree = tree.expect("the tree of the last frame");
    let words = tree.lines().filter(|line| {
        let line = line.trim_start();
        !line.starts_with("\"accesskit_id\"") && !line.starts_with("\"rendered_at\"")
    });
    words.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
#[test]
fn a_test_does_not_hear_the_numbers_of_the_nodes() {
    let tree = "{\n  \"accesskit_id\": \"17000152\",\n  \"label\": \"Row 0002\"\n}";
    let words = spoken(Some(tree.into()));
    assert!(words.contains("0002") && !words.contains("0001"));
}
