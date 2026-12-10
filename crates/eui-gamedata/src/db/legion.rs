//! Timeless-jewel seed tables (`data/global/[legion] *.csv`, PoE1).
//!
//! Each file is `Seed,,<296 node names...>` followed by one row per seed with the notable id that
//! replaces each node. A row costs 296 bytes in this compact index instead of a parsed text table.

use std::collections::HashMap;
use std::path::Path;

use super::{DbError, format_err};

/// Compact index of one legion CSV: seed -> replacement ids for every passive-tree node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegionSeeds {
    /// Jewel name (`lethal pride`, ...).
    pub jewel: String,
    /// Node names from the header row (without the `Seed` and empty columns).
    pub columns: Vec<String>,
    /// Seeds in file order.
    pub seeds: Vec<u32>,
    values: Vec<u8>,
    by_seed: HashMap<u32, u32>,
}

impl LegionSeeds {
    pub(crate) fn load(jewel: &str, path: &Path) -> Result<LegionSeeds, DbError> {
        let bytes = std::fs::read(path).map_err(|source| DbError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::parse(jewel, &bytes).map_err(|msg| format_err(path, msg))
    }

    /// Parses a legion CSV held in memory. Empty cells count as 0.
    pub fn parse(jewel: &str, bytes: &[u8]) -> Result<LegionSeeds, String> {
        let mut lines = bytes.split(|&b| b == b'\n');
        let header = lines.next().ok_or("empty file")?;
        let header = header.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(header);
        let columns: Vec<String> = header
            .trim_ascii_end()
            .split(|&b| b == b',')
            .skip(2)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect();
        let width = columns.len();
        if width == 0 {
            return Err("header has no node columns".into());
        }

        let mut seeds = Vec::new();
        let mut values: Vec<u8> = Vec::new();
        let mut by_seed = HashMap::new();
        for (n, line) in lines.enumerate() {
            let line = line.trim_ascii_end();
            if line.is_empty() {
                continue;
            }
            let row_no = n + 2;
            let mut fields = line.split(|&b| b == b',');
            let seed = fields
                .next()
                .and_then(parse_uint)
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| format!("line {row_no}: bad seed"))?;
            fields.next(); // the empty second column
            let start = values.len();
            for field in fields.take(width) {
                let v = if field.is_empty() {
                    0
                } else {
                    parse_uint(field).ok_or_else(|| format!("line {row_no}: bad value"))?
                };
                values.push(u8::try_from(v).map_err(|_| format!("line {row_no}: value {v} exceeds 255"))?);
            }
            values.resize(start + width, 0);
            let row = u32::try_from(seeds.len()).map_err(|_| "too many rows".to_owned())?;
            by_seed.insert(seed, row);
            seeds.push(seed);
        }
        Ok(LegionSeeds {
            jewel: jewel.to_owned(),
            columns,
            seeds,
            values,
            by_seed,
        })
    }

    /// Number of seeds in the table.
    pub fn len(&self) -> usize {
        self.seeds.len()
    }

    /// `true` if the table has no rows.
    pub fn is_empty(&self) -> bool {
        self.seeds.is_empty()
    }

    /// Replacement ids for every node (same order as [`LegionSeeds::columns`]) for `seed`.
    pub fn row(&self, seed: u32) -> Option<&[u8]> {
        let row = *self.by_seed.get(&seed)? as usize;
        let width = self.columns.len();
        self.values.get(row * width..(row + 1) * width)
    }
}

fn parse_uint(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() {
        return None;
    }
    bytes.iter().try_fold(0u64, |acc, &b| {
        b.is_ascii_digit()
            .then(|| acc.checked_mul(10)?.checked_add(u64::from(b - b'0')))
            .flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_small_table() {
        let csv = b"Seed,,Alpha,Beta,Gamma\r\n100,,1,,3\r\n200,,4,5,6\r\n\r\n";
        let t = LegionSeeds::parse("test", csv).unwrap();
        assert_eq!(t.columns, ["Alpha", "Beta", "Gamma"]);
        assert_eq!(t.len(), 2);
        assert_eq!(t.row(100).unwrap(), [1, 0, 3]);
        assert_eq!(t.row(200).unwrap(), [4, 5, 6]);
        assert!(t.row(300).is_none());
    }

    #[test]
    fn rejects_garbage() {
        assert!(LegionSeeds::parse("t", b"Seed,,A\nxx,,1\n").is_err());
        assert!(LegionSeeds::parse("t", b"Seed,,A\n1,,999\n").is_err());
    }
}
