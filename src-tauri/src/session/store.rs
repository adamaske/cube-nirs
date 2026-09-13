//! File I/O for session outputs. The only module that knows the
//! project-directory layout: `logs/<base>.json`, `data/solves.csv`,
//! `data/sessions.csv`.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

use super::{SessionLog, SessionRow, SolveRow};
use crate::pyfmt::to_py_json;

/// One CSV row keyed by header (what `csv.DictReader` yields).
pub type CsvRow = HashMap<String, String>;

#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
    log_dir: PathBuf,
    data_dir: PathBuf,
}

impl Store {
    /// Validate a project directory: it exists, `logs/` and `data/` can be
    /// created, and it is writable.
    pub fn open(root: &Path) -> Result<Store, String> {
        if !root.is_dir() {
            return Err(format!(
                "Project directory {} does not exist.",
                root.display()
            ));
        }
        let root = root
            .canonicalize()
            .map_err(|e| format!("Project directory {}: {e}", root.display()))?;
        let log_dir = root.join("logs");
        let data_dir = root.join("data");
        for dir in [&log_dir, &data_dir] {
            fs::create_dir_all(dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
        }
        let probe = data_dir.join(".cube-nirs-write-test");
        fs::write(&probe, b"")
            .map_err(|e| format!("Project directory {} is not writable: {e}", root.display()))?;
        let _ = fs::remove_file(&probe);
        Ok(Store {
            root,
            log_dir,
            data_dir,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn solves_csv(&self) -> PathBuf {
        self.data_dir.join("solves.csv")
    }

    pub fn sessions_csv(&self) -> PathBuf {
        self.data_dir.join("sessions.csv")
    }

    pub fn log_path(&self, base: &str) -> PathBuf {
        self.log_dir.join(format!("{base}.json"))
    }

    // ---- write side (the driver) ------------------------------------------

    pub fn save_json(&self, base: &str, log: &SessionLog) -> Result<(), String> {
        let path = self.log_path(base);
        fs::write(&path, to_py_json(log))
            .map_err(|e| format!("Cannot write {}: {e}", path.display()))
    }

    pub fn append_solve(&self, row: &SolveRow) -> Result<(), String> {
        append_csv(&self.solves_csv(), &SolveRow::HEADER, &row.cells())
    }

    pub fn append_session(&self, row: &SessionRow) -> Result<(), String> {
        append_csv(&self.sessions_csv(), &SessionRow::HEADER, &row.cells())
    }

    // ---- read side (setup zone, dashboard) --------------------------------

    pub fn next_session_number(&self, subject: u32) -> Result<u32, String> {
        let rows = read_csv(&self.sessions_csv())?;
        let max = rows
            .iter()
            .filter(|r| r.get("subject").and_then(|s| s.parse::<u32>().ok()) == Some(subject))
            .filter_map(|r| r.get("session").and_then(|s| s.parse::<u32>().ok()))
            .max();
        Ok(max.map_or(1, |m| m + 1))
    }

    pub fn list_sessions(&self) -> Result<Vec<CsvRow>, String> {
        read_csv(&self.sessions_csv())
    }

    pub fn list_solves(&self) -> Result<Vec<CsvRow>, String> {
        read_csv(&self.solves_csv())
    }

    /// Read `logs/<base>.json`; `base` may not contain a path separator or a
    /// drive colon, or start with a dot.
    pub fn read_log(&self, base: &str) -> Result<serde_json::Value, String> {
        let not_found = || format!("no log '{base}'");
        if base.is_empty()
            || base.contains('/')
            || base.contains('\\')
            || base.contains(':')
            || base.starts_with('.')
        {
            return Err(not_found());
        }
        let text = fs::read_to_string(self.log_path(base)).map_err(|_| not_found())?;
        serde_json::from_str(&text).map_err(|e| format!("log '{base}' is not valid JSON: {e}"))
    }
}

/// `csv.DictWriter` append: CRLF terminators, header only for a new file.
fn append_csv(path: &Path, header: &[&str], cells: &[String]) -> Result<(), String> {
    let err = |e: &dyn std::fmt::Display| format!("Cannot append to {}: {e}", path.display());
    let new = !path.exists();
    let file = OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .map_err(|e| err(&e))?;
    let mut writer = csv::WriterBuilder::new()
        .terminator(csv::Terminator::CRLF)
        .from_writer(file);
    if new {
        writer.write_record(header).map_err(|e| err(&e))?;
    }
    writer.write_record(cells).map_err(|e| err(&e))?;
    writer.flush().map_err(|e| err(&e))
}

fn read_csv(path: &Path) -> Result<Vec<CsvRow>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let err = |e: &dyn std::fmt::Display| format!("Cannot read {}: {e}", path.display());
    let mut reader = csv::Reader::from_path(path).map_err(|e| err(&e))?;
    let headers = reader.headers().map_err(|e| err(&e))?.clone();
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|e| err(&e))?;
        rows.push(
            headers
                .iter()
                .zip(record.iter())
                .map(|(h, v)| (h.to_string(), v.to_string()))
                .collect(),
        );
    }
    Ok(rows)
}

#[cfg(test)]
pub mod testing {
    use std::path::PathBuf;

