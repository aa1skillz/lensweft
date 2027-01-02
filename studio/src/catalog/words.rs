//! The words of every action, in one place: what it is called in the list,
//! what each of its fields is called, and an example where a label alone does
//! not show what to type. A label says what a person fills in, not the type
//! that is stored.
use super::{Field, Msg, Role};

/// What is written into an empty field.
pub(crate) type Example = Option<Msg>;

struct Words {
    id: &'static str,
    key: &'static str,
    label: Msg,
    example: Example,
}

macro_rules! words {
    ($($id:literal $key:literal: $en:literal / $vi:literal $(, $ex_en:literal / $ex_vi:literal)?;)*) => {
        &[$(Words {
            id: $id,
            key: $key,
            label: Msg::Source($en, $vi),
            example: words!(@ex $($ex_en / $ex_vi)?),
        },)*]
    };
    (@ex) => { None };
    (@ex $en:literal / $vi:literal) => {
        Some(Msg::Source(concat!("Example: ", $en), concat!("Ví dụ: ", $vi)))
    };
}

#[rustfmt::skip]
const INPUTS: &[Words] = words! {
    "system.log" "message": "Message" / "Nội dung ghi", "Orders are ready" / "Đã có đơn hàng";
    "queue.raise_business" "code": "Error code" / "Mã lỗi", "ORDER_MISSING" / "THIEU_DON_HANG";
    "queue.raise_business" "message": "What went wrong" / "Đã xảy ra chuyện gì", "The order has no address" / "Đơn hàng không có địa chỉ";
    "system.environment" "name": "Name of the variable" / "Tên biến môi trường", "COMPUTERNAME" / "COMPUTERNAME";
    "system.notify" "title": "Title" / "Tiêu đề", "Orders are ready" / "Đã có đơn hàng";
    "system.notify" "message": "Message" / "Nội dung", "42 orders were read" / "Đã đọc 42 đơn hàng";
    "system.confirm" "message": "Question" / "Câu hỏi", "Send the report now?" / "Gửi báo cáo bây giờ?";
    "system.confirm" "timeout": "Wait at most (ms)" / "Chờ tối đa (ms)", "60000" / "60000";
    "system.request_input" "schema": "Questions (JSON)" / "Các câu hỏi (JSON)";
    "system.request_input" "timeout": "Wait at most (ms)" / "Chờ tối đa (ms)", "60000" / "60000";
    "system.wait" "duration": "Wait for" / "Chờ trong", "5" / "5";
    "system.choose_file" "filter": "File types" / "Loại tệp", "*.xlsx" / "*.xlsx";
    "browser.launch" "profile": "Browser profile" / "Hồ sơ trình duyệt", "Work" / "Công việc";
    "browser.launch" "headless": "Run without a window" / "Chạy không hiện cửa sổ", "false" / "false";
    "browser.wait" "session": "Browser" / "Trình duyệt";
    "browser.wait" "target": "Place on the page" / "Vị trí trên trang";
    "browser.wait" "timeout": "Wait at most (ms)" / "Chờ tối đa (ms)", "5000" / "5000";
    "browser.wait" "condition": "Wait until it" / "Chờ đến khi nó";
    "browser.wait" "expected": "Text to wait for" / "Văn bản cần chờ", "Saved" / "Đã lưu";
    "browser.wait" "stable_ms": "Must stay still for (ms)" / "Phải đứng yên trong (ms)", "500" / "500";
    "browser.get_text" "session": "Browser" / "Trình duyệt";
    "browser.get_text" "target": "Place on the page" / "Vị trí trên trang";
    "browser.extract_table" "session": "Browser" / "Trình duyệt";
    "browser.extract_table" "target": "Place on the page" / "Vị trí trên trang";
    "browser.close" "session": "Browser" / "Trình duyệt";
    "browser.navigate" "session": "Browser" / "Trình duyệt";
    "browser.navigate" "url": "Address" / "Địa chỉ trang", "https://example.com/orders" / "https://example.com/orders";
    "file.checksum" "path": "File" / "Tệp", "C:\\Data\\orders.csv" / "C:\\DuLieu\\don-hang.csv";
    "file.read_text" "path": "File" / "Tệp", "C:\\Data\\notes.txt" / "C:\\DuLieu\\ghi-chu.txt";
    "file.read_text" "encoding": "Encoding" / "Bảng mã", "utf-8" / "utf-8";
    "file.exists" "path": "File" / "Tệp", "C:\\Data\\orders.csv" / "C:\\DuLieu\\don-hang.csv";
    "file.info" "path": "File" / "Tệp", "C:\\Data\\orders.csv" / "C:\\DuLieu\\don-hang.csv";
    "file.write_text" "path": "Save to" / "Lưu vào", "C:\\Data\\notes.txt" / "C:\\DuLieu\\ghi-chu.txt";
    "file.write_text" "text": "Text to write" / "Văn bản cần ghi", "Done" / "Đã xong";
    "file.write_text" "collision": "If the file exists" / "Nếu tệp đã có";
    "file.write_text" "encoding": "Encoding" / "Bảng mã";
    "file.rename" "source": "File" / "Tệp", "C:\\Data\\orders.csv" / "C:\\DuLieu\\don-hang.csv";
    "file.rename" "name": "New name" / "Tên mới", "orders-old.csv" / "don-hang-cu.csv";
    "file.rename" "collision": "If the name is taken" / "Nếu tên đã có";
    "file.zip" "files": "Files to pack" / "Các tệp cần nén";
    "file.zip" "destination": "Save the archive to" / "Lưu tệp nén vào", "C:\\Data\\orders.zip" / "C:\\DuLieu\\don-hang.zip";
    "file.zip" "collision": "If the file exists" / "Nếu tệp đã có";
    "file.copy" "source": "File" / "Tệp", "C:\\Data\\orders.csv" / "C:\\DuLieu\\don-hang.csv";
    "file.copy" "destination": "Copy to" / "Sao chép đến", "D:\\Backup\\orders.csv" / "D:\\SaoLuu\\don-hang.csv";
    "file.copy" "collision": "If the file exists" / "Nếu tệp đã có";
    "file.move" "source": "File" / "Tệp", "C:\\Data\\orders.csv" / "C:\\DuLieu\\don-hang.csv";
    "file.move" "destination": "Move to" / "Di chuyển đến", "D:\\Done\\orders.csv" / "D:\\DaXong\\don-hang.csv";
    "file.move" "collision": "If the file exists" / "Nếu tệp đã có";
    "file.mkdir" "folder": "New folder" / "Thư mục mới", "C:\\Data\\2027" / "C:\\DuLieu\\2027";
    "file.list" "folder": "Folder" / "Thư mục", "C:\\Data" / "C:\\DuLieu";
    "file.list" "pattern": "Only files named like" / "Chỉ lấy tệp có tên dạng", "*.csv" / "*.csv";
    "file.unzip" "source": "Archive" / "Tệp nén", "C:\\Data\\orders.zip" / "C:\\DuLieu\\don-hang.zip";
    "file.unzip" "destination": "Extract into" / "Giải nén vào", "C:\\Data\\orders" / "C:\\DuLieu\\don-hang";
    "file.unzip" "collision": "If a file exists" / "Nếu tệp đã có";
    "csv.read" "path": "File" / "Tệp", "C:\\Data\\orders.csv" / "C:\\DuLieu\\don-hang.csv";
    "csv.read" "delimiter": "Separator" / "Dấu phân cách";
    "csv.read" "encoding": "Encoding" / "Bảng mã";
    "csv.read" "schema": "Columns" / "Các cột";
    "csv.write" "table": "Table" / "Bảng";
    "csv.write" "path": "Save to" / "Lưu vào", "C:\\Data\\orders.csv" / "C:\\DuLieu\\don-hang.csv";
    "csv.write" "collision": "If the file exists" / "Nếu tệp đã có";
    "csv.write" "delimiter": "Separator" / "Dấu phân cách";
    "excel.create_file" "table": "Table" / "Bảng";
    "excel.create_file" "path": "Save to" / "Lưu vào", "C:\\Data\\orders.xlsx" / "C:\\DuLieu\\don-hang.xlsx";
    "excel.create_file" "sheet": "Name of the sheet" / "Tên trang tính", "Orders" / "Đơn hàng";
    "excel.create_file" "collision": "If the file exists" / "Nếu tệp đã có";
    "excel.read_file" "path": "File" / "Tệp", "C:\\Data\\orders.xlsx" / "C:\\DuLieu\\don-hang.xlsx";
    "excel.read_file" "sheet": "Sheet" / "Trang tính", "Sheet1" / "Sheet1";
    "excel.read_file" "range": "Cells" / "Vùng ô", "A1:D20" / "A1:D20";
    "excel.read_range" "session": "Open workbook" / "Sổ đang mở";
    "excel.read_range" "sheet": "Sheet" / "Trang tính", "Sheet1" / "Sheet1";
    "excel.read_range" "range": "Cells" / "Vùng ô", "A1:D20" / "A1:D20";
    "excel.close" "session": "Open workbook" / "Sổ đang mở";
    "excel.close" "save": "Changes" / "Các thay đổi";
    "pdf.extract_pages" "path": "PDF file" / "Tệp PDF", "C:\\Data\\report.pdf" / "C:\\DuLieu\\bao-cao.pdf";
    "pdf.extract_pages" "pages": "Pages, one number on each line" / "Các trang, mỗi dòng một số";
    "pdf.extract_pages" "destination": "Save to" / "Lưu vào", "C:\\Data\\pages.pdf" / "C:\\DuLieu\\cac-trang.pdf";
    "pdf.extract_pages" "collision": "If the file exists" / "Nếu tệp đã có";
    "pdf.split" "path": "PDF file" / "Tệp PDF", "C:\\Data\\report.pdf" / "C:\\DuLieu\\bao-cao.pdf";
    "pdf.split" "pages": "Pages, one number on each line" / "Các trang, mỗi dòng một số";
    "pdf.split" "folder": "Save into the folder" / "Lưu vào thư mục", "C:\\Data\\pages" / "C:\\DuLieu\\cac-trang";
    "pdf.split" "collision": "If a file exists" / "Nếu tệp đã có";
    "pdf.merge" "files": "PDF files, in this order" / "Các tệp PDF, theo thứ tự này";
    "pdf.merge" "path": "Save to" / "Lưu vào", "C:\\Data\\all.pdf" / "C:\\DuLieu\\tat-ca.pdf";
    "pdf.merge" "collision": "If the file exists" / "Nếu tệp đã có";
    "text.replace" "text": "In" / "Trong", "Order 42 is open" / "Đơn 42 đang mở";
    "text.replace" "from": "Find" / "Tìm", "open" / "đang mở";
    "text.replace" "to": "Replace with" / "Thay bằng", "closed" / "đã đóng";
    "text.sanitize_filename" "text": "Name to clean" / "Tên cần sửa", "Report 1/2?.txt" / "Báo cáo 1/2?.txt";
    "text.split" "text": "Text" / "Văn bản", "red, green, blue" / "đỏ, lục, lam";
    "text.split" "delimiter": "Split at" / "Tách tại", "," / ",";
    "text.trim" "text": "Text" / "Văn bản";
    "text.format" "template": "Text with places for values" / "Văn bản có chỗ cho giá trị", "Hello {name}" / "Xin chào {name}";
    "text.format" "values": "Values" / "Các giá trị";
    "text.format" "pieces": "Text and values" / "Chữ và giá trị";
    "text.regex" "text": "Text" / "Văn bản", "Order 42, order 43" / "Đơn 42, đơn 43";
    "text.regex" "pattern": "Pattern" / "Mẫu tìm", "[0-9]+" / "[0-9]+";
    "text.case" "text": "Text" / "Văn bản", "Hanoi" / "Hà Nội";
    "text.case" "mode": "Change to" / "Đổi thành";
    "text.length" "text": "Text" / "Văn bản", "Hanoi" / "Hà Nội";
    "text.length" "unit": "Count" / "Đếm";
    "text.compare" "left": "First text" / "Văn bản thứ nhất";
    "text.compare" "right": "Second text" / "Văn bản thứ hai";
    "text.compare" "operator": "How to compare" / "Cách so sánh";
    "text.join" "parts": "List" / "Danh sách";
    "text.join" "delimiter": "Put between" / "Chèn vào giữa", "," / ",";
    "text.substring" "text": "Text" / "Văn bản", "ORDER-42" / "DON-42";
    "text.substring" "start": "Characters to skip" / "Số ký tự bỏ qua", "6" / "4";
    "text.substring" "count": "Characters to take" / "Số ký tự lấy", "2" / "2";
    "text.index_of" "text": "In" / "Trong", "Order 42 is open" / "Đơn 42 đang mở";
    "text.index_of" "needle": "Find" / "Tìm", "42" / "42";
    "text.repeat" "text": "Text" / "Văn bản", "-" / "-";
    "text.repeat" "count": "How many times" / "Số lần", "3" / "3";
    "text.pad" "text": "Text" / "Văn bản", "42" / "42";
    "text.pad" "width": "Length to reach" / "Độ dài cần đạt", "6" / "6";
    "text.pad" "pad": "Fill with" / "Thêm ký tự", "0" / "0";
    "text.pad" "side": "Add on the" / "Thêm vào bên";
    "text.count" "text": "In" / "Trong", "red, green, red" / "đỏ, lục, đỏ";
    "text.count" "needle": "Find" / "Tìm", "red" / "đỏ";
    "date.add" "value": "Date" / "Ngày", "2027-01-31" / "2027-01-31";
    "date.add" "amount": "Days to add" / "Số ngày cần cộng", "7" / "7";
    "date.add" "unit": "Unit" / "Đơn vị", "day" / "day";
    "date.boundary" "value": "Date" / "Ngày", "2027-01-31" / "2027-01-31";
    "date.boundary" "which": "Take the" / "Lấy";
    "date.parse" "text": "Text with the date" / "Văn bản có ngày", "31/01/2027" / "31/01/2027";
    "date.parse" "format": "How the date is written" / "Ngày được viết theo dạng", "dd/MM/yyyy" / "dd/MM/yyyy";
    "date.parse" "timezone": "Time zone" / "Múi giờ";
    "date.format" "value": "Date" / "Ngày", "2027-01-31" / "2027-01-31";
    "date.format" "format": "Write it like" / "Viết theo dạng", "dd/MM/yyyy" / "dd/MM/yyyy";
    "date.format" "locale": "Language" / "Ngôn ngữ";
    "date.difference" "left": "Later date" / "Ngày sau", "2027-01-31" / "2027-01-31";
    "date.difference" "right": "Earlier date" / "Ngày trước", "2027-01-01" / "2027-01-01";
    "date.compare" "left": "First date" / "Ngày thứ nhất", "2027-01-01" / "2027-01-01";
    "date.compare" "right": "Second date" / "Ngày thứ hai", "2027-01-31" / "2027-01-31";
    "date.compare" "operator": "How to compare" / "Cách so sánh";
    "date.weekday" "value": "Date" / "Ngày", "2027-01-31" / "2027-01-31";
    "date.components" "value": "Date" / "Ngày", "2027-01-31" / "2027-01-31";
    "var.set" "value": "New value" / "Giá trị mới", "42" / "42";
    "var.set" "formula": "Formula" / "Công thức";
    "boolean.and" "left": "First" / "Điều thứ nhất";
    "boolean.and" "right": "Second" / "Điều thứ hai";
    "boolean.or" "left": "First" / "Điều thứ nhất";
    "boolean.or" "right": "Second" / "Điều thứ hai";
    "boolean.not" "value": "Value to turn around" / "Giá trị cần đảo";
    "number.add" "left": "First number" / "Số thứ nhất", "40" / "40";
    "number.add" "right": "Second number" / "Số thứ hai", "2" / "2";
    "number.subtract" "left": "From" / "Từ số", "44" / "44";
    "number.subtract" "right": "Take away" / "Trừ đi", "2" / "2";
    "number.multiply" "left": "First number" / "Số thứ nhất", "21" / "21";
    "number.multiply" "right": "Second number" / "Số thứ hai", "2" / "2";
    "number.divide" "left": "Number to divide" / "Số bị chia", "85" / "85";
    "number.divide" "right": "Divide by" / "Chia cho", "2" / "2";
    "number.remainder" "left": "Number to divide" / "Số bị chia", "85" / "85";
    "number.remainder" "right": "Divide by" / "Chia cho", "2" / "2";
    "number.compare" "left": "First number" / "Số thứ nhất", "40" / "40";
    "number.compare" "right": "Second number" / "Số thứ hai", "42" / "42";
    "number.compare" "operator": "How to compare" / "Cách so sánh";
    "number.abs" "value": "Number" / "Số", "-42" / "-42";
    "number.negate" "value": "Number" / "Số", "42" / "42";
    "number.min" "left": "First number" / "Số thứ nhất", "40" / "40";
    "number.min" "right": "Second number" / "Số thứ hai", "42" / "42";
    "number.max" "left": "First number" / "Số thứ nhất", "40" / "40";
    "number.max" "right": "Second number" / "Số thứ hai", "42" / "42";
    "number.clamp" "value": "Number" / "Số", "120" / "120";
    "number.clamp" "min": "Not below" / "Không dưới", "0" / "0";
    "number.clamp" "max": "Not above" / "Không quá", "100" / "100";
    "list.length" "parts": "List" / "Danh sách";
    "list.get" "parts": "List" / "Danh sách";
    "list.get" "index": "Items to skip" / "Số mục bỏ qua", "0 takes the first" / "0 là lấy mục đầu";
    "list.contains" "parts": "List" / "Danh sách";
    "list.contains" "text": "Find" / "Tìm", "red" / "đỏ";
    "list.slice" "parts": "List" / "Danh sách";
    "list.slice" "start": "Items to skip" / "Số mục bỏ qua", "0" / "0";
    "list.slice" "count": "Items to take" / "Số mục lấy", "10" / "10";
    "list.reverse" "parts": "List" / "Danh sách";
    "script.javascript" "script": "Code" / "Mã lệnh";
    "script.python" "script": "Code" / "Mã lệnh";
    "data.join" "left": "First table" / "Bảng thứ nhất";
    "data.join" "right": "Second table" / "Bảng thứ hai";
    "data.join" "options": "How to compare" / "Cách so sánh";
    "http.request" "host": "Server" / "Máy chủ", "api.example.com" / "api.example.com";
    "http.request" "path": "Path" / "Đường dẫn trên máy chủ", "/orders?status=open" / "/orders?status=open";
    "http.request" "connection": "Connection" / "Kết nối";
    "http.request" "timeout": "Wait at most (seconds)" / "Chờ tối đa (giây)", "30" / "30";
    "http.request" "projection": "How the answer becomes rows" / "Cách câu trả lời thành hàng";
    "data.map_columns" "table": "Table" / "Bảng";
    "data.map_columns" "mapping": "New column names" / "Tên cột mới";
    "data.lookup" "table": "Table" / "Bảng";
    "data.lookup" "key": "Look for" / "Giá trị cần tìm";
    "data.parse_json" "text": "JSON text" / "Văn bản JSON", "{\"id\": 42}" / "{\"id\": 42}";
    "data.extract_json" "value": "JSON data" / "Dữ liệu JSON", "{\"id\": 42}" / "{\"id\": 42}";
    "data.extract_json" "path": "Where the value is" / "Vị trí của giá trị", "/customer/name" / "/customer/name";
    "clipboard.write" "text": "Text" / "Văn bản", "Done" / "Đã xong";
};

