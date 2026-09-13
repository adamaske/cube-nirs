//! Byte compatibility with the Python outputs (ADR 0004).
//!
//! (a) `pre_refactor_*`: the fixture session through the engine and the real
//!     store, timestamps normalized, key order asserted (`tests/test_compat.py`).
//! (b) `golden_*`: a fully deterministic session compared byte for byte with
//!     what the Python Store wrote for the same inputs
//!     (`scripts/gen_golden_fixtures.py`).

use std::fs;
use std::path::PathBuf;

use chrono::NaiveDate;
use serde_json::Value;

use super::engine::testing::{fixture_config, run_happy_path, Harness, Script};
use super::engine::{Command, Effect};
use super::store::testing::temp_dir;
use super::store::Store;
use super::{SessionConfig, State};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

/// Replay every file effect of a harness run into a real store.
fn write_outputs(h: &Harness, store: &Store) {
    for effect in h.effects() {
        match effect {
            Effect::SaveJson(log) => store.save_json(h.engine.base(), &log).unwrap(),
            Effect::AppendSolve(row) => store.append_solve(&row).unwrap(),
            Effect::AppendSession(row) => store.append_session(&row).unwrap(),
            _ => {}
        }
    }
}

const TIME_KEYS: [&str; 9] = [
    "t_wall",
    "t_lsl",
    "t_rest_pre",
    "t_plan",
    "t_solve",
    "t_rest_post",
    "plan_s",
    "solve_s",
    "break_s",
];

fn normalize(value: &Value, key: Option<&str>) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), normalize(v, Some(k))))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(|v| normalize(v, key)).collect()),
        Value::Number(_) if key.is_some_and(|k| TIME_KEYS.contains(&k)) => {
            Value::String("<t>".into())
        }
        _ if matches!(key, Some("started") | Some("ended")) => Value::String("<stamp>".into()),
        _ => value.clone(),
    }
}

/// Every object's keys, depth first, in document order.
fn key_order(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                out.push(k.clone());
                key_order(v, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|v| key_order(v, out)),
        _ => {}
    }
}

fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_reader(text.as_bytes());
    reader
        .records()
        .map(|r| r.unwrap().iter().map(str::to_string).collect())
        .collect()
}

fn normalize_csv(rows: Vec<Vec<String>>, timing: &[&str]) -> Vec<Vec<String>> {
    let header = rows[0].clone();
    let idx = |name: &str| header.iter().position(|h| h == name).unwrap();
    rows.into_iter()
        .enumerate()
        .map(|(i, mut row)| {
            if i > 0 {
                for col in timing {
                    let c = idx(col);
                    if !row[c].is_empty() {
                        row[c] = "<t>".into();
                    }
                }
                row[idx("date")] = "<date>".into();
                if let Some(c) = header.iter().position(|h| h == "log") {
                    row[c] = row[c].split_at(row[c].len() - 15).0.to_string();
                }
            }
            row
        })
        .collect()
}

#[test]
fn json_log_matches_pre_refactor_schema() {
    let mut h = Harness::new(fixture_config(), 0.0);
    run_happy_path(&mut h, &[]);
    let store = Store::open(&temp_dir("compat-json")).unwrap();
    write_outputs(&h, &store);

    let got: Value =
        serde_json::from_str(&fs::read_to_string(store.log_path(h.engine.base())).unwrap())
            .unwrap();
    let expected: Value =
        serde_json::from_str(&fs::read_to_string(fixture("pre_refactor_log.json")).unwrap())
            .unwrap();
    assert_eq!(normalize(&got, None), normalize(&expected, None));
    let (mut got_keys, mut expected_keys) = (Vec::new(), Vec::new());
    key_order(&got, &mut got_keys);
    key_order(&expected, &mut expected_keys);
    assert_eq!(got_keys, expected_keys);
}

