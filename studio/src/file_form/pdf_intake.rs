//! Page counts for a PDF explicitly selected in the file stage.
use lensweft_runtime::{ReadError, SelectedFile};
use lensweft_wait::{Deadline, WaitControl};
use std::sync::Arc;

const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_STREAM_BYTES: usize = 4 * 1024 * 1024;
const MAX_PAGES: usize = 4096;

pub(super) fn pages(
    path: String,
    control: Arc<WaitControl>,
    deadline: Deadline,
) -> Result<Option<usize>, ReadError> {
    let file = SelectedFile::hold_up_to(path, MAX_FILE_BYTES, control.clone(), deadline)?;
    let options = lopdf::LoadOptions {
        strict: true,
        max_decompressed_size: Some(MAX_STREAM_BYTES),
        ..Default::default()
    };
    file.inspect(|bytes| {
        let document =
            std::panic::catch_unwind(|| lopdf::Document::load_mem_with_options(bytes, options))
                .ok()?
                .ok()?;
        if document.is_encrypted() {
            return None;
        }
        let pages = document.page_iter().take(MAX_PAGES + 1).count();
        (pages > 0 && pages <= MAX_PAGES).then_some(pages)
    })
}
