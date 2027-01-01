//! Reviewed effects keyed by the exact saved action identity.
use super::ImportSubflowError;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportEffect {
    ReadFiles,
    WriteFiles,
    DeleteFiles,
    CallWebServers,
    UseBrowser,
    RunPython,
    RunJavaScript,
    ControlExcel,
    ControlDesktop,
    StartProgram,
    StopProgram,
    InspectProgram,
    CaptureScreen,
    ReadClipboard,
    WriteClipboard,
    ReadQueue,
    WriteQueue,
    InspectSystem,
    PromptUser,
    NotifyUser,
    StopWorkflow,
}

pub(super) fn effects(
    id: &str,
    version: u32,
) -> Result<&'static [ImportEffect], ImportSubflowError> {
    use ImportEffect::*;

    Ok(match (id, version) {
        ("boolean.and", 1)
        | ("boolean.not", 1)
        | ("boolean.or", 1)
        | ("data.deduplicate", 1)
        | ("data.extract_json", 1 | 2)
        | ("data.filter", 1 | 2)
        | ("data.group", 1 | 2)
        | ("data.join", 1 | 2 | 3)
        | ("data.lookup", 1 | 2)
        | ("data.map_columns", 1 | 2)
        | ("data.parse_json", 1)
        | ("data.sort", 1 | 2)
        | ("data.validate", 1)
        | ("date.add", 1)
        | ("date.boundary", 1)
        | ("date.compare", 1)
        | ("date.components", 1)
        | ("date.difference", 1)
        | ("date.format", 1)
        | ("date.now", 1 | 2)
        | ("date.parse", 1)
        | ("date.weekday", 1)
        | ("list.contains", 1)
        | ("list.get", 1)
        | ("list.length", 1)
        | ("list.reverse", 1)
        | ("list.slice", 1)
        | ("number.abs", 1)
        | ("number.add", 1)
        | ("number.clamp", 1)
        | ("number.compare", 1)
        | ("number.divide", 1)
        | ("number.max", 1)
        | ("number.min", 1)
        | ("number.multiply", 1)
        | ("number.negate", 1)
        | ("number.remainder", 1)
        | ("number.subtract", 1)
        | ("queue.raise_business", 1)
        | ("system.log", 1)
        | ("system.wait", 1 | 2)
        | ("text.case", 1)
        | ("text.compare", 1)
        | ("text.count", 1)
        | ("text.format", 1 | 2)
        | ("text.index_of", 1)
        | ("text.join", 1)
        | ("text.length", 1)
        | ("text.pad", 1)
        | ("text.regex", 1)
        | ("text.repeat", 1)
        | ("text.replace", 1)
        | ("text.sanitize_filename", 1)
        | ("text.split", 1)
        | ("text.substring", 1)
        | ("text.trim", 1)
        | ("var.set", 1 | 2 | 3) => &[],
        ("browser.assert", 1)
        | ("browser.back", 1)
        | ("browser.check", 1)
        | ("browser.clear", 1)
        | ("browser.click", 1)
        | ("browser.close", 1)
        | ("browser.close_tab", 1)
        | ("browser.dialog", 1)
        | ("browser.double_click", 1)
        | ("browser.exists", 1)
        | ("browser.extract_table", 1)
        | ("browser.fill", 1)
        | ("browser.forward", 1)
        | ("browser.frame", 1)
        | ("browser.get_attribute", 1)
        | ("browser.get_text", 1)
        | ("browser.get_value", 1)
        | ("browser.hover", 1)
        | ("browser.is_enabled", 1)
        | ("browser.is_visible", 1)
        | ("browser.launch", 1)
        | ("browser.main_frame", 1)
        | ("browser.new_tab", 1)
        | ("browser.press", 1)
        | ("browser.reload", 1)
        | ("browser.select", 1)
        | ("browser.switch_tab", 1)
        | ("browser.wait", 1)
        | ("browser.wait_url", 1) => &[UseBrowser],
        ("browser.download", 1) => &[UseBrowser, WriteFiles],
        ("browser.evaluate_js", 1) => &[UseBrowser, RunJavaScript],
        ("browser.navigate", 1) => &[UseBrowser, CallWebServers],
        ("browser.screenshot", 1) => &[UseBrowser, CaptureScreen],
        ("browser.upload", 1) => &[UseBrowser, ReadFiles],
        ("clipboard.read", 1) => &[ReadClipboard],
        ("clipboard.write", 1) => &[WriteClipboard],
        ("csv.read", 1)
        | ("excel.read_file", 1)
        | ("file.checksum", 1)
        | ("file.exists", 1)
        | ("file.info", 1)
        | ("file.list", 1)
        | ("file.read_text", 1) => &[ReadFiles],
        ("csv.write", 1)
        | ("excel.create_file", 1)
        | ("file.mkdir", 1)
        | ("file.write_text", 1) => &[WriteFiles],
        ("desktop.activate", 1)
        | ("desktop.click", 1)
        | ("desktop.close", 1)
        | ("desktop.find", 1)
        | ("desktop.find_window", 1)
        | ("desktop.get_text", 1)
        | ("desktop.select", 1)
        | ("desktop.set_text", 1)
        | ("desktop.wait", 1)
        | ("input.click", 1)
        | ("input.drag", 1)
        | ("input.move", 1)
        | ("input.press", 1)
        | ("input.scroll", 1)
        | ("input.type_text", 1)
        | ("window.move_resize", 1)
        | ("window.state", 1)
        | ("word.close", 1)
        | ("word.fill", 1) => &[ControlDesktop],
        ("desktop.launch", 1) => &[StartProgram],
        ("excel.add_sheet", 1)
        | ("excel.calculate", 1)
        | ("excel.close", 1)
        | ("excel.copy_sheet", 1)
        | ("excel.create", 1)
        | ("excel.find_last_row", 1)
        | ("excel.list_sheets", 1)
        | ("excel.read_cell", 1 | 2)
        | ("excel.read_range", 1)
        | ("excel.set_format", 1)
        | ("excel.set_formula", 1)
        | ("excel.set_print_area", 1 | 2)
        | ("excel.write_cell", 1 | 2)
        | ("excel.write_range", 1) => &[ControlExcel],
        ("excel.export_pdf", 1) | ("excel.save", 1) => &[ControlExcel, WriteFiles],
        ("excel.open", 1) => &[ControlExcel, ReadFiles],
        ("file.copy", 1)
        | ("file.unzip", 1)
        | ("file.zip", 1)
        | ("pdf.extract_pages", 1)
        | ("pdf.merge", 1)
        | ("pdf.split", 1) => &[ReadFiles, WriteFiles],
        ("file.delete", 1) => &[DeleteFiles],
        ("file.move", 1) => &[ReadFiles, WriteFiles, DeleteFiles],
        ("file.rename", 1 | 2) => &[WriteFiles, DeleteFiles],
        ("http.download", 1) => &[CallWebServers, WriteFiles],
        ("http.request", 1 | 2 | 3) => &[CallWebServers],
        ("image.capture_region", 1)
        | ("image.capture_window", 1)
        | ("image.exists", 1)
        | ("image.find", 1)
        | ("image.find_all", 1)
        | ("image.pixel", 1)
        | ("image.wait", 1)
        | ("image.wait_disappear", 1) => &[CaptureScreen],
        ("image.click", 1)
        | ("image.double_click", 1)
        | ("image.drag", 1)
        | ("image.hover", 1)
        | ("image.right_click", 1) => &[CaptureScreen, ControlDesktop],
        ("process.close", 1) => &[StopProgram],
        ("process.status", 1) | ("process.wait", 1) => &[InspectProgram],
        ("queue.enqueue", 1) | ("queue.enqueue_many", 1) => &[WriteQueue],
        ("queue.get_item", 1) | ("queue.list_items", 1) => &[ReadQueue],
        ("script.javascript", 1 | 2) => &[RunJavaScript],
        ("script.python", 1 | 2) => &[RunPython],
        ("system.choose_file", 1)
        | ("system.choose_folder", 1)
        | ("system.confirm", 1 | 2)
        | ("system.request_input", 1 | 2) => &[PromptUser],
        ("system.environment", 1) | ("system.session", 1) => &[InspectSystem],
        ("system.notify", 1) => &[NotifyUser],
        ("word.export_pdf", 1) | ("word.save", 1) => &[ControlDesktop, WriteFiles],
        ("word.open", 1) => &[ControlDesktop, ReadFiles],
        _ => return Err(ImportSubflowError::UnclassifiedAction),
    })
}
