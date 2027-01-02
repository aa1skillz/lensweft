//! Presentation metadata only. Availability still comes from discovery and run support.
use super::{Locale, Msg};

pub(crate) struct Drawing {
    pub id: &'static str,
    pub version: u32,
    pub group: Msg,
    pub heading: Msg,
    pub caption: Msg,
    pub aliases: &'static str,
    light: (&'static str, &'static [u8]),
    dark: (&'static str, &'static [u8]),
}

impl Drawing {
    pub fn path(&self, dark: bool) -> &'static str {
        if dark { self.dark.0 } else { self.light.0 }
    }
    pub fn name(&self, locale: Locale) -> &'static str {
        locale.label(self.caption)
    }
}

pub(crate) fn load(path: &str) -> Option<&'static [u8]> {
    ALL.iter()
        .flat_map(|d| [d.light, d.dark])
        .find(|(name, _)| *name == path)
        .map(|(_, bytes)| bytes)
}
pub(crate) fn find(id: &str, version: u32) -> Option<&'static Drawing> {
    ALL.iter().find(|d| d.id == id && d.version == version)
}

macro_rules! asset {
    ($file:expr) => {
        (
            concat!("actions/", $file),
            include_bytes!(concat!("../../assets/actions/", $file)),
        )
    };
}
macro_rules! tile {
    ($id:literal,$version:literal,$file:literal,$group:ident,$heading:ident,$en:literal,$vi:literal,$terms:literal) => {
        Drawing {
            id: $id,
            version: $version,
            group: $group,
            heading: $heading,
            caption: Msg::Source($en, $vi),
            aliases: $terms,
            light: asset!(concat!($file, ".svg")),
            dark: asset!(concat!($file, "-dark.svg")),
        }
    };
}

const GROUP_0: Msg = Msg::Source("Tables and Excel", "Bảng và Excel");
const GROUP_1: Msg = Msg::Source("Text and dates", "Chữ và ngày");
const GROUP_2: Msg = Msg::Source("Values and lists", "Giá trị và danh sách");
const GROUP_3: Msg = Msg::Source("Flow", "Luồng xử lý");
const GROUP_4: Msg = Msg::Source("Files and folders", "Tệp và thư mục");
const GROUP_5: Msg = Msg::Source("Web services", "Dịch vụ web");
const GROUP_6: Msg = Msg::Source("Scripts", "Mã lệnh");
const GROUP_7: Msg = Msg::Source("Browser", "Trình duyệt");
const GROUP_8: Msg = Msg::Source("Windows", "Windows");
const GROUP_9: Msg = Msg::Source("PDF", "PDF");
const GROUP_10: Msg = Msg::Source("Clipboard", "Bảng tạm");
const SECTION_0: Msg = Msg::Source("Clean up", "Làm sạch");
const SECTION_1: Msg = Msg::Source("Join and split", "Ghép và tách");
const SECTION_2: Msg = Msg::Source("Check", "Kiểm tra");
const SECTION_3: Msg = Msg::Source("Dates", "Ngày tháng");
const SECTION_4: Msg = Msg::Source("Work with rows", "Xử lý hàng");
const SECTION_5: Msg = Msg::Source("JSON", "JSON");
const SECTION_6: Msg = Msg::Source("Yes or no", "Có hoặc không");
const SECTION_7: Msg = Msg::Source("Lists", "Danh sách");
const SECTION_8: Msg = Msg::Source("Numbers", "Số");
const SECTION_9: Msg = Msg::Source("Set values", "Đặt giá trị");
const SECTION_10: Msg = Msg::Source("Control flow", "Điều khiển");
const SECTION_11: Msg = Msg::Source("Other", "Khác");

