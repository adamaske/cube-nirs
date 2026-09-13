"""protocol/triggers.json is the single source of truth for marker codes (ADR 0003)."""
import json
import os

from scripts import make_tables, triggers

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def load_json():
    with open(os.path.join(ROOT, "protocol", "triggers.json"), encoding="utf-8") as f:
        return json.load(f)


def test_python_table_is_read_from_the_json():
    expected = [(t["code"], (t["name"], t["meaning"])) for t in load_json()]
    assert list(triggers.TRIGGERS.items()) == expected


def test_json_keeps_the_protocol_order():
    assert [t["code"] for t in load_json()] == [1, 2, 10, 20, 30, 40, 50, 60, 99]


def test_latex_table_rows_follow_the_json():
    rows = [line for line in make_tables.triggers_table().splitlines() if line.startswith("  ")]
    assert [int(row.split("&")[0]) for row in rows] == [t["code"] for t in load_json()]