/// A step with one result calls it that. Only these have several.
#[rustfmt::skip]
const RESULTS: &[Words] = words! {
    "file.write_text" "file": "Saved file path" / "Đường dẫn tệp đã lưu";
    "date.components" "year": "Year" / "Năm";
    "date.components" "month": "Month" / "Tháng";
    "date.components" "day": "Day" / "Ngày";
};

pub(crate) const RESULT: Msg = Msg::Source("Result", "Kết quả");

/// Names that say what the action does. Search still finds the names of the
/// catalog.
#[rustfmt::skip]
const TITLES: &[(&str, Msg)] = &[
    ("queue.raise_business", Msg::Source("Stop with your own error", "Dừng với lỗi tự đặt")),
    ("system.environment", Msg::Source("Read a Windows variable", "Đọc biến của Windows")),
    ("system.confirm", Msg::Source("Ask yes or no", "Hỏi có hoặc không")),
    ("system.request_input", Msg::Source("Ask for values", "Hỏi người dùng giá trị")),
    ("system.wait", Msg::Source("Wait", "Chờ")),
    ("system.session", Msg::Source("Check Windows session", "Kiểm tra phiên Windows")),
    ("browser.navigate", Msg::Source("Open a web page", "Mở trang web")),
    ("browser.wait", Msg::Source("Wait for the page", "Chờ trang web")),
    ("browser.get_text", Msg::Source("Read text from the page", "Đọc chữ từ trang web")),
    ("browser.extract_table", Msg::Source("Read a table on a page", "Đọc bảng trên trang web")),
    ("excel.create", Msg::Source("New Excel workbook", "Tạo sổ Excel")),
    ("text.sanitize_filename", Msg::Source("Make a valid file name", "Tạo tên tệp hợp lệ")),
    ("text.trim", Msg::Source("Trim text", "Cắt khoảng trắng")),
    ("text.regex", Msg::Source("Find text by a pattern", "Tìm văn bản theo mẫu")),
    ("text.case", Msg::Source("Upper or lower case", "Chữ hoa, chữ thường")),
    ("text.length", Msg::Source("Count characters", "Đếm ký tự")),
    ("text.join", Msg::Source("Join a list into text", "Nối danh sách thành chữ")),
    ("text.substring", Msg::Source("Take part of a text", "Lấy một phần văn bản")),
    ("text.index_of", Msg::Source("Find where a text stands", "Tìm vị trí của văn bản")),
    ("text.pad", Msg::Source("Fill text to a length", "Thêm ký tự cho đủ độ dài")),
    ("text.count", Msg::Source("Count a text in a text", "Đếm số lần xuất hiện")),
    ("date.add", Msg::Source("Add days to a date", "Cộng ngày")),
    ("date.boundary", Msg::Source("Start or end of month", "Đầu hoặc cuối tháng")),
    ("date.parse", Msg::Source("Turn text into a date", "Đổi văn bản thành ngày")),
    ("date.format", Msg::Source("Turn a date into text", "Đổi ngày thành văn bản")),
    ("date.difference", Msg::Source("Days between two dates", "Số ngày giữa hai ngày")),
    ("date.weekday", Msg::Source("Day of the week, 1 to 7", "Thứ trong tuần, 1 đến 7")),
    ("date.components", Msg::Source("Split a date into parts", "Tách ngày, tháng, năm")),
    ("boolean.and", Msg::Source("Are both true?", "Cả hai đều đúng?")),
    ("boolean.or", Msg::Source("Is one of them true?", "Có điều nào đúng?")),
    ("boolean.not", Msg::Source("Turn yes into no", "Đảo có thành không")),
    ("number.add", Msg::Source("Add numbers", "Cộng hai số")),
    ("number.subtract", Msg::Source("Subtract numbers", "Trừ hai số")),
    ("number.multiply", Msg::Source("Multiply numbers", "Nhân hai số")),
    ("number.divide", Msg::Source("Divide, no decimals", "Chia lấy phần nguyên")),
    ("number.remainder", Msg::Source("Remainder of a division", "Phần dư của phép chia")),
    ("number.compare", Msg::Source("Compare numbers", "So sánh hai số")),
    ("number.abs", Msg::Source("Drop the minus sign", "Bỏ dấu âm")),
    ("number.negate", Msg::Source("Turn plus into minus", "Đổi dấu số")),
    ("number.min", Msg::Source("Smaller of two numbers", "Số nhỏ hơn trong hai số")),
    ("number.max", Msg::Source("Larger of two numbers", "Số lớn hơn trong hai số")),
    ("number.clamp", Msg::Source("Limit a number", "Giới hạn một số")),
    ("list.length", Msg::Source("Count items of a list", "Đếm mục của danh sách")),
    ("list.get", Msg::Source("Take an item of a list", "Lấy một mục danh sách")),
    ("list.contains", Msg::Source("Is a text in the list?", "Danh sách có văn bản này?")),
    ("list.slice", Msg::Source("Take part of a list", "Lấy một phần danh sách")),
    ("list.reverse", Msg::Source("Turn a list around", "Đảo ngược danh sách")),
    ("var.set", Msg::Source("Set a value", "Đặt giá trị")),
    ("data.map_columns", Msg::Source("Change columns", "Đổi các cột")),
    ("data.lookup", Msg::Source("Find a row in a table", "Tìm một hàng trong bảng")),
    ("data.parse_json", Msg::Source("Read JSON text", "Đọc văn bản JSON")),
    ("data.extract_json", Msg::Source("Get a JSON value", "Lấy giá trị JSON")),
];

