//! What Studio says about the scripts of a person, and the process that runs them.

use lensweft_script::{Kind, Problem, Runner};

use crate::catalog::Locale;
use crate::studio::run_results::readable;

/// None when the system does not tell where this program is.
pub(crate) fn runner() -> Option<&'static Runner> {
    static RUNNER: std::sync::OnceLock<Option<Runner>> = std::sync::OnceLock::new();
    RUNNER.get_or_init(|| Runner::this_program().ok()).as_ref()
}

/// The test program has no `main` of its own, and must be the worker too.
#[cfg(test)]
#[ctor::ctor(unsafe)]
fn worker() {
    lensweft_script::worker_if_asked();
}

pub(crate) fn kind(kind: Kind, locale: Locale) -> &'static str {
    let (en, vi) = match kind {
        Kind::Text => ("Text", "Văn bản"),
        Kind::Whole => ("Whole number", "Số nguyên"),
        Kind::YesNo => ("Yes or no", "Đúng/sai"),
        Kind::Date => ("Date", "Ngày"),
        Kind::List => ("List", "Danh sách"),
        Kind::Table => ("Table", "Bảng"),
        Kind::Json => ("JSON", "JSON"),
    };
    match locale {
        Locale::En => en,
        Locale::Vi => vi,
    }
}

