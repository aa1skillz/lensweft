# Lensweft Studio development build

Download **lensweft-studio-dev-windows-x64** from the Windows Studio development build workflow, extract the ZIP, and launch `lensweft-studio.exe` in a signed-in Windows 11 x64 desktop session. The build is unsigned and portable. It uses the Windows graphics stack and embeds its artwork. Verify the executable against `SHA256SUMS` with `Get-FileHash .\lensweft-studio.exe -Algorithm SHA256`. `BUILD_COMMIT` identifies the exact source and `PE-IMPORTS.txt` lists its imported DLLs.

## Home

Studio starts on **Home**. **Recent** lists the workflows you opened last, with the time each file was edited. Choose a row to open it; **Run** on a row opens the workflow and runs it, with the same questions as always. **Start from a template** opens a new workflow that runs to its end and saves nothing. **New workflow** (**Ctrl+N**) starts empty, and **Open…** (**Ctrl+O**) opens a file. A workflow file given to the program opens at once.

- The logo at the left of the bar leads Home from the workflow and from finished results. The open workflow stays as it is, with its selection, zoom and Undo. **Esc** or the logo leads back to it. While a run goes on, stop it first.
- Opening another workflow asks about unsaved changes, as **Open** does.
- **Ctrl+K** searches the names of your workflows and the templates. **Enter** opens the result when there is only one.
- **Tab** goes from the bar to the entries at the left, to Recent and to the templates. The arrow keys move within a list.
- A file that was moved or deleted stays in the list and says so: **Find file…** gives it its new place, **Remove from list** forgets it. A file that does not open, or that can only be viewed, says that too.

## Repair a Text draft locally

1. Open [repair-text.lwflow](samples/repair-text.lwflow) with **Ctrl+O**. Press **F5**. **Check** opens at the right with two entries for `clean_label`, a step in the No branch: the text to find is empty, which stops a run, and the source text is empty, which is worth a look.
2. Choose **Open the step** at the first entry. The keyboard is in **Find**, in the right panel. Type a hyphen and press **Enter**. The entry goes away by itself. **Esc** takes back what was typed.
3. In the same panel, enter `A-07` as Source text and press **Tab**. Leave Replace with empty. A field is kept when you leave it, so there is nothing to apply. **Ctrl+Z** outside a field undoes one field at a time and keeps the earlier Find repair.

Studio requires a non-whitespace source literal or a compatible Text input. Find must contain at least one character. A space is a literal search pattern. Empty Replace with is stored explicitly. These checks apply to authoring. Existing drafts can still open for repair. **Check** never runs an action, reads a file or changes the workflow.

### Add, read and change a step in one place

Every step is filled in in the right panel. Choose an action in **Actions**, or press **A** and search: a dashed card stands where the step will go, and its form opens in the panel. Nothing is in the workflow before **Add**; **Esc** or **Cancel** leaves no trace, and one **Ctrl+Z** takes the added step back with everything it brought.