fn find(id: &str, field: &Field) -> Option<&'static Words> {
    let table = match field.role {
        Role::Output => RESULTS,
        _ => INPUTS,
    };
    { table.iter() }.find(|words| (words.id, words.key) == (id, field.key))
}

pub(crate) fn label(id: &str, field: &Field) -> Option<Msg> {
    match find(id, field) {
        Some(words) => Some(words.label),
        None if field.role == Role::Output => Some(RESULT),
        None => None,
    }
}

/// Shown in the empty field. Never the label again.
pub fn example(id: &str, field: &Field) -> Example {
    find(id, field)?.example
}

pub(crate) fn title(id: &str) -> Option<Msg> {
    { TITLES.iter() }
        .find(|(known, _)| *known == id)
        .map(|(_, title)| *title)
}

/// Former Studio-specific titles, still used in searches.
pub(super) fn previous_title(id: &str, version: u32) -> Option<Msg> {
    Some(match (id, version) {
        ("var.set", 2) => Msg::Source(
            "Set data item · Text, Boolean or Integer",
            "Đặt mục dữ liệu · Text, Boolean hoặc Integer",
        ),
        ("data.extract_json", 2) => Msg::Source(
            "Extract JSON · JSON Pointer",
            "Trích xuất JSON · Con trỏ JSON",
        ),
        _ => return None,
    })
}
