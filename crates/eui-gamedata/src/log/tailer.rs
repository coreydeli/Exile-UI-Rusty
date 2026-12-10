//! Polling tail reader for `Client.txt`. Port of the file handling of `Init_log` / `Log_Loop`
//! (modules/client log.ahk): open at the end, read what was appended since the last tick.
//!
//! The tailer is pure and cheap to poll every 250 ms; inotify wake-ups are added by the app shell.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use eui_i18n::I18n;

use super::parse::{CharacterInfo, character_info};

/// Where a new [`LogTailer`] starts reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekStart {
    /// Only lines appended after opening (the AHK `log_file.Seek(0, 2)`).
    End,
    /// The last `n` bytes of the file (a partial first line is dropped).
    LastBytes(u64),
    /// From the beginning of the file.
    Beginning,
}

/// File identity used to detect rotation (replacement of the file under the same path).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileId(u64, u64);

fn file_id(meta: &std::fs::Metadata) -> FileId {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        FileId(meta.dev(), meta.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        FileId(0, 0)
    }
}

/// Reads complete new lines of a growing log file.
///
/// Handles truncation and rotation (the file shrinks or is replaced: re-read from the start),
/// a missing file (nothing is returned until it reappears) and partial trailing lines (kept until
/// their newline arrives).
#[derive(Debug)]
pub struct LogTailer {
    path: PathBuf,
    file: Option<File>,
    id: Option<FileId>,
    pos: u64,
    pending: Vec<u8>,
    /// Drop bytes up to the first newline of the next read (we started mid-line).
    skip_partial: bool,
}

impl LogTailer {
    /// Opens `path` and positions the tailer according to `start`.
    pub fn open(path: impl Into<PathBuf>, start: SeekStart) -> io::Result<LogTailer> {
        let path = path.into();
        let file = File::open(&path)?;
        let meta = file.metadata()?;
        let len = meta.len();
        let (pos, skip_partial) = match start {
            SeekStart::End => (len, false),
            SeekStart::Beginning => (0, false),
            SeekStart::LastBytes(n) => {
                let pos = len.saturating_sub(n);
                (pos, pos > 0)
            }
        };
        Ok(LogTailer {
            path,
            file: Some(file),
            id: Some(file_id(&meta)),
            pos,
            pending: Vec::new(),
            skip_partial,
        })
    }

    /// The path being tailed.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Byte offset up to which the file has been consumed.
    pub fn position(&self) -> u64 {
        self.pos
    }

    /// Returns the complete lines appended since the previous call (without `\n` / `\r`).
    ///
    /// A shrunken or replaced file is re-read from offset 0. A vanished file yields no lines (and is
    /// re-opened as soon as it exists again, from offset 0).
    pub fn poll(&mut self) -> io::Result<Vec<String>> {
        let meta = match std::fs::metadata(&self.path) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.file = None;
                return Ok(Vec::new());
            }
            Err(e) => return Err(e),
        };
        let id = file_id(&meta);
        let replaced = self.id.is_some_and(|old| old != id);
        let shrunk = meta.len() < self.pos;
        if self.file.is_none() || replaced || shrunk {
            let was_missing = self.file.is_none();
            self.file = Some(File::open(&self.path)?);
            self.id = Some(id);
            self.pos = 0;
            self.pending.clear();
            self.skip_partial = false;
            tracing::debug!(path = %self.path.display(), was_missing, replaced, shrunk, "client log reopened");
        }
        let Some(file) = self.file.as_mut() else {
            return Ok(Vec::new());
        };
        if meta.len() == self.pos {
            return Ok(Vec::new());
        }
        file.seek(SeekFrom::Start(self.pos))?;
        let mut buf = Vec::new();
        let read = file.take(meta.len() - self.pos).read_to_end(&mut buf)?;
        self.pos += read as u64;

        let mut data = std::mem::take(&mut self.pending);
        data.extend_from_slice(&buf);
        if self.skip_partial {
            match data.iter().position(|&b| b == b'\n') {
                Some(i) => {
                    data.drain(..=i);
                    self.skip_partial = false;
                }
                None => {
                    // still inside the first (partial) line
                    return Ok(Vec::new());
                }
            }
        }
        let mut lines = Vec::new();
        let mut start = 0;
        while let Some(off) = data[start..].iter().position(|&b| b == b'\n') {
            let end = start + off;
            lines.push(decode_line(&data[start..end]));
            start = end + 1;
        }
        self.pending = data[start..].to_vec();
        Ok(lines)
    }
}