#[test]
fn csvs_match_pre_refactor_schema() {
    let mut h = Harness::new(fixture_config(), 0.0);
    run_happy_path(&mut h, &[]);
    let store = Store::open(&temp_dir("compat-csv")).unwrap();
    write_outputs(&h, &store);

    for (got_path, fixture_name, timing) in [
        (
            store.solves_csv(),
            "pre_refactor_solves.csv",
            &["plan_s", "solve_s", "break_s"][..],
        ),
        (
            store.sessions_csv(),
            "pre_refactor_sessions.csv",
            &["mean_solve_s", "best_solve_s"][..],
        ),
    ] {
        let got = csv_rows(&fs::read_to_string(got_path).unwrap());
        let expected = csv_rows(&fs::read_to_string(fixture(fixture_name)).unwrap());
        assert_eq!(got[0], expected[0], "{fixture_name} header");
        assert_eq!(
            normalize_csv(got, timing),
            normalize_csv(expected, timing),
            "{fixture_name} rows"
        );
    }
}

/// The scripted session `scripts/gen_golden_fixtures.py` describes.
#[allow(clippy::excessive_precision)] // 1788380253.00390625 is an exact 1/256 multiple on purpose
fn golden_run() -> Harness {
    let stamps = (0..12)
        .map(|k: u32| {
            (
                1788380253.00390625 + f64::from(k) * 1.5,
                Some(5000.125 + f64::from(k * k) * 0.3701),
            )
        })
        .collect();
    let started = NaiveDate::from_ymd_opt(2026, 9, 2)
        .unwrap()
        .and_hms_opt(22, 17, 33)
        .unwrap();
    let config = SessionConfig {
        comment: "golden, \"quoted\" \u{e9}".into(),
        ..fixture_config()
    };
    let mut h = Harness::with(
        config,
        0.0,
        started,
        Script {
            stamps,
            ..Script::default()
        },
    );
    let advance = |h: &mut Harness| assert!(h.advance().0, "advance from {:?}", h.engine.state());

    // The harness clock starts at 1000.0 (configured entered there).
    h.set_now(1001.0);
    advance(&mut h); // configured -> rest_pre (deadline 1001.2)
    h.set_now(1001.3);
    h.wait(0.0); // rest_pre -> plan
    h.set_now(1002.0);
    advance(&mut h); // plan -> solve
    h.set_now(1003.0);
    advance(&mut h); // solve -> rest_post (deadline 1003.2)
    h.set_now(1003.3);
    h.wait(0.0); // rest_post -> break, entered at 1003.3
    h.set_now(1010.37);
    advance(&mut h); // break -> rest_pre, trial 2 (deadline 1010.57)
    h.set_now(1010.6);
    h.wait(0.0); // -> plan
    h.set_now(1011.0);
    advance(&mut h); // plan -> solve
    h.set_now(1011.5);
    assert!(h.cmd(Command::Dnf).0);
    h.set_now(1012.0);
    advance(&mut h); // solve -> rest_post (deadline 1012.2)
    h.local = NaiveDate::from_ymd_opt(2026, 9, 2)
        .unwrap()
        .and_hms_micro_opt(22, 18, 5, 123_456)
        .unwrap();
    h.set_now(1012.3);
    h.wait(0.0); // rest_post -> done
    assert_eq!(h.engine.state(), State::Done);
    h
}

#[test]
fn golden_outputs_are_byte_identical_to_python() {
    let h = golden_run();
    let store = Store::open(&temp_dir("compat-golden")).unwrap();
    write_outputs(&h, &store);

    let pairs = [
        (store.log_path(h.engine.base()), "golden_log.json"),
        (store.solves_csv(), "golden_solves.csv"),
        (store.sessions_csv(), "golden_sessions.csv"),
    ];
    for (got, name) in pairs {
        let got = fs::read(got).unwrap();
        let expected = fs::read(fixture(name)).unwrap();
        assert!(
            got == expected,
            "{name} differs\n--- rust ---\n{}\n--- python ---\n{}",
            String::from_utf8_lossy(&got),
            String::from_utf8_lossy(&expected)
        );
    }
}
