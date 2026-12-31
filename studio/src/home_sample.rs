//! The sample of the first day: a small file of orders and three steps. What
//! Home shows of it is what these steps really give, which a test proves.
use super::*;
use lensweft_editor::workflow::{OpenedWorkflow, column_identity::saved::decode_for_run};
use lensweft_runtime::{RememberedFile, SelectedFile};
use lensweft_wait::{Deadline, StopSignal};
use std::sync::Arc;

const FLOW: &str = include_str!("../samples/start-orders.lwflow");
const LOST: Msg = Msg::Source(
    "The sample file could not be written. Nothing was opened.",
    "Không ghi được tệp mẫu. Chưa mở quy trình nào.",
);

pub(super) struct Sample {
    file: &'static str,
    rows: &'static [u8],
    /// The names of the file and the steps in this language.
    words: &'static [(&'static str, &'static str)],
    /// What the last step gives, with its head.
    pub(super) gives: [[&'static str; 2]; 4],
}

const EN: Sample = Sample {
    file: "orders.csv",
    rows: include_bytes!("../samples/orders.csv"),
    words: &[],
    gives: [
        ["Shop", "Orders"],
        ["Riverside", "14"],
        ["North Market", "9"],
        ["Bến Thành", "6"],
    ],
};
const VI: Sample = Sample {
    file: "don-hang.csv",
    rows: include_bytes!("../samples/orders-vi.csv"),
    words: &[
        ("Read orders", "Đọc đơn hàng"),
        ("Keep the paid ones", "Giữ đơn đã trả"),
        ("Count by shop", "Đếm theo cửa hàng"),
        ("Orders by shop", "Đơn theo cửa hàng"),
        ("Paid orders", "Đơn đã trả"),
        ("All orders", "Mọi đơn hàng"),
        ("Orders", "Số đơn"),
        ("paid", "đã trả"),
        (":Status", ":Trạng thái"),
        (":Shop", ":Cửa hàng"),
    ],
    gives: [
        ["Cửa hàng", "Số đơn"],
        ["Riverside", "14"],
        ["North Market", "9"],
        ["Bến Thành", "6"],
    ],
};

impl Sample {
    pub(super) fn of(locale: Locale) -> &'static Self {
        match locale {
            Locale::En => &EN,
            Locale::Vi => &VI,
        }
    }

    /// The three steps, which read the file at this place.
    pub(super) fn draft(&self, file: &str) -> Option<Draft> {
        let mut flow: serde_json::Value = serde_json::from_str(FLOW).ok()?;
        fn put(value: &mut serde_json::Value, words: &[(&str, &str)], file: &str) {
            match value {
                serde_json::Value::String(text) if text == "/orders.csv" => *text = file.into(),
                serde_json::Value::String(text) => {
                    let whole = words.iter().find(|(old, _)| old == text);
                    // A column is saved as its place and its name.
                    let end = { words.iter() }
                        .find(|(old, _)| old.starts_with(':') && text.ends_with(old));
                    if let Some((_, new)) = whole {
                        *text = (*new).into();
                    } else if let Some((old, new)) = end {
                        text.truncate(text.len() - old.len());
                        text.push_str(new);
                    }
                }
                serde_json::Value::Array(all) => {
                    all.iter_mut().for_each(|value| put(value, words, file));
                }
                // An ID is a key, or the value of one, and no word.
                serde_json::Value::Object(map) => { map.iter_mut() }
                    .filter(|(key, _)| !matches!(key.as_str(), "id" | "workflow_id" | "outputs"))
                    .for_each(|(_, value)| put(value, words, file)),
                _ => {}
            }
        }
        put(&mut flow, self.words, file);
        match decode_for_run(&serde_json::to_vec(&flow).ok()?).ok()? {
            OpenedWorkflow::Editable(draft) => Some(Draft::from_template(draft)),
            OpenedWorkflow::ReadOnly(_) => None,
        }
    }
}

/// The file with exactly these rows, so its run needs no question. What is
/// compared is the file that is held, and the run takes only that one, as it is.
fn hold(path: &Path, rows: &[u8]) -> Option<RememberedFile> {
    let control = Arc::new(StopSignal::default().control());
    let deadline = Deadline::after(std::time::Duration::from_secs(5)).ok()?;
    let held = SelectedFile::hold_up_to(path.display().to_string(), 1 << 20, control, deadline);
    let held = held.ok().filter(|held| has_rows(held, rows))?;
    held.remember()
}

fn has_rows(held: &SelectedFile, rows: &[u8]) -> bool {
    let read = held.share().and_then(SelectedFile::capture);
    read.is_ok_and(|read| read.holds(rows))
}

impl Studio {
    /// Opens the sample and runs it. Its file is the app's own, in the folder of
    /// the app, and the run reads nothing else.
    pub(super) fn try_sample(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        self.forget_home_problem();
        let sample = Sample::of(self.locale);
        // Nothing is written before unsaved work was asked about.
        self.before_replacing(window, cx, move |studio, window, cx| {
            let path = { studio.preferences.as_ref() }
                .and_then(|store| store.keep_sample(sample.file, sample.rows).ok());
            let made = path.and_then(|path| {
                let draft = sample.draft(path.to_str()?)?;
                let read = draft.document().body().first()?.id().clone();
                Some((draft, read, hold(&path, sample.rows)?))
            });
            let Some((draft, read, file)) = made else {
                let lost = studio.locale.label(LOST);
                match &mut studio.home {
                    Some(home) => home.problem = Some(lost.into()),
                    None => studio.set_status(lost, true),
                }
                cx.notify();
                return;
            };
            studio.replace_document(Document::Editable(Box::new(draft)), "", window, cx);
            studio.read_file_choices.insert(read.clone(), file.clone());
            studio.allow_one_run([(read, file)], window, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(path: &Path) -> SelectedFile {
        let control = Arc::new(StopSignal::default().control());
        let deadline = Deadline::after(std::time::Duration::from_secs(60)).unwrap();
        SelectedFile::hold_up_to(path.to_str().unwrap().into(), 64, control, deadline).unwrap()
    }

    /// What is compared is the file that is held and not what lies at its path.
    #[test]
    fn the_rows_are_those_of_the_held_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        // Windows gives the long names behind a prefix that a file is not
        // chosen with.
        let folder = folder.to_str().unwrap();
        let folder = PathBuf::from(folder.strip_prefix(r"\\?\").unwrap_or(folder));
        let path = folder.join("orders.csv");
        std::fs::write(&path, "A\n1\n").unwrap();
        assert!(has_rows(&held(&path), b"A\n1\n"));
        assert!(!has_rows(&held(&path), b"A\n2\n"));
        assert!(!has_rows(&held(&path), b"A\n1"));
        assert!(!has_rows(&held(&path), b"A\n1\n2\n"));
        #[cfg(target_os = "linux")]
        {
            std::fs::write(&path, "A\n2\n").unwrap();
            let other = held(&path);
            std::fs::write(folder.join("new.csv"), "A\n1\n").unwrap();
            std::fs::rename(folder.join("new.csv"), &path).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), b"A\n1\n");
            assert!(!has_rows(&other, b"A\n1\n"));
        }
    }
}
