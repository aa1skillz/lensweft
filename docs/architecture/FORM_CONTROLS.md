# Studio input controls (PROPOSED)

This is a design and test inventory, not a list of supported actions. It covers
all 403 inputs in the generated catalog, including both versions of Wait.
The Studio test compares every row with the actual projection. Additional
profiles returned by exact version lookup are checked separately. Outputs
retain their destination pickers. No control supplies a missing required
binding or changes existing workflow bytes.

## Literal choices and exceptions

The catalog's `form_input_choices` includes the original known sets. The
following additions are scoped to an exact version. The sources are under
`crates/lensweft-runtime/src` and `crates/lensweft-editor/src`.

| Input | Admitted literal values | Admission |
|---|---|---|
| date.add@1 unit | day | portable_date/runtime_v1/add.rs 68 |
| date.parse@1 and date.format@1 format | yyyy-MM-dd, dd/MM/yyyy, MM/dd/yyyy | portable_date/runtime_v1/parse_format.rs 9–19, 101, 218, 294 |
| csv.read@1 delimiter | comma, semicolon, tab, vertical bar (single characters) | runtime_v1/reads.rs 370–372 and csv/mod.rs 29–46 |
| csv.read@1 and file.read_text@1 encoding | utf-8, utf-16, windows-1252, windows-1258 | runtime_v1/reads.rs 369, 385 and file_encoding.rs 26–46 |
| data.deduplicate@1 policy | keep_first | workflow/deduplicate_binding.rs 16, 171 |
| data.join@1 mode and cardinality | inner and one_to_one respectively | workflow/group_join/join.rs 13–14, 51–54 |
| csv.write, file.unzip, file.copy, file.move, excel.create_file, pdf.extract_pages, pdf.split, file.zip and pdf.merge, all @1 collision | fail (editor only) | action.rs 719, 823, 1012, 1105, 1648, 1742 |
| file.rename@2 collision | fail (editor only, never inherited by v1) | action.rs 1434–1439, 1537 |

- **Fixed** hides one possible literal. Keep the existing profile's rules for
  required values, omission and explicit acknowledgement. **Omitted** covers
  the blank-only date options (parse_format.rs 176–186), unsupported CSV
  read schema (reads.rs 373) and unapproved write delimiter (action.rs 716).
- **Unavailable** marks an unconfirmed enum or missing vocabulary. Do not
  infer a button, method, paper size, policy, state, decision, status or
  timezone from a different profile. In particular HTTP GET and Excel paper
  choices belong to later versions.
- **Segments** uses two to four short labels. **Search** includes the longer
  encoding names. **Comparison** uses six symbols with spoken labels. Text
  comparison includes substring operations and uses Search.
- **EarlierResult** covers variable-only inputs, tables, sessions and targets.
  **Reference** selects an existing identity, **Credential** uses the allowed
  resource or variable and **Script** selects a script reference. Neither a
  secret nor script source belongs in a reference. Every picker is limited to
  bindings already allowed by its authoring profile.
- **Rows** edits structured values, including table settings. **Code** keeps
  syntax visible. **TypedValue** dispatches on the approved concrete type.
  Date format v1 admits only a Date literal for its Any input
  (parse_format.rs 280–284). **SheetLocation** pairs sheet, column, cell or
  range selection with the existing address grammar.
- **Number** shows a unit where meaningful, including days for Date Add.
  **Duration** keeps the original precision. No Time or DateTime input is
  present in this snapshot. Text is reserved for open values.

## Directed inputs by control

