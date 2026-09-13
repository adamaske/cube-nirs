#!/usr/bin/env python3
"""Write the deterministic golden fixtures for the Rust byte-compat test.

The Rust test (src-tauri/src/session/compat_tests.rs) drives the Rust engine
through a scripted two-trial session (DNF on trial 2) with fixed marker
stamps, fixed engine clock readings and fixed local datetimes. This script
builds the same session the way app/server/engine.py builds its dict and
writes it with the Python Store, so the fixture bytes are what the Python
code writes for those inputs.

Run from the repo root while the Python code still exists:

    python scripts/gen_golden_fixtures.py [--out src-tauri/tests/fixtures]
"""
import argparse
import datetime as dt
import os
import shutil
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)

from app.server.engine import SessionConfig  # noqa: E402
from app.server.store import Store  # noqa: E402
from scripts import scramble  # noqa: E402
from scripts.triggers import TRIGGERS, code  # noqa: E402

# Marker push order for the scripted session.
NAMES = ["SESSION_START", "REST_PRE", "PLAN", "SOLVE", "REST_POST", "BREAK",
         "REST_PRE", "PLAN", "SOLVE", "REST_POST", "DNF", "SESSION_END"]

# Engine clock readings (seconds) the Rust test uses; only the break length
# reaches the output: break entered at 1003.3, advanced at 1010.37.
BREAK_ENTERED = 1003.3
BREAK_ADVANCED = 1010.37

STARTED = dt.datetime(2026, 9, 2, 22, 17, 33)            # microsecond 0
ENDED = dt.datetime(2026, 9, 2, 22, 18, 5, 123456)


def stamp(k):
    return {"code": code(NAMES[k]), "name": NAMES[k],
            "t_wall": 1788380253.00390625 + k * 1.5,
            "t_lsl": 5000.125 + k * k * 0.3701}


def trial(i, seed, marks, first):
    t = {"trial": i, "scramble": scramble.generate(20, seed), "dnf": False,
         "t_rest_pre": marks[first]["t_lsl"], "t_plan": marks[first + 1]["t_lsl"],
         "t_solve": marks[first + 2]["t_lsl"], "t_rest_post": marks[first + 3]["t_lsl"]}
    t["plan_s"] = round(t["t_solve"] - t["t_plan"], 3)
    t["solve_s"] = round(t["t_rest_post"] - t["t_solve"], 3)
    return t


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--out", default=os.path.join(ROOT, "src-tauri", "tests", "fixtures"))
    args = p.parse_args()

    cfg = SessionConfig(subject=1, session=1, trials=2, rest_pre=0.2, rest_post=0.2,
                        seed=42, no_lsl=True, no_beep=True,
                        comment='golden, "quoted" é')
    base = f"sub-01_ses-01_{STARTED.strftime('%Y%m%d_%H%M%S')}"
    marks = [stamp(k) for k in range(len(NAMES))]

    t1 = trial(1, 42, marks, 1)
    t1["break_s"] = round(BREAK_ADVANCED - BREAK_ENTERED, 1)
    t2 = trial(2, 43, marks, 6)
    t2["dnf"] = True

    log = {
        "subject": cfg.subject, "session": cfg.session,
        "started": STARTED.isoformat(),
        "params": cfg.params_dict(), "seed": 42,
        "stream": {"name": cfg.stream_name, "type": cfg.stream_type,
                   "source_id": cfg.source_id},
        "triggers": {c: n for c, (n, _) in TRIGGERS.items()},
        "markers": marks, "trials": [t1, t2], "completed": True,
        "ended": ENDED.isoformat(),
    }

    tmp = tempfile.mkdtemp()
    try:
        store = Store(tmp)
        store.save_json(base, log)
        for t in (t1, t2):
            store.append_solve({
                "subject": 1, "session": 1, "trial": t["trial"],
                "date": STARTED.strftime("%Y-%m-%d"), "plan_s": t["plan_s"],
                "solve_s": t["solve_s"], "dnf": int(t["dnf"]),
                "break_s": t.get("break_s", ""), "scramble": t["scramble"],
            })
        solved = [t for t in log["trials"] if not t["dnf"]]
        store.append_session({
            "subject": 1, "session": 1, "date": STARTED.strftime("%Y-%m-%d %H:%M"),
            "trials_completed": 2, "trials_planned": 2,
            "mean_solve_s": round(sum(t["solve_s"] for t in solved) / len(solved), 2),
            "best_solve_s": round(min(t["solve_s"] for t in solved), 2),
            "completed": 1, "log": base, "comment": cfg.comment,
        })
        os.makedirs(args.out, exist_ok=True)
        shutil.copyfile(os.path.join(tmp, "logs", base + ".json"),
                        os.path.join(args.out, "golden_log.json"))
        shutil.copyfile(store.solves_csv, os.path.join(args.out, "golden_solves.csv"))
        shutil.copyfile(store.sessions_csv, os.path.join(args.out, "golden_sessions.csv"))
    finally:
        shutil.rmtree(tmp)
    print("wrote golden_log.json, golden_solves.csv, golden_sessions.csv to", args.out)


if __name__ == "__main__":
    main()