fn decode_line(bytes: &[u8]) -> String {
    let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}

/// Size of one backwards-read chunk in [`initial_scan`] (`3 * 1024000` in `Init_log`).
const CHUNK: u64 = 3 * 1_024_000;

/// Result of [`initial_scan`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InitialScan {
    /// Lines from the third-last `Generating level` entry to the end of the file. Parsing them in order
    /// reconstructs the current area (`areaID`, name, seed, level, tier, act, timestamp).
    pub area_lines: Vec<String>,
    /// The most recent line that reports the active character's level and class.
    pub character_line: Option<String>,
    /// Parsed [`InitialScan::character_line`].
    pub character: Option<CharacterInfo>,
    /// Number of bytes that were read.
    pub scanned_bytes: u64,
}

/// Port of `Init_log()`: scans the tail of `Client.txt` (backwards, in 3 MB chunks, at most
/// `max_bytes`) to recover the current area and, if `character` is given, the character's last known
/// level and class.
///
/// Like AHK, the area state is rebuilt from the **third-last** `Generating level` line onwards.
pub fn initial_scan(
    path: &Path,
    max_bytes: u64,
    character: Option<&str>,
    i18n: &I18n,
) -> io::Result<InitialScan> {
    const MARK: &[u8] = b" Generating level ";
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let character = character.filter(|c| !c.is_empty());

    let mut tail: Vec<u8> = Vec::new();
    let mut scanned = 0u64;
    let mut area_from: Option<usize> = None;
    let mut character_line: Option<(String, CharacterInfo)> = None;

    while scanned < len.min(max_bytes) {
        let take = CHUNK.min(len - scanned).min(max_bytes - scanned);
        let start = len - scanned - take;
        file.seek(SeekFrom::Start(start))?;
        let mut chunk = vec![0u8; take as usize];
        file.read_exact(&mut chunk)?;
        chunk.extend_from_slice(&tail);
        tail = chunk;
        scanned += take;

        if area_from.is_none() {
            area_from = rfind_nth(&tail, MARK, 3);
        }
        if let (Some(c), None) = (character, &character_line) {
            character_line = find_character_line(&tail, c, i18n);
        }
        if area_from.is_some() && (character.is_none() || character_line.is_some()) {
            break;
        }
    }

    // AHK starts at the match itself (mid-line); we start at the beginning of that line instead so the
    // timestamp of the oldest kept line is valid. If the line start is not in the buffer (chunk
    // boundary), the cut line is skipped.
    let area_lines = match area_from {
        Some(idx) => {
            let from = match tail[..idx].iter().rposition(|&b| b == b'\n') {
                Some(nl) => nl + 1,
                None if scanned >= len => 0,
                None => tail[idx..]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(tail.len(), |nl| idx + nl + 1),
            };
            split_lines(&tail[from..])
        }
        None => Vec::new(),
    };
    Ok(InitialScan {
        area_lines,
        character: character_line.as_ref().map(|(_, info)| info.clone()),
        character_line: character_line.map(|(l, _)| l),
        scanned_bytes: scanned,
    })
}

/// Position of the `n`-th occurrence of `needle` counted from the end (AHK `InStr(h, n, 1, 0, 3)`).
/// Returns the byte index of the match.
fn rfind_nth(hay: &[u8], needle: &[u8], n: usize) -> Option<usize> {
    let mut end = hay.len();
    let mut found = 0;
    while end >= needle.len() {
        let idx = hay[..end].windows(needle.len()).rposition(|w| w == needle)?;
        found += 1;
        if found == n {
            return Some(idx);
        }
        end = idx;
    }
    None
}

fn split_lines(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|&b| b == b'\n')
        .map(decode_line)
        .filter(|l| !l.is_empty())
        .collect()
}

fn find_character_line(tail: &[u8], character: &str, i18n: &I18n) -> Option<(String, CharacterInfo)> {
    let text = String::from_utf8_lossy(tail);
    let lower_char = character.to_lowercase();
    for line in text.lines().rev() {
        if line.to_lowercase().contains(&lower_char)
            && let Some(info) = character_info(line, i18n, Some(character), false)
        {
            return Some((line.to_owned(), info));
        }
    }
    None
}