| Control | Action | Key | Role | Type |
|---|---|---|---|---|
| Code | `data.extract_json@1` | `path` | Input | Text |
| Code | `data.parse_json@1` | `text` | Input | Text |
| Code | `excel.set_formula@1` | `formula` | Input | Text |
| Code | `http.request@1` | `body` | Input | JSON |
| Code | `text.format@1` | `template` | Input | Text |
| Code | `text.regex@1` | `pattern` | Input | Text |
| Comparison | `date.compare@1` | `operator` | Input | Text |
| Comparison | `number.compare@1` | `operator` | Input | Text |
| Credential | `http.download@1` | `credential` | CredentialInput | CredentialRef |
| Credential | `http.request@1` | `credential` | CredentialInput | CredentialRef |
| Date | `date.add@1` | `value` | Input | Date |
| Date | `date.boundary@1` | `value` | Input | Date |
| Date | `date.compare@1` | `left` | Input | Date |
| Date | `date.compare@1` | `right` | Input | Date |
| Date | `date.components@1` | `value` | Input | Date |
| Date | `date.difference@1` | `left` | Input | Date |
| Date | `date.difference@1` | `right` | Input | Date |
| Date | `date.format@1` | `value` | Input | Any |
| Date | `date.weekday@1` | `value` | Input | Date |
| Duration | `browser.wait@1` | `stable_ms` | Input | Duration |
| Duration | `browser.wait@1` | `timeout` | Input | Duration |
| Duration | `browser.wait_url@1` | `timeout` | Input | Duration |
| Duration | `desktop.wait@1` | `stable_ms` | Input | Duration |
| Duration | `desktop.wait@1` | `timeout` | Input | Duration |
| Duration | `image.find@1` | `timeout` | Input | Duration |
| Duration | `image.wait@1` | `timeout` | Input | Duration |
| Duration | `image.wait_disappear@1` | `timeout` | Input | Duration |
| Duration | `process.wait@1` | `timeout` | Input | Duration |
| Duration | `system.confirm@1` | `timeout` | Input | Duration |
| Duration | `system.request_input@1` | `timeout` | Input | Duration |
| Duration | `system.wait@1` | `duration` | Input | Duration |
| Duration | `system.wait@2` | `duration` | Input | Duration |
| EarlierResult | `browser.assert@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.assert@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.back@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.check@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.check@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.clear@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.clear@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.click@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.click@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.close@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.close_tab@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.dialog@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.double_click@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.double_click@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.download@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.download@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.evaluate_js@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.exists@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.exists@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.extract_table@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.extract_table@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.fill@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.fill@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.forward@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.frame@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.frame@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.get_attribute@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.get_attribute@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.get_text@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.get_text@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.get_value@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.get_value@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.hover@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.hover@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.is_enabled@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.is_enabled@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.is_visible@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.is_visible@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.main_frame@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.navigate@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.new_tab@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.press@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.press@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.reload@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.screenshot@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.select@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.select@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.switch_tab@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.upload@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.upload@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.wait@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `browser.wait@1` | `target` | Input | TargetRef |
| EarlierResult | `browser.wait_url@1` | `session` | VariableInput | BrowserSession |
| EarlierResult | `csv.write@1` | `table` | Input | DataTable |
| EarlierResult | `data.deduplicate@1` | `table` | Input | DataTable |
| EarlierResult | `data.filter@1` | `table` | Input | DataTable |
| EarlierResult | `data.group@1` | `table` | Input | DataTable |
| EarlierResult | `data.join@1` | `left` | Input | DataTable |
| EarlierResult | `data.join@1` | `right` | Input | DataTable |
| EarlierResult | `data.lookup@1` | `table` | Input | DataTable |
| EarlierResult | `data.map_columns@1` | `table` | Input | DataTable |
| EarlierResult | `data.sort@1` | `table` | Input | DataTable |
| EarlierResult | `data.validate@1` | `table` | Input | DataTable |
| EarlierResult | `desktop.activate@1` | `window` | VariableInput | WindowSession |
| EarlierResult | `desktop.click@1` | `target` | Input | TargetRef |
| EarlierResult | `desktop.close@1` | `window` | VariableInput | WindowSession |
| EarlierResult | `desktop.find@1` | `target` | Input | TargetRef |
| EarlierResult | `desktop.find_window@1` | `target` | Input | TargetRef |
| EarlierResult | `desktop.get_text@1` | `target` | Input | TargetRef |
| EarlierResult | `desktop.select@1` | `target` | Input | TargetRef |
| EarlierResult | `desktop.set_text@1` | `target` | Input | TargetRef |
| EarlierResult | `desktop.wait@1` | `target` | Input | TargetRef |
| EarlierResult | `excel.add_sheet@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.calculate@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.close@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.copy_sheet@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.create_file@1` | `table` | Input | DataTable |
| EarlierResult | `excel.export_pdf@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.find_last_row@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.list_sheets@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.read_cell@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.read_range@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.save@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.set_format@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.set_formula@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.set_print_area@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.write_cell@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.write_range@1` | `session` | VariableInput | ExcelSession |
| EarlierResult | `excel.write_range@1` | `table` | Input | DataTable |
| EarlierResult | `image.capture_region@1` | `target` | Input | TargetRef |
| EarlierResult | `image.capture_window@1` | `window` | VariableInput | WindowSession |
| EarlierResult | `image.click@1` | `target` | Input | TargetRef |
| EarlierResult | `image.double_click@1` | `target` | Input | TargetRef |
| EarlierResult | `image.drag@1` | `destination` | Input | TargetRef |
| EarlierResult | `image.drag@1` | `source` | Input | TargetRef |
| EarlierResult | `image.exists@1` | `target` | Input | TargetRef |
| EarlierResult | `image.find@1` | `target` | Input | TargetRef |
| EarlierResult | `image.find_all@1` | `target` | Input | TargetRef |
| EarlierResult | `image.hover@1` | `target` | Input | TargetRef |
| EarlierResult | `image.pixel@1` | `window` | VariableInput | WindowSession |
| EarlierResult | `image.right_click@1` | `target` | Input | TargetRef |
| EarlierResult | `image.wait@1` | `target` | Input | TargetRef |
| EarlierResult | `image.wait_disappear@1` | `target` | Input | TargetRef |
| EarlierResult | `input.click@1` | `window` | VariableInput | WindowSession |
| EarlierResult | `input.drag@1` | `window` | VariableInput | WindowSession |
| EarlierResult | `input.move@1` | `window` | VariableInput | WindowSession |
| EarlierResult | `input.press@1` | `window` | VariableInput | WindowSession |
| EarlierResult | `input.scroll@1` | `window` | VariableInput | WindowSession |
| EarlierResult | `input.type_text@1` | `window` | VariableInput | WindowSession |
| EarlierResult | `list.contains@1` | `parts` | VariableInput | List |
| EarlierResult | `list.get@1` | `parts` | VariableInput | List |
| EarlierResult | `list.length@1` | `parts` | VariableInput | List |
| EarlierResult | `list.reverse@1` | `parts` | VariableInput | List |
| EarlierResult | `list.slice@1` | `parts` | VariableInput | List |
| EarlierResult | `process.close@1` | `process` | VariableInput | ProcessSession |
| EarlierResult | `process.status@1` | `process` | VariableInput | ProcessSession |
| EarlierResult | `process.wait@1` | `process` | VariableInput | ProcessSession |
| EarlierResult | `text.join@1` | `parts` | VariableInput | List |
| EarlierResult | `window.move_resize@1` | `window` | VariableInput | WindowSession |
| EarlierResult | `window.state@1` | `window` | VariableInput | WindowSession |
| EarlierResult | `word.close@1` | `session` | VariableInput | WordSession |
| EarlierResult | `word.export_pdf@1` | `session` | VariableInput | WordSession |
| EarlierResult | `word.fill@1` | `session` | VariableInput | WordSession |
| EarlierResult | `word.save@1` | `session` | VariableInput | WordSession |
| File | `browser.download@1` | `destination` | Input | FilePath |
| File | `browser.upload@1` | `file` | Input | FilePath |
| File | `csv.read@1` | `path` | Input | FilePath |
| File | `csv.write@1` | `path` | Input | FilePath |
| File | `desktop.launch@1` | `executable` | Input | FilePath |
| File | `excel.create_file@1` | `path` | Input | FilePath |
| File | `excel.export_pdf@1` | `path` | Input | FilePath |
| File | `excel.open@1` | `path` | Input | FilePath |
| File | `excel.read_file@1` | `path` | Input | FilePath |
| File | `excel.save@1` | `path` | Input | FilePath |
| File | `file.checksum@1` | `path` | Input | FilePath |
| File | `file.copy@1` | `destination` | Input | FilePath |
| File | `file.copy@1` | `source` | Input | FilePath |
| File | `file.delete@1` | `path` | Input | FilePath |
| File | `file.exists@1` | `path` | Input | FilePath |
| File | `file.info@1` | `path` | Input | FilePath |
| File | `file.move@1` | `destination` | Input | FilePath |
| File | `file.move@1` | `source` | Input | FilePath |
| File | `file.read_text@1` | `path` | Input | FilePath |
| File | `file.rename@1` | `source` | Input | FilePath |
| File | `file.unzip@1` | `source` | Input | FilePath |
| File | `file.write_text@1` | `path` | Input | FilePath |
| File | `file.zip@1` | `destination` | Input | FilePath |
| File | `http.download@1` | `path` | Input | FilePath |
| File | `pdf.extract_pages@1` | `destination` | Input | FilePath |
| File | `pdf.extract_pages@1` | `path` | Input | FilePath |
| File | `pdf.merge@1` | `path` | Input | FilePath |
| File | `pdf.split@1` | `path` | Input | FilePath |
| File | `word.export_pdf@1` | `path` | Input | FilePath |
| File | `word.open@1` | `path` | Input | FilePath |
| File | `word.save@1` | `path` | Input | FilePath |
| Fixed | `csv.write@1` | `collision` | Input | Text |
| Fixed | `data.deduplicate@1` | `policy` | Input | Text |
| Fixed | `data.join@1` | `cardinality` | Input | Text |
| Fixed | `data.join@1` | `mode` | Input | Text |
| Fixed | `date.add@1` | `unit` | Input | Text |
| Fixed | `excel.create_file@1` | `collision` | Input | Text |
| Fixed | `file.copy@1` | `collision` | Input | Text |
| Fixed | `file.move@1` | `collision` | Input | Text |
| Fixed | `file.unzip@1` | `collision` | Input | Text |
| Fixed | `file.write_text@1` | `collision` | Input | Text |
| Fixed | `file.write_text@1` | `encoding` | Input | Text |
| Fixed | `file.zip@1` | `collision` | Input | Text |
| Fixed | `pdf.extract_pages@1` | `collision` | Input | Text |
| Fixed | `pdf.merge@1` | `collision` | Input | Text |
| Fixed | `pdf.split@1` | `collision` | Input | Text |
| Fixed | `text.length@1` | `unit` | Input | Text |
| Folder | `file.list@1` | `folder` | Input | FolderPath |
| Folder | `file.mkdir@1` | `folder` | Input | FolderPath |
| Folder | `file.unzip@1` | `destination` | Input | FolderPath |
| Folder | `pdf.split@1` | `folder` | Input | FolderPath |
| Key | `browser.press@1` | `key` | Input | Text |
| Number | `date.add@1` | `amount` | Input | Integer |
| Number | `image.click@1` | `count` | Input | Integer |
| Number | `image.find_all@1` | `limit` | Input | Integer |
| Number | `input.click@1` | `count` | Input | Integer |
| Number | `input.scroll@1` | `delta` | Input | Integer |
| Number | `list.get@1` | `index` | Input | Integer |
| Number | `list.slice@1` | `count` | Input | Integer |
| Number | `list.slice@1` | `start` | Input | Integer |
| Number | `number.abs@1` | `value` | Input | Integer |
| Number | `number.add@1` | `left` | Input | Integer |
| Number | `number.add@1` | `right` | Input | Integer |
| Number | `number.clamp@1` | `max` | Input | Integer |
| Number | `number.clamp@1` | `min` | Input | Integer |
| Number | `number.clamp@1` | `value` | Input | Integer |
| Number | `number.compare@1` | `left` | Input | Integer |
| Number | `number.compare@1` | `right` | Input | Integer |
| Number | `number.divide@1` | `left` | Input | Integer |
| Number | `number.divide@1` | `right` | Input | Integer |
| Number | `number.max@1` | `left` | Input | Integer |
| Number | `number.max@1` | `right` | Input | Integer |
| Number | `number.min@1` | `left` | Input | Integer |
| Number | `number.min@1` | `right` | Input | Integer |
| Number | `number.multiply@1` | `left` | Input | Integer |
| Number | `number.multiply@1` | `right` | Input | Integer |
| Number | `number.negate@1` | `value` | Input | Integer |
| Number | `number.remainder@1` | `left` | Input | Integer |
| Number | `number.remainder@1` | `right` | Input | Integer |
| Number | `number.subtract@1` | `left` | Input | Integer |
| Number | `number.subtract@1` | `right` | Input | Integer |
| Number | `queue.enqueue@1` | `priority` | Input | Integer |
| Number | `queue.list_items@1` | `limit` | Input | Integer |
| Number | `text.pad@1` | `width` | Input | Integer |
| Number | `text.repeat@1` | `count` | Input | Integer |
| Number | `text.substring@1` | `count` | Input | Integer |
| Number | `text.substring@1` | `start` | Input | Integer |
| Omitted | `csv.read@1` | `schema` | Input | JSON |
| Omitted | `csv.write@1` | `delimiter` | Input | Text |
| Omitted | `date.format@1` | `locale` | Input | Text |
| Omitted | `date.parse@1` | `timezone` | Input | Text |
| Reference | `browser.close_tab@1` | `tab` | Input | Text |
| Reference | `browser.launch@1` | `profile` | Input | Text |
| Reference | `browser.switch_tab@1` | `tab` | Input | Text |
| Reference | `queue.enqueue@1` | `queue_id` | Input | Text |
| Reference | `queue.enqueue_many@1` | `queue_id` | Input | Text |
| Reference | `queue.get_item@1` | `item_id` | Input | Text |
| Reference | `queue.get_item@1` | `queue_id` | Input | Text |
| Reference | `queue.list_items@1` | `cursor` | Input | Text |
| Reference | `queue.list_items@1` | `queue_id` | Input | Text |
| Rows | `browser.assert@1` | `expected` | Input | Record |
| Rows | `browser.evaluate_js@1` | `inputs` | Input | Record |
| Rows | `data.deduplicate@1` | `keys` | Input | List |
| Rows | `data.extract_json@1` | `value` | Input | JSON |
| Rows | `data.filter@1` | `condition` | Input | JSON |
| Rows | `data.group@1` | `aggregations` | Input | JSON |
| Rows | `data.group@1` | `keys` | Input | List |
| Rows | `data.join@1` | `keys` | Input | List |
| Rows | `data.lookup@1` | `key` | Input | Record |
| Rows | `data.map_columns@1` | `mapping` | Input | Record |
| Rows | `data.sort@1` | `columns` | Input | List |
| Rows | `data.validate@1` | `schema` | Input | JSON |
| Rows | `desktop.launch@1` | `args` | Input | List |
| Rows | `file.zip@1` | `files` | Input | List |
| Rows | `http.request@1` | `headers` | Input | Record |
| Rows | `image.pixel@1` | `point` | Input | Record |
| Rows | `input.click@1` | `point` | Input | Record |
| Rows | `input.drag@1` | `from` | Input | Record |
| Rows | `input.drag@1` | `to` | Input | Record |
| Rows | `input.move@1` | `point` | Input | Record |
| Rows | `input.press@1` | `keys` | Input | List |
| Rows | `pdf.extract_pages@1` | `pages` | Input | List |
| Rows | `pdf.merge@1` | `files` | Input | List |
| Rows | `pdf.split@1` | `pages` | Input | List |
| Rows | `queue.enqueue@1` | `payload` | Input | Record |
| Rows | `queue.enqueue_many@1` | `items` | Input | List |
| Rows | `script.javascript@1` | `inputs` | Input | Record |
| Rows | `script.python@1` | `inputs` | Input | Record |
| Rows | `system.request_input@1` | `schema` | Input | JSON |
| Rows | `text.format@1` | `values` | Input | Record |
| Rows | `window.move_resize@1` | `bounds` | Input | Record |
| Rows | `word.fill@1` | `mapping` | Input | Record |
| Script | `browser.evaluate_js@1` | `script` | Input | ScriptRef |
| Script | `script.javascript@1` | `script` | Input | ScriptRef |
| Script | `script.python@1` | `script` | Input | ScriptRef |
| Search | `browser.wait@1` | `condition` | Input | Text |
| Search | `csv.read@1` | `encoding` | Input | Text |
| Search | `desktop.wait@1` | `condition` | Input | Text |
| Search | `file.read_text@1` | `encoding` | Input | Text |
| Search | `text.compare@1` | `operator` | Input | Text |
| Segments | `csv.read@1` | `delimiter` | Input | Text |
| Segments | `date.boundary@1` | `which` | Input | Text |
| Segments | `date.format@1` | `format` | Input | Text |
| Segments | `date.parse@1` | `format` | Input | Text |
| Segments | `text.case@1` | `mode` | Input | Text |
| Segments | `text.pad@1` | `side` | Input | Text |
| SheetLocation | `excel.copy_sheet@1` | `sheet` | Input | Text |
| SheetLocation | `excel.export_pdf@1` | `sheet` | Input | Text |
| SheetLocation | `excel.find_last_row@1` | `column` | Input | Text |
| SheetLocation | `excel.find_last_row@1` | `sheet` | Input | Text |
| SheetLocation | `excel.read_cell@1` | `cell` | Input | Text |
| SheetLocation | `excel.read_cell@1` | `sheet` | Input | Text |
| SheetLocation | `excel.read_file@1` | `range` | Input | Text |
| SheetLocation | `excel.read_file@1` | `sheet` | Input | Text |
| SheetLocation | `excel.read_range@1` | `range` | Input | Text |
| SheetLocation | `excel.read_range@1` | `sheet` | Input | Text |
| SheetLocation | `excel.set_format@1` | `range` | Input | Text |
| SheetLocation | `excel.set_format@1` | `sheet` | Input | Text |
| SheetLocation | `excel.set_formula@1` | `cell` | Input | Text |
| SheetLocation | `excel.set_formula@1` | `sheet` | Input | Text |
| SheetLocation | `excel.set_print_area@1` | `range` | Input | Text |
| SheetLocation | `excel.set_print_area@1` | `sheet` | Input | Text |
| SheetLocation | `excel.write_cell@1` | `cell` | Input | Text |
| SheetLocation | `excel.write_cell@1` | `sheet` | Input | Text |
| SheetLocation | `excel.write_range@1` | `range` | Input | Text |
| SheetLocation | `excel.write_range@1` | `sheet` | Input | Text |
| Switch | `boolean.and@1` | `left` | Input | Boolean |
| Switch | `boolean.and@1` | `right` | Input | Boolean |
| Switch | `boolean.not@1` | `value` | Input | Boolean |
| Switch | `boolean.or@1` | `left` | Input | Boolean |
| Switch | `boolean.or@1` | `right` | Input | Boolean |
| Switch | `browser.check@1` | `checked` | Input | Boolean |
| Switch | `browser.launch@1` | `headless` | Input | Boolean |
| Switch | `excel.close@1` | `save` | Input | Boolean |
| Switch | `excel.open@1` | `read_only` | Input | Boolean |
| Switch | `word.close@1` | `save` | Input | Boolean |
| Text | `browser.fill@1` | `value` | Input | Text |
| Text | `browser.get_attribute@1` | `attribute` | Input | Text |
| Text | `browser.select@1` | `value` | Input | Text |
| Text | `browser.wait@1` | `expected` | Input | Text |
| Text | `clipboard.write@1` | `text` | Input | Text |
| Text | `date.parse@1` | `text` | Input | Text |
| Text | `desktop.select@1` | `value` | Input | Text |
| Text | `desktop.set_text@1` | `text` | Input | Text |
| Text | `desktop.wait@1` | `expected` | Input | Text |
| Text | `excel.add_sheet@1` | `name` | Input | Text |
| Text | `excel.copy_sheet@1` | `new_name` | Input | Text |
| Text | `excel.create_file@1` | `sheet` | Input | Text |
| Text | `excel.set_format@1` | `format` | Input | Text |
| Text | `file.list@1` | `pattern` | Input | Text |
| Text | `file.rename@1` | `name` | Input | Text |
| Text | `file.write_text@1` | `text` | Input | Text |
| Text | `input.type_text@1` | `text` | Input | Text |
| Text | `list.contains@1` | `text` | Input | Text |
| Text | `queue.enqueue@1` | `business_key` | Input | Text |
| Text | `queue.raise_business@1` | `code` | Input | Text |
| Text | `queue.raise_business@1` | `message` | Input | Text |
| Text | `system.choose_file@1` | `filter` | Input | Text |
| Text | `system.confirm@1` | `message` | Input | Text |
| Text | `system.environment@1` | `name` | Input | Text |
| Text | `system.log@1` | `message` | Input | Text |
| Text | `system.notify@1` | `message` | Input | Text |
| Text | `system.notify@1` | `title` | Input | Text |
| Text | `text.case@1` | `text` | Input | Text |
| Text | `text.compare@1` | `left` | Input | Text |
| Text | `text.compare@1` | `right` | Input | Text |
| Text | `text.count@1` | `needle` | Input | Text |
| Text | `text.count@1` | `text` | Input | Text |
| Text | `text.index_of@1` | `needle` | Input | Text |
| Text | `text.index_of@1` | `text` | Input | Text |
| Text | `text.join@1` | `delimiter` | Input | Text |
| Text | `text.length@1` | `text` | Input | Text |
| Text | `text.pad@1` | `pad` | Input | Text |
| Text | `text.pad@1` | `text` | Input | Text |
| Text | `text.regex@1` | `text` | Input | Text |
| Text | `text.repeat@1` | `text` | Input | Text |
| Text | `text.replace@1` | `from` | Input | Text |
| Text | `text.replace@1` | `text` | Input | Text |
| Text | `text.replace@1` | `to` | Input | Text |
| Text | `text.sanitize_filename@1` | `text` | Input | Text |
| Text | `text.split@1` | `delimiter` | Input | Text |
| Text | `text.split@1` | `text` | Input | Text |
| Text | `text.substring@1` | `text` | Input | Text |
| Text | `text.trim@1` | `text` | Input | Text |
| TypedValue | `excel.write_cell@1` | `value` | Input | Any |
| TypedValue | `var.set@1` | `value` | Input | Any |
| Unavailable | `browser.dialog@1` | `decision` | Input | Text |
| Unavailable | `browser.download@1` | `collision` | Input | Text |
| Unavailable | `date.now@1` | `timezone` | Input | Text |
| Unavailable | `excel.export_pdf@1` | `collision` | Input | Text |
| Unavailable | `excel.save@1` | `collision` | Input | Text |
| Unavailable | `excel.set_print_area@1` | `paper` | Input | Text |
| Unavailable | `file.delete@1` | `policy` | Input | Text |
| Unavailable | `file.rename@1` | `collision` | Input | Text |
| Unavailable | `http.download@1` | `collision` | Input | Text |
| Unavailable | `http.request@1` | `method` | Input | Text |
| Unavailable | `image.click@1` | `button` | Input | Text |
| Unavailable | `input.click@1` | `button` | Input | Text |
| Unavailable | `queue.list_items@1` | `status` | Input | Text |
| Unavailable | `window.state@1` | `state` | Input | Text |
| Unavailable | `word.export_pdf@1` | `collision` | Input | Text |
| Unavailable | `word.save@1` | `collision` | Input | Text |
| Url | `browser.navigate@1` | `url` | Input | Text |
| Url | `browser.new_tab@1` | `url` | Input | Text |
| Url | `browser.wait_url@1` | `url` | Input | Text |
| Url | `http.download@1` | `url` | Input | Text |
| Url | `http.request@1` | `url` | Input | Text |
