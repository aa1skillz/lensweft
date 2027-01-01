//! The fixed encoding vocabulary for Runtime V1 file readers.
use crate::{limits::Quantity, Check, ReadError};
use encoding_rs::{DecoderResult, Encoding, UTF_16BE, UTF_16LE, UTF_8, WINDOWS_1252, WINDOWS_1258};
use std::borrow::Cow;

/// An explicit encoding for a whole file. UTF-16 requires a byte-order mark.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FileEncoding {
    #[default]
    Utf8,
    Utf16,
    Windows1252,
    Windows1258,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DecodeInput {
    Csv,
    /// The whole file or its start, to propose a format for it.
    CsvSample,
    CsvPrefix,
    Text,
}

impl FileEncoding {
    /// Choices in authoring order.
    pub const ALL: [Self; 4] = [
        Self::Utf8,
        Self::Utf16,
        Self::Windows1252,
        Self::Windows1258,
    ];

    /// The stable, untranslated workflow value.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Utf16 => "utf-16",
            Self::Windows1252 => "windows-1252",
            Self::Windows1258 => "windows-1258",
        }
    }

    /// Resolve a workflow value without guessing or matching an alias.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|value| value.id() == id)
    }

    /// Read an explicitly selected text file with the same bounds and decoder as Read text file.
    pub fn preview(
        self,
        file: &crate::SelectedFile,
        control: &lensweft_wait::WaitControl,
        deadline: lensweft_wait::Deadline,
    ) -> Result<String, ReadError> {
        let limit = crate::limits::MAX_TEXT_FILE_BYTES;
        Quantity::FileBytes.within(file.size() as u64, limit)?;
        let check = || crate::check_budget(control, deadline);
        let snapshot = file.share()?.capture_with(&check)?;
        let text = self
            .decode(&snapshot.bytes, limit, DecodeInput::Text, &check)?
            .into_owned();
        snapshot.compare(&check)?;
        Ok(text)
    }

    pub(crate) fn decode<'a>(
        self,
        bytes: &'a [u8],
        limit: usize,
        input: DecodeInput,
        check: &Check<'_>,
    ) -> Result<Cow<'a, str>, ReadError> {
        let complete = input != DecodeInput::CsvPrefix;
        let reject_nul = input != DecodeInput::Text;
        check()?;
        // A UTF-32 mark can otherwise look like a UTF-16 LE mark.
        if bytes.starts_with(&[0xff, 0xfe, 0, 0]) || bytes.starts_with(&[0, 0, 0xfe, 0xff]) {
            return Err(ReadError::EncodingMark);
        }
        let mark = Encoding::for_bom(bytes);
        let (encoding, skip) = match (self, mark) {
            (Self::Utf8, None) => (UTF_8, 0),
            (Self::Utf8, Some((encoding, skip))) if encoding == UTF_8 => (encoding, skip),
            (Self::Utf16, Some((encoding, skip))) if matches_utf16(encoding) => (encoding, skip),
            (Self::Windows1252, None) => (WINDOWS_1252, 0),
            (Self::Windows1258, None) => (WINDOWS_1258, 0),
            _ => return Err(ReadError::EncodingMark),
        };
        // Read Text historically returned a leading UTF-8 BOM as text.
        let skip = if encoding == UTF_8 && input == DecodeInput::Text {
            0
        } else {
            skip
        };
        let data = &bytes[skip..];
        if encoding == UTF_8 {
            let text = utf8(data, skip, input, check)?;
            Quantity::DecodedBytes.within(text.len() as u64, limit)?;
            return Ok(Cow::Borrowed(text));
        }
        // In UTF-16 a zero high/low byte is normal, but a zero code unit is not.
        for (index, part) in data.chunks(8192).enumerate().filter(|_| reject_nul) {
            check()?;
            let nul = if matches_utf16(encoding) {
                part.as_chunks::<2>()
                    .0
                    .iter()
                    .position(|unit| *unit == [0, 0])
                    .map(|i| i * 2)
            } else {
                part.iter().position(|byte| *byte == 0)
            };
            if let Some(offset) = nul {
                return Err(ReadError::InvalidEncoding {
                    byte: skip + index * 8192 + offset,
                });
            }
        }
        let mut decoder = encoding.new_decoder_without_bom_handling();
        let capacity = decoder
            .max_utf8_buffer_length_without_replacement(data.len())
            .unwrap_or(limit);
        let mut text = String::with_capacity(capacity.min(limit));
        let mut buffer = [0; 8192];
        let mut offset = 0;
        loop {
            check()?;
            let (status, read, written) =
                decoder.decode_to_utf8_without_replacement(&data[offset..], &mut buffer, complete);
            offset += read;
            if let DecoderResult::Malformed(length, trailing) = status {
                return Err(ReadError::InvalidEncoding {
                    byte: skip + offset - usize::from(length) - usize::from(trailing),
                });
            }
            Quantity::DecodedBytes.within((text.len() + written) as u64, limit)?;
            // The decoder guarantees complete, valid UTF-8 in the written slice.
            let piece = std::str::from_utf8(&buffer[..written]).map_err(|_| {
                ReadError::InvalidEncoding {
                    byte: skip + offset,
                }
            })?;
            text.push_str(piece);
            if status == DecoderResult::InputEmpty {
                check()?;
                return Ok(Cow::Owned(text));
            }
        }
    }
}

fn matches_utf16(encoding: &Encoding) -> bool {
    encoding == UTF_16LE || encoding == UTF_16BE
}

fn utf8<'a>(
    data: &'a [u8],
    skip: usize,
    input: DecodeInput,
    check: &Check<'_>,
) -> Result<&'a str, ReadError> {
    let mut offset = 0;
    while offset < data.len() {
        check()?;
        let end = (offset + 8192).min(data.len());
        let part = &data[offset..end];
        // A run reads UTF-8 with NUL as it always did: Save as CSV writes it. In a
        // sample it is a sign of another encoding.
        if matches!(input, DecodeInput::CsvSample | DecodeInput::CsvPrefix) {
            if let Some(nul) = part.iter().position(|byte| *byte == 0) {
                return Err(ReadError::InvalidEncoding {
                    byte: skip + offset + nul,
                });
            }
        }
        match std::str::from_utf8(part) {
            Ok(_) => offset = end,
            Err(error) if error.error_len().is_none() && end < data.len() => {
                offset += error.valid_up_to();
            }
            Err(error) if error.error_len().is_none() && input == DecodeInput::CsvPrefix => {
                offset += error.valid_up_to();
                break;
            }
            Err(error) => {
                return Err(ReadError::InvalidEncoding {
                    byte: skip + offset + error.valid_up_to(),
                })
            }
        }
    }
    check()?;
    std::str::from_utf8(&data[..offset]).map_err(|error| ReadError::InvalidEncoding {
        byte: skip + error.valid_up_to(),
    })
}
