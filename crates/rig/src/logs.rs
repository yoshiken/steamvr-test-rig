//! The ends of log files, to tell why something failed. No SteamVR here.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// How far back from the end to read: plenty for the lines asked, without reading a log that
/// grew large.
const WINDOW: u64 = 256 * 1024;

/// The last `lines` lines of the file (fewer if it is short; none if it cannot be read).
pub fn tail(path: &Path, lines: usize) -> Vec<String> {
    let Ok(mut file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let from = len.saturating_sub(WINDOW);
    if file.seek(SeekFrom::Start(from)).is_err() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut all: Vec<&str> = text.lines().collect();
    // Started mid-file: the first line is likely cut.
    if from > 0 && !all.is_empty() {
        all.remove(0);
    }
    let skip = all.len().saturating_sub(lines);
    all[skip..]
        .iter()
        .map(|l| l.trim_end_matches('\r').to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_lines_or_fewer() {
        let dir =
            std::env::temp_dir().join(format!("steamvr-test-rig-logs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, "one\r\ntwo\nthree\n").unwrap();
        assert_eq!(tail(&path, 2), ["two", "three"]);
        assert_eq!(tail(&path, 10), ["one", "two", "three"]);
        assert!(tail(&dir.join("missing.txt"), 5).is_empty());

        // A large log: only its end is read, and the cut first line is dropped.
        let long: String = (0..40_000).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&path, long).unwrap();
        assert_eq!(tail(&path, 2), ["line 39998", "line 39999"]);
        assert!(tail(&path, 1_000_000).len() < 40_000);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
