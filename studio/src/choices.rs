//! What the user chose about how the workbench looks. It holds for this session
//! at once, and for the next ones where the settings can be written.
use super::*;
use crate::catalog::Group;
use lensweft_runtime::csv::Delimiter;
use serde_json::Value;

const VIEW: &str = "view";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Choices {
    /// Each step shows its place, "#4".
    pub(super) numbers: bool,
    /// Which steps have their tables as threads on the canvas.
    pub(super) threads: Threads,
    /// Left to right, all steps stand on one line and not in rows.
    pub(super) one_line: bool,
    /// Most recently chosen canvas directions, by workflow, newest first.
    directions: Vec<(String, bool)>,
    /// The height that the user gave the results under the workflow. None: as
    /// high as the rows need.
    pub(super) sheet: Option<u16>,
    /// What stands between two values in a saved table.
    pub(super) separator: Separator,
    /// The groups of actions that are closed.
    pub(super) closed: Vec<Group>,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            numbers: true,
            threads: Threads::Chosen,
            one_line: false,
            directions: Vec::new(),
            sheet: None,
            separator: Separator::Comma,
            closed: Vec::new(),
        }
    }
}

/// The line that says the order of the steps is no thread and always stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Threads {
    Chosen,
    All,
    None,
}

impl Threads {
    pub(super) const ALL: [Self; 3] = [Self::Chosen, Self::All, Self::None];

    /// What the key chooses after this one.
    pub(super) fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    /// Its name in the settings file.
    fn code(self) -> &'static str {
        match self {
            Self::Chosen => "chosen",
            Self::All => "all",
            Self::None => "none",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Separator {
    Comma,
    Semicolon,
    Tab,
}

impl Separator {
    pub(super) const ALL: [Self; 3] = [Self::Comma, Self::Semicolon, Self::Tab];

    pub(super) fn delimiter(self) -> Delimiter {
        match self {
            Self::Comma => Delimiter::Comma,
            Self::Semicolon => Delimiter::Semicolon,
            Self::Tab => Delimiter::Tab,
        }
    }

    /// Its short form on a button, and its name.
    pub(super) fn words(self) -> (Msg, Msg) {
        match self {
            Self::Comma => (Msg::Source(",", ","), Msg::Source("Comma", "Dấu phẩy")),
            Self::Semicolon => (
                Msg::Source(";", ";"),
                Msg::Source("Semicolon", "Dấu chấm phẩy"),
            ),
            Self::Tab => (Msg::Source("Tab", "Tab"), Msg::Source("Tab", "Dấu tab")),
        }
    }

    /// Its name in the settings file.
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::Comma => "comma",
            Self::Semicolon => "semicolon",
            Self::Tab => "tab",
        }
    }
}

fn group_code(group: Group) -> String {
    format!("{group:?}").to_lowercase()
}

impl Choices {
    const RECENT: usize = 64;

    pub(super) fn direction(&self, workflow: &str) -> Option<Orientation> {
        let (_, across) = self.directions.iter().find(|(key, _)| key == workflow)?;
        Some(if *across {
            Orientation::Horizontal
        } else {
            Orientation::Vertical
        })
    }

    pub(super) fn forget_direction(&mut self, workflow: &str) {
        self.directions.retain(|(key, _)| key != workflow);
    }

    pub(super) fn remember_direction(&mut self, workflow: String, direction: Orientation) {
        self.forget_direction(&workflow);
        self.directions
            .insert(0, (workflow, direction == Orientation::Horizontal));
        self.directions.truncate(Self::RECENT);
    }

    /// A value that says nothing here is left at its default.
    pub(super) fn read(data: &Value) -> Self {
        let view = &data[VIEW];
        let mut choices = Self::default();
        if let Some(numbers) = view["step_numbers"].as_bool() {
            choices.numbers = numbers;
        }
        let threads = view["data_threads"].as_str();
        let mut known = Threads::ALL.into_iter();
        if let Some(known) = known.find(|one| Some(one.code()) == threads) {
            choices.threads = known;
        }
        choices.one_line = view["one_line"].as_bool().unwrap_or(false);
        choices.directions = view["canvas_directions"]
            .as_array()
            .into_iter()
            .flatten()
            .take(Self::RECENT)
            .filter_map(|pair| Some((pair[0].as_str()?.to_owned(), pair[1].as_bool()?)))
            .collect();
        let height = view["results_height"].as_u64();
        choices.sheet = height.and_then(|height| u16::try_from(height).ok());
        let separator = view["csv_separator"].as_str();
        let mut known = Separator::ALL.into_iter();
        if let Some(known) = known.find(|one| Some(one.code()) == separator) {
            choices.separator = known;
        }
        let closed = view["closed_groups"].as_array().into_iter().flatten();
        let closed: Vec<_> = closed.filter_map(Value::as_str).collect();
        choices.closed = library::groups()
            .filter(|group| closed.contains(&group_code(*group).as_str()))
            .collect();
        choices
    }

    pub(super) fn write(&self, data: &mut Value) {
        let closed: Vec<_> = self.closed.iter().copied().map(group_code).collect();
        data[VIEW] = serde_json::json!({
            "step_numbers": self.numbers,
            "data_threads": self.threads.code(),
            "one_line": self.one_line,
            "canvas_directions": self.directions,
            "results_height": self.sheet,
            "csv_separator": self.separator.code(),
            "closed_groups": closed,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_come_back_and_wrong_values_are_left_out() {
        let mut choices = Choices {
            numbers: false,
            threads: Threads::None,
            one_line: true,
            directions: vec![("orders".into(), true)],
            sheet: Some(312),
            separator: Separator::Semicolon,
            closed: vec![Group::Excel, Group::Data],
        };
        let mut data = serde_json::json!({"theme": "dark"});
        assert_eq!(Choices::read(&data), Choices::default());
        choices.write(&mut data);
        assert_eq!(data["theme"], "dark");
        let mut read = Choices::read(&data);
        // They come back in the order of the list.
        read.closed.sort_by_key(|group| *group as usize);
        choices.closed.sort_by_key(|group| *group as usize);
        assert_eq!(read, choices);
        data[VIEW] = serde_json::json!({
            "step_numbers": "no",
            "data_threads": "some",
            "results_height": -4,
            "csv_separator": "pipe",
            "closed_groups": ["excel", 7, "later"],
        });
        let closed = vec![Group::Excel];
        let wanted = Choices {
            closed,
            ..Choices::default()
        };
        assert_eq!(Choices::read(&data), wanted);
    }
}