    /// A fresh empty directory under the system temp dir.
    pub fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cube-nirs-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}

#[cfg(test)]
mod tests {
    use super::testing::temp_dir;
    use super::*;

    fn session_row(subject: u32, session: u32, log: &str) -> SessionRow {
        SessionRow {
            subject,
            session,
            date: "x".into(),
            trials_completed: 1,
            trials_planned: 1,
            mean_solve_s: Some(1.0),
            best_solve_s: Some(1.0),
            completed: true,
            log: log.into(),
            comment: String::new(),
        }
    }

    fn solve_row() -> SolveRow {
        SolveRow {
            subject: 1,
            session: 1,
            trial: 1,
            date: "d".into(),
            plan_s: 1.0,
            solve_s: 2.0,
            dnf: false,
            break_s: None,
            scramble: "R U".into(),
        }
    }

    #[test]
    fn open_creates_layout_and_rejects_missing_dir() {
        let dir = temp_dir("open");
        let store = Store::open(&dir).unwrap();
        assert!(dir.join("logs").is_dir() && dir.join("data").is_dir());
        assert_eq!(store.root(), dir.canonicalize().unwrap());
        let err = Store::open(&dir.join("missing")).unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
    }

    #[test]
    fn next_session_number_empty() {
        let store = Store::open(&temp_dir("next-empty")).unwrap();
        assert_eq!(store.next_session_number(1), Ok(1));
    }

    #[test]
    fn next_session_number_increments_per_subject() {
        let store = Store::open(&temp_dir("next-inc")).unwrap();
        store.append_session(&session_row(1, 3, "a")).unwrap();
        store.append_session(&session_row(2, 7, "b")).unwrap();
        assert_eq!(store.next_session_number(1), Ok(4));
        assert_eq!(store.next_session_number(2), Ok(8));
        assert_eq!(store.next_session_number(3), Ok(1));
    }

    #[test]
    fn read_log_rejects_path_traversal() {
        let store = Store::open(&temp_dir("traversal")).unwrap();
        for bad in ["../secrets", "..", ".hidden", "a/b", "a\\b", "C:foo", ""] {
            assert!(store.read_log(bad).is_err(), "{bad} should be refused");
        }
        assert_eq!(store.read_log("nope"), Err("no log 'nope'".to_string()));
    }

    #[test]
    fn csv_header_written_once_with_crlf() {
        let store = Store::open(&temp_dir("header")).unwrap();
        store.append_solve(&solve_row()).unwrap();
        store.append_solve(&solve_row()).unwrap();
        let bytes = fs::read_to_string(store.solves_csv()).unwrap();
        assert_eq!(
            bytes,
            "subject,session,trial,date,plan_s,solve_s,dnf,break_s,scramble\r\n\
             1,1,1,d,1.0,2.0,0,,R U\r\n\
             1,1,1,d,1.0,2.0,0,,R U\r\n"
        );
        let rows = store.list_solves().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["scramble"], "R U");
    }

    #[test]
    fn csv_quotes_like_python_excel_dialect() {
        let store = Store::open(&temp_dir("quote")).unwrap();
        let mut row = session_row(1, 1, "l");
        row.comment = "has, comma \"and quotes\"".into();
        row.mean_solve_s = None;
        store.append_session(&row).unwrap();
        let text = fs::read_to_string(store.sessions_csv()).unwrap();
        assert!(
            text.ends_with("1,1,x,1,1,,1.0,1,l,\"has, comma \"\"and quotes\"\"\"\r\n"),
            "{text}"
        );
    }
}
