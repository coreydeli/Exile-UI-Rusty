//! File-reading helpers shared by the loaders.

use std::path::Path;

/// Port of `LLK_FileRead(file, keep_case)`: reads a UTF-8 file, drops a BOM, lowercases the whole
/// text unless `keep_case` is set, and trims spaces, CR, LF and TAB from both ends.
///
/// Lenient decoding (invalid bytes become U+FFFD) mirrors AHK's tolerant `FileRead`.
pub(crate) fn read_text(path: &Path, keep_case: bool) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let text = if keep_case {
        text.to_owned()
    } else {
        text.to_lowercase()
    };
    Ok(text.trim_matches([' ', '\r', '\n', '\t']).to_owned())
}