- The result of a step gets a value of its own, with a name that is ready. Type another name, or choose **Use an existing value**.
- Click a step to see the same form, filled in. A plain field is kept when you leave it. A form whose fields belong together, such as a condition or a table, shows **Cancel** and **Apply** once something is changed, and asks when you go to another step before that.
- **Enter**, a double click and **Edit step** put the keyboard in the first field. **F2** changes the name of the step.
- In a text field, **{** as the first character or **Alt+B** chooses data in place of typed text.

Mỗi bước được điền ở khung bên phải. Chọn một hành động trong **Hành động**, hoặc nhấn **A** rồi tìm: một thẻ nét đứt đứng ở chỗ bước sẽ vào, và form mở trong khung. Chưa nhấn **Thêm** thì quy trình chưa đổi gì; **Esc** hoặc **Hủy** không để lại gì. Bấm vào một bước để xem đúng form đó. Ô thường được giữ khi bạn rời ô. Form có các ô đi cùng nhau hiện **Hủy** và **Áp dụng** sau khi có thay đổi.

## Check a workflow before a run

**F5** or **Check** opens one list in the right panel. What stops a run comes first, in the order of the steps, also from a branch that would not be taken. Below it is what is only worth a look, such as an If without steps. **Open the step** selects the step and puts the keyboard at the input that has to change. The list follows the workflow by itself, the steps it names are marked, and the number on **Check** says how much there is to fix. **Run** opens the same list while a text to find is empty or a text is too long. **Esc** closes it.

**F5** hoặc **Kiểm tra** mở một danh sách ở khung bên phải. Những chỗ khiến quy trình không chạy được đứng trước, theo thứ tự các bước, kể cả trong nhánh không được chọn. Bên dưới là những chỗ nên xem lại, như một If chưa có bước nào. **Mở bước** chọn bước đó và đưa con trỏ tới đúng ô cần sửa. Danh sách tự cập nhật theo quy trình. Nhấn **Esc** để đóng.

**F10** runs a workflow step by step. Before each step the run waits, and what goes into that step stands on the line above its card: tables with three of their rows, other values as short words. **Next step** (**F10**) runs one step, **Run on** (**F5**) goes on to the end or to the next mark, and **Shift+F5** stops. **F9**, or a click on the left edge of a card, marks a step before which every run stops. Marks stay on this computer and are not part of the workflow. A value whose name says that it is a password, a token or a key shows only **Hidden**.

**F10** chạy từng bước. Trước mỗi bước, những gì đi vào bước đó hiện ngay trên đường nối. **Bước tiếp** (**F10**) chạy một bước, **Chạy tiếp** (**F5**) chạy tới hết hoặc tới dấu dừng kế tiếp. **F9** đặt hoặc bỏ dấu dừng ở bước đang chọn; dấu này chỉ nằm trên máy này.

## Declare a typed workflow input

Open **Variables** from the workflow menu or **Ctrl+K**, choose **Workflow input**, and add a named **Text** or **FilePath** declaration. A Text input can supply **Source text** in Trim. A FilePath input can supply **File path** in Check if file exists. In the binding form, use the field's variable control to choose the declaration, then choose a separate, writable output. The workflow input never appears as a destination.

Save and reopen to keep the same declaration and binding. In **Properties**, use **Data Lens** on the bound field to see the declaration and where it is used. Canceling the Variables dialog adds nothing. Undo the binding or step before undoing the declaration. Declaring an input does not ask for a value or a path, grant file access, or run the action.

## Try the sample

1. On **Home**, choose the template **Check for an attachment** and press **F5**. Nothing has to be fixed. Press **Ctrl+F5** to run it, and see which way it took in **Results**.
2. Select the If step and change True to False in **Properties**. Run again. The last message now comes from the other branch. Press **Ctrl+Z** once to undo the change.
3. Search for **Variables** with **Ctrl+K**. Name a local variable, choose **Boolean** and select **Add variable**. Add **Check if file exists** from the Actions panel, enter a made-up path and choose your variable as the output. Declarations made in the Variables dialog are separate edits.

### Thử nhanh bằng tiếng Việt

Mở Studio, chọn mẫu **Kiểm tra tệp đính kèm** ở Trang chủ rồi nhấn **F5**: không có gì cần sửa. Nhấn **Ctrl+F5** để chạy. Đổi If sang False trong **Thuộc tính** rồi chạy lại để xem nhánh còn lại.

## Preview 7 · Invoice demo and authoring

- Move through insertable actions with Up and Down in Action Library. Escape returns focus to the originating control or its panel trigger. File dialogs keep the focused field visible as you Tab through the form.
- Choose **Check if file exists** in Files & folders. Enter a path and select a writable Boolean such as **Exists** in the sample. Select an If step and activate its Boolean in Properties to change the literal. Each change has one Undo. These are authoring operations only. No path is probed, no branch is run and no loop executor is available.
- Try **Invoice reconciliation** in a separate, opt-in Studio session. This uses the same executable and the same editor command history. It never opens a workflow or user file. Close the window to discard the synthetic session.

### Try the invoice demo

From the extracted development build, run this in PowerShell.

```powershell
.\lensweft-studio.exe --invoice-demo
```

From a prepared source checkout in `studio/`, use `cargo run --locked --offline --bin lensweft-studio -- --invoice-demo`.

1. Inspect **Invoices** and **Payments** with **1** and **2**. Both embedded CSV tables have eight records. Click a heading to sort displayed text. **F6** switches English and Vietnamese. Table Copy is disabled.
2. Choose **Reconcile** or press **F5**. The B02 engine groups exact IDs and compares Decimal amounts with inclusive tolerance 0.01. **3** shows three matches. **4** shows five exceptions. The invoice total is 321.00, payments total 349.97 and net difference is −28.97. The two sides of the Lines column identify invoice and payment CSV lines, with the header on line 1.
3. Select **I04** in Exceptions. Lines **5,6 / 5** identify two invoices against one payment. The difference is 41.00. The duplicate stays in Exceptions. Select **I06** to see a missing payment or **I08** for an orphan payment.
4. Press **F2** and replace the draft with `{"note":"Check the duplicate invoice"}`. Try invalid JSON to see the validation error. **Esc** cancels. **Ctrl+Enter** applies valid JSON as literal Text on that exception's draft Log step. **Ctrl+Z** outside the editor undoes the change. Sorting and switching views do not reassign notes.

Parsing and reconciliation run on the embedded inputs only. The review workflow is a simulation. It never executes a Log action, script, payment, file write or external integration. Notes stay in memory and do not resolve an exception. No general Run or user-file CSV Test step is enabled. For the separate portable CSV grant and oracle checks see [B02](../crates/lensweft-reconciliation/README.md).

## CSV Test step proof on Linux

Ordinary Studio builds exclude **Test step with CSV** before the picker,
journal access or result delivery. Windows also excludes it in tests.
The final release checks file identity and bytes again at UI receive so a
same-byte replacement after commit or while queued cannot pass. This uses
synchronous filesystem calls. A 4 KiB limit and a deadline cannot interrupt
a stalled call. Re-enabling the command requires nonblocking delivery that
preserves validation at publication. Windows also needs trusted local
journal storage and native file acquisition tests.

Prepare the [Kit dependencies](kit/README.md). From `studio/` run
`cargo test --locked --offline --bin lensweft-studio csv_step::tests` on Linux.
The GPUI test platform opens [read-csv.lwflow](samples/read-csv.lwflow)
and simulates selection and separate snapshot, single-use and display
approvals with synthetic data. The 30-second budget starts after selection.
The read-only preview retains at most eight rows and four columns, masks
the third column of the sample and disables Copy. The tests exercise
replacement and revocation between worker commit and UI receive.

The test profile accepts only the bundled revision, with a picker-bound
`FilePath` input and one local DataTable destination. Other workflows stay
inert. The harness stores a private SQLite receipt per authorized attempt
in a temporary test directory. Only event timing and
digests persist. The source, cells and permissions are never stored there.
The journal requires a private `read-steps` directory (0700) on the root
ext or XFS filesystem. The host verifies the parent chain before creation,
refuses links, mount crossings and untrusted writers, and assumes the OS
and current account are trusted. It never repairs permissions automatically.
Missing or failed journal writes block publication. A verified receipt means
execution completed. A late Stop or file replacement can still prevent display.
There is no resume,
automatic retry, general Run command or production coordinator in this slice.

## Open and save workflows

The workflow name in the top bar opens the one menu with document commands, panels and settings. Choose **Appearance…** there to stage theme, density or language changes, then choose **Apply** or **Cancel**. Use Enter or Space to open menus, arrow keys to move and Escape to cancel. The window title is the workflow name and the product name. **Save** stands beside the workflow name while there is something to save, and **Saved** otherwise.

- **Open** (**Ctrl+O**) chooses a local `.lwflow` file. Supported drafts open in the saved Flowchart orientation. For an unsupported draft, Studio shows the filename and the reason it opened read-only.
- **Save** (**Ctrl+S**) saves to the current file. For the sample, it first opens the **Save As** dialog. **Save As** (**Ctrl+Shift+S**) creates a new file and makes it the current file. Keep the `.lwflow` suffix when naming the file.
- Before opening another workflow, starting a template or closing, Studio asks whether to **Save** the changes, go on with **Don't save**, or **Cancel**. Canceling Save As or a refused save keeps the current draft open.
- Studio asks before replacing or closing a draft with unsaved changes. Cancelling the dialog keeps the current draft. If the file changed on disk, use **Save As** with a new filename to keep your edits. When a **Save As** destination exists, Studio keeps both that file and your draft.

## Edit a draft

- Click **+** at a gap in the main way or in a Yes or No branch. In **Steps**, point between two rows, or use **Add a step** at the end of a branch. Search for **Log message** by name, alias or ID, select the result, enter a message and choose **Add**.
- The popup opens beside the place and says where the step goes, as in **After step 1, Log intake**. The canvas keeps the outline of the step. **↓** and **↑** walk the list, **Enter** takes the marked action, and **Esc** or a press outside closes it. The filter button beside the search field chooses one family. It also shows the actions that can't run yet, for example **Wait for element** or `browser/navigation`.
- A workflow without steps asks **What comes first?** and offers **Read CSV**, **Read Excel file** and **All actions**.
- Under **Text & date/time**, choose **Replace text**, **Sanitize filename** or **Trim text**. Enter source text or choose a Text workflow input. **Shift+Enter** inserts a line break. For Replace, fill **Find** and **Replace with**. Leaving **Replace with** blank stores an empty string. Choose a writable Text destination such as **Result** in the sample. Use **Properties** to edit one binding, **Esc** to cancel and **Ctrl+Z** to undo. The authoring form does not run the action. For a one-action draft with literal inputs, the separate [portable Text test](#test-one-portable-text-draft) runs the transform with the result hidden and never changes a filename.
- Choose **Calculate file checksum** or **Read text file** from the library or picker. Enter a literal path. If the workflow declares compatible inputs, activate **Value** to cycle through them. Leave the optional encoding blank to omit it. Choose a local or output Text variable for the result. The synthetic sample declares **Result**. Workflows without a writable Text variable cannot add these actions.
- Under **Excel & CSV**, choose **Read CSV** (**Đọc CSV**). Type a path, choose a compatible workflow input, or use **Browse**. Choose a delimiter and encoding. The defaults are comma and UTF-8. Select a writable table variable for the rows and column names.
- **Browse** checks the selected file and **Check file** checks an entered path. Review the first rows and the suggested format before applying. **Apply** saves the file and format settings in one edit. **Esc** discards the form and **Ctrl+Z** reverses the edit. Run setup asks you to confirm the file separately.
- Select a node and choose **Insert**, press **A** or activate **Log message** in the Action library to open the picker after the selection. Drag **Log message**, **Calculate file checksum**, **Read text file** or **Read CSV** from the library to a **+** in Flowchart or to a place between two rows in **Steps**. Only submitting the form inserts the action.
- **Steps** (**Alt+3**) is the list of all steps. **↑ / ↓**, **Page Up / Page Down**, **Home** and **End** move through it. The arrow on the line folds away the steps inside an If or a loop, and brings them back; **←** and **→** do the same. Pressed again, **←** goes out to the step around it and **→** in to its first step. The menu of a step (**Shift+F10**) and the search (**Ctrl+K**) also offer **Fold everything else** and **Unfold everything**. A folded list changes nothing in the workflow, and a step that you go to from a problem or a result is always shown.
- Drag an existing action to a highlighted gap in the same sequence to reorder it in Flowchart or Steps. Adjacent gaps leave the order unchanged.
- With a step focused, **Home / End** jumps across the whole workflow. **Ctrl+Home / Ctrl+End** selects the first or last step in the current sequence (the main way, Yes or No), without entering child branches. **Alt+Home / Alt+End** moves the selected action to that edge in one edit. **Ctrl+Z** undoes the move. An If can be selected but cannot be moved.
- **Tab / Shift+Tab** moves focus and **Enter / Space** activates focused controls. From the search field, **Enter** selects a matching insertable action. From the message field, **Enter** confirms the insertion. **Esc** cancels the picker or drag.
- Select a Log step and change its message in **Properties**. **Shift+Enter** inserts a line break. The message is kept when you leave it or press **Enter**, and **Esc** takes back what was typed. A message must contain a non-whitespace character. Surrounding whitespace and line breaks are preserved.
- In Flowchart, hold **Space** and drag with the left button while the canvas has focus, or drag with the middle button. Panning stops at the content edges. **Esc** or window deactivation cancels a pan. Hold a dragged action near a canvas edge to scroll.
- **Ctrl+wheel** zooms around the pointer where the scroll range allows. **Ctrl+0** resets to 100% and the starting scroll position.
- **− / +** at the bottom right of the canvas change Flowchart zoom by ten percentage points (40–200%). The percentage between them opens **Fit workflow**, **Fit selection**, **Fit current block** and **Zoom to 100%**; the search with **Ctrl+K** finds them too. **Fit workflow** (**F**) follows the visible canvas as you resize. It stops at 100% for small workflows. Large workflows may still need scrolling at 40%. The camera stays in this session and never affects Undo or the saved file.
- **Layout** beside the zoom buttons switches between Vertical and Horizontal, finds the selected step and opens the layout preview. Use **Tab** to reach it, **Enter / Space** to open it, **↑ / ↓** to move, and **Enter / Space** to choose. **Esc** closes the menu and returns focus to Layout.
- A step that runs a subflow shows the steps inside it in small. Beside the line stands the first thing that the next step really uses, with **+1** for more. A dotted line leads to the web address, the file or Python that the steps inside use. **Enter** or a double click on the chosen card opens the subflow in the place of the canvas, and **Esc** goes back to the card with the zoom and the place of the canvas as they were. **Edit step** in **Properties** still opens what the step gives the subflow. When a run stops inside, the card marks the step, and **Open step** in Results goes there.
- **Make a subflow** turns steps that follow each other into one step that runs them: choose them, then use **Properties**, the menu of a step or **Ctrl+K**. The new step waits for its name, and one **Ctrl+Z** brings the steps back. When it cannot be done, the reason stands under the button and the step it is about has a mark. After a run Results opens the same table as before.
- The thin threads show which step uses the table of which step. The same menu shows them for the chosen step, for every step or not at all; **T** goes through the three while the canvas has focus. The line from Start to End always stays. Your choice is kept on this computer and never goes into the workflow. Threads show in Flowchart from top to bottom only.
- **Ctrl+Z** reverses one insertion, move, deletion or property edit. **Alt+1**, **Alt+2** and **Alt+3** switch to vertical Flowchart, Flowchart in rows and Steps; **Alt+4** puts all steps on one line. All of them share one draft. The saved workflow includes the Flowchart orientation. Insertions, changed bindings and undo advance the revision.
- The workflow menu offers **Actions**, **Properties** and **Focus** at every width. On narrow windows either side panel opens over the canvas. In horizontal Flowchart, use the trackpad or Shift+wheel to scroll sideways.

The editor supports inserting `system.log` v1 with a literal message in the main way and in both branches of a condition. It includes selection, Properties with literal Text editing and Light/Dark switching.

## Workspace preferences

Drag the inside edge of **Actions** or **Properties** and release inside Studio to keep the width. **Esc** cancels. With the separator focused, **← / →** moves it by 8 DIP or **Shift+← / →** by 32 DIP. **Home**, **Enter** or double-click restores the default width.

Studio remembers dock widths, explicit opens and closes, and language, theme and density changes confirmed with **Apply**. Narrow layouts, drawers and Focus leave the saved dock preferences intact. At an accepted close, Studio saves changed windowed bounds. Studio records the maximized flag separately from the restore bounds. Fullscreen and hidden windows do not update placement. On startup, Studio uses the matching GPUI monitor UUID when available. Without an ID, it uses the work area with the greatest overlap. A missing monitor or less than 64×24 DIP of usable title bar causes recentering on the primary work area. Small displays take precedence over the usual 640×430 DIP minimum.

The local file is `%LOCALAPPDATA%\Lensweft\ui-prefs.json` on Windows. Linux review builds use `$XDG_DATA_HOME/Lensweft` or `~/.local/share/Lensweft`. The Windows path uses machine-local app data because window placement depends on this computer’s displays. The 4 KiB limit applies on read and write. Version 1 uses a JSON object with `version`, optional `locale` (en or vi), `theme` (light or dark), `density` (compact or comfortable), `docks` (left and right, each with open and size) and `window` (x, y, width and height in DIP, maximized flag and optional monitor UUID). Compatible extension fields survive saves. Studio reads the earlier version 1 array and converts it in memory until the next accepted save.

Valid read-only files supply settings for the session. Unsupported versions, oversized files and ambiguous keys disable saving. If Studio reports a corrupt file, it uses defaults until you choose **Settings → Back up and reset preferences**. This discards staged choices and writes a copy of the original bytes to `ui-prefs.invalid.bak` before resetting preferences. An existing backup blocks recovery. Studio never rotates or deletes backups.

Publication assumes a stable local directory and cooperating Studio writers. Under a nonblocking sibling lock, Studio compares the last loaded bytes before staging and again before same-directory publication. A conflict or failed save stops further saves for this session. A flush failure can leave new data visible with durability unconfirmed. Settings closes after Apply even if saving fails. The choices remain active for this session. The status bar and Settings identify the failure while Studio is open.

## Test one portable Text draft

1. Open [test-portable-text.lwflow](samples/test-portable-text.lwflow) in Studio. It replaces the separators in a synthetic order code with empty text.
2. Press **Ctrl+K**, search for **Test portable Text draft**, and press **Enter**. Studio runs the actual portable Text transform on the current in-memory draft and reports completion. The output value remains hidden and is not assigned to a workflow variable. The draft stays unchanged.
3. Edit and apply the action fields, then run the same command again. It tests the current draft, not the previous save. Use the normal **Save** command if you want to keep edits.

The command appears only for editable drafts with exactly one root Trim, Replace, or Sanitize filename action. It accepts literal values only, with the portable adapter's 8,192 UTF-8-byte input/output limits and a 64 KiB interactive draft limit. The transform has one 100 ms cooperative budget; it does not retry. It does not execute a branch or a sequence, supply values to workflow inputs, touch a file, or change F5 simulation availability. For variable-backed portable workflows, see the separate [host contract](../crates/lensweft-runtime/PORTABLE_TEXT.md).

## Author and test a portable Split draft

In an empty editable draft, add **Split text** from the Text action group. Enter `Đơn/007//` as the source and `/` as the delimiter. Choose a writable **List** for Parts, or keep the new value that is offered. Adding the step with a new local is one Undo operation. An empty delimiter is refused; a space is a valid literal delimiter. You can also use the supplied [Split sample](samples/test-portable-split.lwflow).

Press **Ctrl+K → Test portable Split draft**. The approved Split adapter runs on the complete one-action draft and reports four parts, including two empty parts. It never displays the part values, writes them back, opens a path, or changes F5. Testing requires literal inputs even though the authoring form can bind workflow Text inputs. The interactive test is limited to a 64 KiB draft, one 100 ms cooperative budget, 8,192 UTF-8 bytes per input and at most 256 parts. This is separate from **Test portable Text draft**.

## Build and inspect

Prepare [HeroGPUI](hero/README.md) and the [pinned inspection components](kit/README.md) before invoking Cargo. From the repository root, run

```text
cd studio
cargo fmt --all -- --check
cargo test --release --locked
cargo build --release --locked
```

The nested workspace uses Rust 1.100.0, the toolchain pinned by GPUI 0.3.0 upstream. On Windows the build needs MSVC and Windows SDK `fxc.exe`; the dedicated hosted workflow discovers it and links the MSVC runtime statically. The core workspace keeps its own lockfile and toolchain. Linux/X11 is available for local engineering checks.

The Windows lab procedure is in `test-lab/windows/STUDIO.md` in the source repository. Hosted compilation, tests and PE inspection are recorded independently of interactive Windows 11 QA.

### Adding a comparable binding form

Check the exact v1 descriptor and editor round-trip first. Register the ID and group with `form_entry` in [catalog.rs](src/catalog.rs). Reuse `binding_label` only when direction, key, role, type, requiredness and choice policy agree. The current forms have at most four rows and start with an input. Check focus capacity and scrolling before extending that shape. The optional CSV JSON schema remains excluded.

Pin expected keys independently to R3 and exercise the resulting wire data, cancellation, Undo and simulation refusal as in [the text form tests](src/binding_form_test.rs). New binding modes, validation rules and execution each need their own evidence. Adding a form grants no capabilities.

## Provenance

GPUI and its platform crate are pinned to crates.io 0.3.0, corresponding to upstream commit `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`. `Cargo.lock` records the distribution checksums and pins the Windows and Direct3D 11 backend crates. GPUI is Apache-2.0. The native message input adapts GPUI's Apache-2.0 `examples/input.rs` from that release. The portable package includes its license and Windows dependency notices.

The UI glyphs and `system.log` definition are from the R3 kit identified in the engineering checkpoint. The shipped glyphs use the original Lensweft Line vectors and the UI uses R3 visual tokens with theme-specific focus rings. No OS font files are redistributed.

[BRAND.md](BRAND.md) describes the logo and the program icon.
