//! Application-level log access service.

use crate::shared::errors::AppError;
use std::collections::VecDeque;
use std::io::BufRead;
use std::path::Path;

pub const MAX_LOG_LINES: usize = 10_000;

/// Read the last `n` lines from a log file at `log_path`.
/// Returns a single-element vec with an error message if the file does not exist.
pub fn read_last_n_lines(log_path: &Path, n: usize) -> Result<Vec<String>, AppError> {
    if !log_path.exists() {
        return Ok(vec!["Log file not found.".to_string()]);
    }

    let n = n.min(MAX_LOG_LINES);
    if n == 0 {
        return Ok(Vec::new());
    }

    let file = std::fs::File::open(log_path)?;
    let reader = std::io::BufReader::new(file);

    let mut tail = VecDeque::with_capacity(n.min(1024));
    for line in reader.lines() {
        if tail.len() == n {
            tail.pop_front();
        }
        tail.push_back(line?);
    }

    Ok(tail.into_iter().collect())
}

/// Open the logs directory in the OS file explorer.
pub fn open_log_folder_service(log_dir: &Path) -> Result<(), AppError> {
    if !log_dir.exists() {
        std::fs::create_dir_all(log_dir)?;
    }

    #[cfg(not(test))]
    {
        std::process::Command::new("explorer")
            .arg(log_dir)
            .spawn()?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_last_n_lines_clamps_to_max_and_handles_zero() {
        let temp = tempfile::tempdir().unwrap();
        let log_path = temp.path().join("app.log");
        let content = (1..=10_050)
            .map(|i| format!("line-{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&log_path, content).unwrap();

        assert!(read_last_n_lines(&log_path, 0).unwrap().is_empty());

        let clamped = read_last_n_lines(&log_path, MAX_LOG_LINES + 500).unwrap();
        assert_eq!(clamped.len(), MAX_LOG_LINES);
        assert_eq!(clamped.first().unwrap(), "line-51");
        assert_eq!(clamped.last().unwrap(), "line-10050");
    }
}