/// What went wrong in a script and what to do. It never has data of a cell.
pub(crate) fn words(problem: &Problem, locale: Locale) -> String {
    let say = |en: String, vi: String| match locale {
        Locale::En => en,
        Locale::Vi => vi,
    };
    let fixed = |en: &str, vi: &str| say(en.into(), vi.into());
    let at = |line: &Option<u32>| match (line, locale) {
        (None, _) => String::new(),
        (Some(line), Locale::En) => format!("Line {line}: "),
        (Some(line), Locale::Vi) => format!("Dòng {line}: "),
    };
    match problem {
        Problem::Syntax { message, line } => {
            let (at, message) = (at(line), readable(message));
            say(
                format!("{at}the code is not finished or has a typing mistake. {message}"),
                format!("{at}code chưa viết xong hoặc gõ sai. {message}"),
            )
        }
        Problem::Threw { message, line } => {
            // What the user wrote in `new Error(…)` says enough.
            let message = message.strip_prefix("Error: ").unwrap_or(message);
            format!("{}{}", at(line), readable(message))
        }
        Problem::NeverEnds => fixed(
            "The code waits for something that never comes. Check its await.",
            "Code đang chờ một việc không bao giờ xong. Hãy kiểm tra chỗ có await.",
        ),
        Problem::TimeLimit => fixed(
            "The code reached its time limit and was stopped. Look for a loop that does not end, or raise the time limit of the step.",
            "Code chạy quá giới hạn thời gian nên đã bị dừng. Hãy tìm vòng lặp không kết thúc, hoặc tăng giới hạn thời gian của bước.",
        ),
        Problem::MemoryLimit => fixed(
            "The code used more memory than a script may have. Work on fewer rows at a time.",
            "Code dùng quá lượng bộ nhớ cho phép. Hãy xử lý ít dòng hơn mỗi lần.",
        ),
        Problem::NoResults => fixed(
            "The code gave nothing back. End it with return { name: value }, with the names of the results.",
            "Code không trả về gì. Hãy kết thúc bằng return { tên: giá trị }, dùng đúng tên các kết quả.",
        ),
        Problem::MissingResult(name) => {
            let name = readable(name);
            say(
                format!(
                    "The code did not give back \"{name}\". Add it to return, or remove that result."
                ),
                format!("Code chưa trả về \"{name}\". Hãy thêm vào return, hoặc xoá kết quả đó."),
            )
        }
        Problem::UnknownResult { name, .. } => {
            let name = readable(name);
            say(
                format!(
                    "The code gives back \"{name}\", which is not a result of this step. Add it to the results, or take it out of return."
                ),
                format!(
                    "Code trả về \"{name}\" nhưng bước chưa có kết quả này. Hãy thêm vào mục Kết quả, hoặc bỏ khỏi return."
                ),
            )
        }
        Problem::WrongKind(name) => {
            let name = readable(name);
            say(
                format!(
                    "The value of \"{name}\" is not of the type that this result has. Change the type, or the value in return."
                ),
                format!(
                    "Giá trị của \"{name}\" không đúng kiểu của kết quả này. Hãy đổi kiểu, hoặc đổi giá trị trong return."
                ),
            )
        }
        Problem::WrongCell {
            result,
            row,
            column,
        } => {
            let (result, column) = (readable(result), readable(column));
            say(
                format!(
                    "In \"{result}\", row {row}, the value of column \"{column}\" does not fit in a cell. A cell takes text, a number, a date, true or false."
                ),
                format!(
                    "Trong \"{result}\", dòng {row}, giá trị ở cột \"{column}\" không đặt vào ô được. Một ô nhận văn bản, số, ngày, true hoặc false."
                ),
            )
        }
        Problem::MissingColumn { result, column } => {
            let (result, column) = (readable(result), readable(column));
            say(
                format!(
                    "The rows of \"{result}\" have no column \"{column}\", which this step names. Try the code again to take its new columns."
                ),
                format!(
                    "Các dòng của \"{result}\" thiếu cột \"{column}\" mà bước này đã ghi. Hãy chạy thử lại để lấy các cột mới."
                ),
            )
        }
        Problem::UnknownColumn { result, column } => {
            let (result, column) = (readable(result), readable(column));
            say(
                format!(
                    "The rows of \"{result}\" have a column \"{column}\", which this step does not name. Try the code again to take its new columns."
                ),
                format!(
                    "Các dòng của \"{result}\" có thêm cột \"{column}\" mà bước này chưa ghi. Hãy chạy thử lại để lấy các cột mới."
                ),
            )
        }
        Problem::TooLong(name) => {
            let name = readable(name);
            say(
                format!(
                    "\"{name}\" is longer than a data item can hold. Return a table for a lot of data."
                ),
                format!(
                    "\"{name}\" dài hơn mức một mục dữ liệu có thể chứa. Nếu có nhiều dữ liệu, hãy trả về bảng."
                ),
            )
        }
        Problem::PythonInexactNumber(name) => python_integer(name, locale),
        Problem::InexactNumber(name) => {
            let name = readable(name);
            say(
                format!(
                    "The number in \"{name}\" is too large for JavaScript to hold exactly. Use text for it."
                ),
                format!(
                    "Số trong \"{name}\" quá lớn nên JavaScript không giữ chính xác được. Hãy dùng văn bản cho số này."
                ),
            )
        }
        Problem::HalfCharacter => fixed(
            "A text holds half of a character, such as an emoji that was cut in two. Cut text with Array.from(text), which keeps characters whole.",
            "Có văn bản chứa nửa ký tự, ví dụ một emoji bị cắt đôi. Hãy cắt văn bản bằng Array.from(text) để giữ nguyên từng ký tự.",
        ),
        Problem::ColumnName(name) => {
            let name = readable(name);
            say(
                format!(
                    "A column of \"{name}\" has no name, or a name longer than 80 bytes. Give each column a short name."
                ),
                format!(
                    "Một cột của \"{name}\" không có tên hoặc tên dài hơn 80 byte. Hãy đặt tên ngắn cho từng cột."
                ),
            )
        }
        Problem::TooMuchData => fixed(
            "The step passes more data than a script may have. Take only the columns and rows that the code needs.",
            "Bước đưa vào hoặc trả về quá nhiều dữ liệu. Hãy chỉ lấy các cột và dòng mà code cần.",
        ),
        Problem::TooMuchCode => fixed("The code is too long.", "Code quá dài."),
        Problem::Stopped => fixed("The code was stopped.", "Code đã được dừng."),
        Problem::CannotStart => fixed(
            "This computer did not let Studio start its JavaScript part. Restart Studio, then run again.",
            "Máy này không cho Studio khởi động phần chạy JavaScript. Hãy mở lại Studio rồi chạy lại.",
        ),
        Problem::Broken => fixed(
            "The JavaScript part ended without an answer. Run again. If it happens each time, use less data in the code.",
            "Phần chạy JavaScript dừng mà không trả lời. Hãy chạy lại. Nếu lần nào cũng vậy, hãy dùng ít dữ liệu hơn trong code.",
        ),
    }
}

#[cfg(test)]
#[path = "script_tests.rs"]
mod tests;

pub(crate) fn python_integer(name: &str, locale: Locale) -> String {
    let name = readable(name);
    match locale {
        Locale::En => format!(
            "The number in \"{name}\" exceeds the exact integer range Studio can send to Python. Use text for it."
        ),
        Locale::Vi => format!(
            "Số trong \"{name}\" vượt phạm vi số nguyên Studio có thể gửi chính xác sang Python. Hãy dùng văn bản cho số này."
        ),
    }
}