#[rustfmt::skip]
pub(crate) static ALL:&[Drawing]=&[
    tile!("csv.read", 1, "csv.read-1", GROUP_0, SECTION_11, "Read CSV", "Đọc CSV", "Read CSV Đọc CSV"),
    tile!("csv.write", 1, "csv.write-1", GROUP_0, SECTION_11, "Write CSV", "Ghi CSV", "Write CSV Ghi CSV"),
    tile!("data.deduplicate", 1, "data.deduplicate-1", GROUP_0, SECTION_4, "Remove repeats", "Bỏ hàng trùng", "Deduplicate rows Loại hàng trùng"),
    tile!("data.filter", 2, "data.filter-2", GROUP_0, SECTION_4, "Filter rows", "Lọc hàng", "Filter rows Lọc hàng keep select giữ chọn"),
    tile!("data.group", 2, "data.group-2", GROUP_0, SECTION_4, "Group rows", "Nhóm hàng", "Group rows Nhóm hàng"),
    tile!("data.join", 3, "data.join-3", GROUP_0, SECTION_4, "Compare tables", "So sánh bảng", "Compare tables So sánh bảng"),
    tile!("data.join", 2, "data.join-2", GROUP_0, SECTION_4, "Join tables", "Nối bảng", "Join tables Nối bảng"),
    tile!("data.lookup", 1, "data.lookup-1", GROUP_0, SECTION_4, "Find row", "Tìm hàng", "Find a row in a table Tìm một hàng trong bảng"),
    tile!("data.map_columns", 1, "data.map_columns-1", GROUP_0, SECTION_4, "Map fields", "Ánh xạ cột", "Change columns Đổi các cột"),
    tile!("data.map_columns", 2, "data.map_columns-2", GROUP_0, SECTION_4, "Columns", "Đổi cột", "Change columns Đổi các cột"),
    tile!("data.sort", 2, "data.sort-2", GROUP_0, SECTION_4, "Sort rows", "Sắp xếp hàng", "Sort rows Sắp xếp hàng"),
    tile!("data.validate", 1, "data.validate-1", GROUP_0, SECTION_4, "Check rows", "Kiểm tra hàng", "Validate rows Kiểm tra hàng"),
    tile!("excel.close", 1, "excel.close-1", GROUP_0, SECTION_11, "Close book", "Đóng sổ", "Close workbook Đóng sổ làm việc"),
    tile!("excel.create", 1, "excel.create-1", GROUP_0, SECTION_11, "New book", "Tạo sổ", "New Excel workbook Tạo sổ Excel"),
    tile!("excel.create_file", 1, "excel.create_file-1", GROUP_0, SECTION_11, "New file", "Tạo tệp", "Create Excel file Tạo tệp Excel"),
    tile!("excel.read_file", 1, "excel.read_file-1", GROUP_0, SECTION_11, "Read Excel", "Đọc Excel", "Read Excel file Đọc tệp Excel"),
    tile!("excel.read_range", 1, "excel.read_range-1", GROUP_0, SECTION_11, "Read range", "Đọc vùng", "Read Excel range Đọc vùng Excel"),
    tile!("date.add", 1, "date.add-1", GROUP_1, SECTION_3, "Add days", "Cộng ngày", "Add days to a date Cộng ngày"),
    tile!("date.boundary", 1, "date.boundary-1", GROUP_1, SECTION_3, "Month edge", "Mốc tháng", "Start or end of month Đầu hoặc cuối tháng"),
    tile!("date.compare", 1, "date.compare-1", GROUP_1, SECTION_3, "Compare dates", "So ngày", "Compare dates So sánh ngày"),
    tile!("date.components", 1, "date.components-1", GROUP_1, SECTION_3, "Date parts", "Tách ngày", "Split a date into parts Tách ngày, tháng, năm"),
    tile!("date.difference", 1, "date.difference-1", GROUP_1, SECTION_3, "Days apart", "Cách mấy ngày", "Days between two dates Số ngày giữa hai ngày"),
    tile!("date.format", 1, "date.format-1", GROUP_1, SECTION_3, "Date to text", "Ngày ra chữ", "Turn a date into text Đổi ngày thành văn bản"),
    tile!("date.now", 2, "date.now-2", GROUP_1, SECTION_3, "Today", "Hôm nay", "Get today's date Lấy ngày hôm nay"),
    tile!("date.parse", 1, "date.parse-1", GROUP_1, SECTION_3, "Text to date", "Đọc ngày", "Turn text into a date Đổi văn bản thành ngày"),
    tile!("date.weekday", 1, "date.weekday-1", GROUP_1, SECTION_3, "Weekday", "Thứ mấy", "Day of the week, 1 to 7 Thứ trong tuần, 1 đến 7"),
    tile!("text.case", 1, "text.case-1", GROUP_1, SECTION_0, "Letter case", "Hoa, thường", "Upper or lower case Chữ hoa, chữ thường"),
    tile!("text.compare", 1, "text.compare-1", GROUP_1, SECTION_2, "Compare text", "So sánh chữ", "Compare text So sánh văn bản"),
    tile!("text.count", 1, "text.count-1", GROUP_1, SECTION_2, "Count hits", "Đếm số lần", "Count a text in a text Đếm số lần xuất hiện"),
    tile!("text.format", 2, "text.format-2", GROUP_1, SECTION_1, "Build text", "Ghép chữ", "Put text together Ghép văn bản"),
    tile!("text.format", 1, "text.format-1", GROUP_1, SECTION_1, "Format text", "Định dạng", "Format text Định dạng văn bản"),
    tile!("text.index_of", 1, "text.index_of-1", GROUP_1, SECTION_2, "Find position", "Tìm vị trí", "Find where a text stands Tìm vị trí của văn bản"),
    tile!("text.join", 1, "text.join-1", GROUP_1, SECTION_1, "Join list", "Nối mục", "Join a list into text Nối danh sách thành chữ"),
    tile!("text.length", 1, "text.length-1", GROUP_1, SECTION_2, "Text length", "Đếm ký tự", "Count characters Đếm ký tự"),
    tile!("text.pad", 1, "text.pad-1", GROUP_1, SECTION_0, "Pad text", "Đệm ký tự", "Fill text to a length Thêm ký tự cho đủ độ dài"),
    tile!("text.regex", 1, "text.regex-1", GROUP_1, SECTION_2, "Find pattern", "Tìm theo mẫu", "Find text by a pattern Tìm văn bản theo mẫu"),
    tile!("text.repeat", 1, "text.repeat-1", GROUP_1, SECTION_0, "Repeat text", "Lặp chữ", "Repeat text Lặp văn bản"),
    tile!("text.replace", 1, "text.replace-1", GROUP_1, SECTION_0, "Replace text", "Thay chữ", "Replace text Thay thế văn bản"),
    tile!("text.sanitize_filename", 1, "text.sanitize_filename-1", GROUP_1, SECTION_0, "Fix file name", "Sửa tên tệp", "Make a valid file name Tạo tên tệp hợp lệ"),
    tile!("text.split", 1, "text.split-1", GROUP_1, SECTION_1, "Split text", "Tách văn bản", "Split text Tách văn bản"),
    tile!("text.substring", 1, "text.substring-1", GROUP_1, SECTION_1, "Take part", "Lấy đoạn", "Take part of a text Lấy một phần văn bản"),
    tile!("text.trim", 1, "text.trim-1", GROUP_1, SECTION_0, "Trim text", "Bỏ dấu cách", "Trim text Cắt khoảng trắng"),
    tile!("boolean.and", 1, "boolean.and-1", GROUP_2, SECTION_6, "Both true?", "Cả hai đúng?", "Are both true? Cả hai đều đúng?"),
    tile!("boolean.not", 1, "boolean.not-1", GROUP_2, SECTION_6, "Reverse", "Đảo Có/Không", "Turn yes into no Đảo có thành không"),
    tile!("boolean.or", 1, "boolean.or-1", GROUP_2, SECTION_6, "Either true?", "Có mục đúng?", "Is one of them true? Có điều nào đúng?"),
    tile!("data.extract_json", 1, "data.extract_json-1", GROUP_2, SECTION_5, "JSON value", "Giá trị JSON", "Get a JSON value Lấy giá trị JSON"),
    tile!("data.extract_json", 2, "data.extract_json-2", GROUP_2, SECTION_5, "JSON path", "Đường dẫn JSON", "Read a JSON path Đọc theo đường dẫn JSON"),
    tile!("data.parse_json", 1, "data.parse_json-1", GROUP_2, SECTION_5, "Read JSON", "Đọc JSON", "Read JSON text Đọc văn bản JSON"),
    tile!("list.contains", 1, "list.contains-1", GROUP_2, SECTION_7, "In the list?", "Có trong danh sách?", "Is a text in the list? Danh sách có văn bản này?"),
    tile!("list.get", 1, "list.get-1", GROUP_2, SECTION_7, "Take item", "Lấy mục", "Take an item of a list Lấy một mục danh sách"),
    tile!("list.length", 1, "list.length-1", GROUP_2, SECTION_7, "Count items", "Đếm mục", "Count items of a list Đếm mục của danh sách"),
    tile!("list.reverse", 1, "list.reverse-1", GROUP_2, SECTION_7, "Reverse list", "Đảo thứ tự", "Turn a list around Đảo ngược danh sách"),
    tile!("list.slice", 1, "list.slice-1", GROUP_2, SECTION_7, "Take a slice", "Lấy một đoạn", "Take part of a list Lấy một phần danh sách"),
    tile!("number.abs", 1, "number.abs-1", GROUP_2, SECTION_8, "Absolute", "Bỏ dấu âm", "Drop the minus sign Bỏ dấu âm"),
    tile!("number.add", 1, "number.add-1", GROUP_2, SECTION_8, "Add", "Cộng", "Add numbers Cộng hai số"),
    tile!("number.clamp", 1, "number.clamp-1", GROUP_2, SECTION_8, "Limit", "Giới hạn", "Limit a number Giới hạn một số"),
    tile!("number.compare", 1, "number.compare-1", GROUP_2, SECTION_8, "Compare numbers", "So sánh số", "Compare numbers So sánh hai số"),
    tile!("number.divide", 1, "number.divide-1", GROUP_2, SECTION_8, "Whole part", "Chia nguyên", "Divide, no decimals Chia lấy phần nguyên"),
    tile!("number.max", 1, "number.max-1", GROUP_2, SECTION_8, "Larger", "Số lớn hơn", "Larger of two numbers Số lớn hơn trong hai số"),
    tile!("number.min", 1, "number.min-1", GROUP_2, SECTION_8, "Smaller", "Số nhỏ hơn", "Smaller of two numbers Số nhỏ hơn trong hai số"),
    tile!("number.multiply", 1, "number.multiply-1", GROUP_2, SECTION_8, "Multiply", "Nhân", "Multiply numbers Nhân hai số"),
    tile!("number.negate", 1, "number.negate-1", GROUP_2, SECTION_8, "Flip sign", "Đổi dấu", "Turn plus into minus Đổi dấu số"),
    tile!("number.remainder", 1, "number.remainder-1", GROUP_2, SECTION_8, "Remainder", "Chia lấy dư", "Remainder of a division Phần dư của phép chia"),
    tile!("number.subtract", 1, "number.subtract-1", GROUP_2, SECTION_8, "Subtract", "Trừ", "Subtract numbers Trừ hai số"),
    tile!("var.set", 1, "var.set-1", GROUP_2, SECTION_9, "Set text", "Đặt chữ", "Set a value Đặt giá trị"),
    tile!("var.set", 2, "var.set-2", GROUP_2, SECTION_9, "Set a value", "Đặt giá trị", "Set a value Đặt giá trị"),
    tile!("var.set", 3, "var.set-3", GROUP_2, SECTION_9, "Calculate", "Tính giá trị", "Calculate a value Tính một giá trị"),
    tile!("control.break", 1, "control.break-1", GROUP_3, SECTION_10, "Exit loop", "Thoát vòng lặp", "Break Thoát vòng lặp"),
    tile!("control.continue", 1, "control.continue-1", GROUP_3, SECTION_10, "Next item", "Lần lặp sau", "Continue Lần lặp tiếp theo"),
    tile!("control.for_each", 1, "control.for_each-1", GROUP_3, SECTION_10, "Each item", "Lặp từng mục", "For each item Lặp từng phần tử"),
    tile!("control.for_each", 0, "control.for_each-row", GROUP_3, SECTION_10, "Each row", "Lặp từng hàng", "For each row Lặp từng hàng"),
    tile!("control.if", 1, "control.if-1", GROUP_3, SECTION_10, "If / Else", "Nếu / Khác", "If / Else Nếu / Ngược lại"),
    tile!("control.stop", 1, "control.stop-1", GROUP_3, SECTION_10, "Stop", "Dừng", "Stop workflow Dừng quy trình"),
    tile!("control.try", 1, "control.try-1", GROUP_3, SECTION_10, "Catch errors", "Bắt lỗi", "Try, and catch errors Thử, và bắt lỗi"),
    tile!("queue.raise_business", 1, "queue.raise_business-1", GROUP_3, SECTION_11, "Raise error", "Báo lỗi", "Stop with your own error Dừng với lỗi tự đặt"),
    tile!("system.log", 1, "system.log-1", GROUP_3, SECTION_11, "Log message", "Ghi nhật ký", "Log message Ghi nhật ký"),
    tile!("system.wait", 2, "system.wait-2", GROUP_3, SECTION_11, "Wait", "Chờ", "Wait Chờ"),
    tile!("file.checksum", 1, "file.checksum-1", GROUP_4, SECTION_11, "Checksum", "Mã kiểm tra", "Calculate file checksum Tính mã kiểm tra tệp"),
    tile!("file.copy", 1, "file.copy-1", GROUP_4, SECTION_11, "Copy file", "Sao chép tệp", "Copy file Sao chép tệp"),
    tile!("file.exists", 1, "file.exists-1", GROUP_4, SECTION_11, "File exists?", "Có tệp?", "Check if file exists Kiểm tra tệp tồn tại"),
    tile!("file.info", 1, "file.info-1", GROUP_4, SECTION_11, "File info", "Chi tiết tệp", "Get file information Đọc thông tin tệp"),
    tile!("file.list", 1, "file.list-1", GROUP_4, SECTION_11, "List files", "Liệt kê tệp", "List files Liệt kê tệp"),
    tile!("file.mkdir", 1, "file.mkdir-1", GROUP_4, SECTION_11, "Create folder", "Tạo thư mục", "Create folder Tạo thư mục"),
    tile!("file.move", 1, "file.move-1", GROUP_4, SECTION_11, "Move file", "Di chuyển tệp", "Move file Di chuyển tệp"),
    tile!("file.read_text", 1, "file.read_text-1", GROUP_4, SECTION_11, "Read text", "Đọc chữ", "Read text file Đọc văn bản"),
    tile!("file.rename", 2, "file.rename-2", GROUP_4, SECTION_11, "Rename file", "Đổi tên tệp", "Rename file Đổi tên tệp"),
    tile!("file.unzip", 1, "file.unzip-1", GROUP_4, SECTION_11, "Unzip", "Giải nén", "Extract archive Giải nén tệp"),
    tile!("file.write_text", 1, "file.write_text-1", GROUP_4, SECTION_11, "Write text", "Ghi chữ", "Write text file Ghi văn bản"),
    tile!("file.zip", 1, "file.zip-1", GROUP_4, SECTION_11, "Zip files", "Nén tệp", "Create archive Nén tệp"),
    tile!("http.request", 2, "http.request-2", GROUP_5, SECTION_11, "Send request", "Gửi yêu cầu", "Send HTTP request Gửi yêu cầu HTTP"),
    tile!("http.request", 3, "http.request-3", GROUP_5, SECTION_11, "Web table", "Bảng từ web", "Get a table over HTTP Lấy bảng qua HTTP"),
    tile!("script.javascript", 2, "script.javascript-2", GROUP_6, SECTION_11, "JavaScript", "JavaScript", "Run JavaScript Chạy JavaScript"),
    tile!("script.python", 2, "script.python-2", GROUP_6, SECTION_11, "Python", "Python", "Python script Mã Python"),
    tile!("browser.back", 1, "browser.back-1", GROUP_7, SECTION_11, "Go back", "Quay lại trang", "Go back Quay lại trang"),
    tile!("browser.close", 1, "browser.close-1", GROUP_7, SECTION_11, "Close page", "Đóng web", "Close browser Đóng trình duyệt"),
    tile!("browser.extract_table", 1, "browser.extract_table-1", GROUP_7, SECTION_11, "Read table", "Đọc bảng", "Read a table on a page Đọc bảng trên trang web"),
    tile!("browser.forward", 1, "browser.forward-1", GROUP_7, SECTION_11, "Go forward", "Tiến tới trang", "Go forward Tiến tới trang"),
    tile!("browser.get_text", 1, "browser.get_text-1", GROUP_7, SECTION_11, "Read page", "Đọc trang", "Read text on a page Đọc chữ trên trang web"),
    tile!("browser.launch", 1, "browser.launch-1", GROUP_7, SECTION_11, "Open browser", "Mở web", "Launch browser Mở trình duyệt"),
    tile!("browser.navigate", 1, "browser.navigate-1", GROUP_7, SECTION_11, "Open URL", "Đến URL", "Navigate to URL Đi đến URL"),
    tile!("browser.reload", 1, "browser.reload-1", GROUP_7, SECTION_11, "Reload page", "Tải lại trang", "Reload page Tải lại trang"),
    tile!("browser.wait", 1, "browser.wait-1", GROUP_7, SECTION_11, "Wait for page", "Chờ trang", "Wait for the page Chờ trang web"),
    tile!("desktop.wait", 1, "desktop.wait-1", GROUP_8, SECTION_11, "Wait for UI", "Chờ giao diện", "Wait for UI element Chờ đối tượng UI"),
    tile!("system.choose_file", 1, "system.choose_file-1", GROUP_8, SECTION_11, "Choose file", "Chọn tệp", "Choose file Chọn tệp"),
    tile!("system.choose_folder", 1, "system.choose_folder-1", GROUP_8, SECTION_11, "Choose folder", "Chọn thư mục", "Choose folder Chọn thư mục"),
    tile!("system.confirm", 2, "system.confirm-2", GROUP_8, SECTION_11, "Ask yes/no", "Hỏi có/không", "Ask yes or no Hỏi có hoặc không"),
    tile!("system.environment", 1, "system.environment-1", GROUP_8, SECTION_11, "Read variable", "Đọc biến", "Read a Windows variable Đọc biến của Windows"),
    tile!("system.notify", 1, "system.notify-1", GROUP_8, SECTION_11, "Notify", "Thông báo", "Show notification Hiện thông báo"),
    tile!("system.request_input", 2, "system.request_input-2", GROUP_8, SECTION_11, "Ask values", "Hỏi giá trị", "Ask for values Hỏi người dùng giá trị"),
    tile!("system.session", 1, "system.session-1", GROUP_8, SECTION_11, "Check session", "Xem phiên", "Check Windows session Kiểm tra phiên Windows"),
    tile!("pdf.extract_pages", 1, "pdf.extract_pages-1", GROUP_9, SECTION_11, "Take pages", "Lấy trang", "Extract PDF pages Trích xuất trang PDF"),
    tile!("pdf.merge", 1, "pdf.merge-1", GROUP_9, SECTION_11, "Merge PDF", "Gộp PDF", "Merge PDF Gộp PDF"),
    tile!("pdf.split", 1, "pdf.split-1", GROUP_9, SECTION_11, "Split PDF", "Tách PDF", "Split PDF Tách PDF"),
    tile!("clipboard.read", 1, "clipboard.read-1", GROUP_10, SECTION_11, "Read clip", "Đọc bảng tạm", "Read clipboard Đọc clipboard"),
    tile!("clipboard.write", 1, "clipboard.write-1", GROUP_10, SECTION_11, "Write clip", "Ghi bảng tạm", "Write clipboard Ghi clipboard"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Filter;
    use std::collections::HashSet;
    #[test]
    fn every_insertable_action_has_a_unique_drawing_and_name() {
        for locale in Locale::ALL {
            let mut names = HashSet::new();
            let mut keys = HashSet::new();
            for d in ALL {
                assert!(keys.insert((d.id, d.version)));
                assert!(names.insert(d.name(locale)), "{}", d.name(locale));
                for dark in [true, false] {
                    assert!(load(d.path(dark)).unwrap().starts_with(b"<svg"));
                }
                assert!(!locale.label(d.group).is_empty());
                assert!(!locale.label(d.heading).is_empty());
                assert!(!d.aliases.is_empty());
            }
            for entry in (Filter {
                locale,
                group: None,
            })
            .results("")
            {
                if entry.can_insert() {
                    assert!(
                        find(entry.id, entry.version).is_some(),
                        "{}@{}",
                        entry.id,
                        entry.version
                    );
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    mod frames {
        use super::*;
        use gpui::{TestAppContext, Window, div, img, prelude::*, px, rgb, size};
        struct Grid(Locale, bool);
        impl Render for Grid {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let dark = self.1;
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .font(crate::style::interface_font())
                    .text_size(px(11.))
                    .line_height(px(14.))
                    .bg(rgb(if dark { 0x162023 } else { 0xe3edf0 }))
                    .text_color(rgb(if dark { 0xeceeeb } else { 0x17191b }))
                    .gap(px(10.))
                    .children(ALL.chunks(17).map(|row| {
                        div().flex().gap(px(10.)).children(row.iter().map(|d| {
                            div()
                                .w(px(66.))
                                .h(px(78.))
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(46.))
                                        .flex_none()
                                        .rounded(px(9.))
                                        .bg(rgb(if dark { 0x252a2c } else { 0xffffff }))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(img(d.path(dark)).w(px(44.)).h(px(30.))),
                                )
                                .child(div().w_full().text_center().child(d.name(self.0)))
                        }))
                    }))
            }
        }

        #[gpui::test]
        fn mounted_action_drawings(app: &mut TestAppContext) {
            let Some(dir) = std::env::var_os("LENSWEFT_FORM_GALLERY") else {
                return;
            };
            let _head = crate::ui::form_controls::field::gallery::renderer(app);
            let (grid, cx) = app.add_window_view(|_, _| Grid(Locale::En, false));
            for (w, h) in [(1366, 720), (1920, 1080)] {
                cx.simulate_resize(size(px(w as f32), px(h as f32)));
                for locale in Locale::ALL {
                    for dark in [false, true] {
                        grid.update(cx, |g, c| {
                            *g = Grid(locale, dark);
                            c.notify()
                        });
                        for _ in 0..3 {
                            cx.run_until_parked();
                            cx.update(|w, c| {
                                w.refresh();
                                w.draw(c).clear(c);
                            });
                        }
                        let theme = if dark { "dark" } else { "light" };
                        cx.update(|w, _| w.render_to_image())
                            .unwrap()
                            .save(
                                std::path::PathBuf::from(&dir)
                                    .join(format!("actions-{}-{theme}-{w}.png", locale.code())),
                            )
                            .unwrap();
                    }
                }
            }
        }
    }
}
