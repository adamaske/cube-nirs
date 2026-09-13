"""Trigger (event marker) table for the Rubik's Cube fNIRS project.

The single source of truth is `protocol/triggers.json` (ADR 0003): an ordered
array of {code, name, meaning} that the Rust app embeds and
`scripts/make_tables.py` renders into `protocol/tables/triggers.tex`. This
module keeps the Python session runner working until the cutover.

Convention: tens digit = phase, ones digit = sub-event.
"""
import json
import os

_TRIGGERS_JSON = os.path.join(
    os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "protocol", "triggers.json")

with open(_TRIGGERS_JSON, encoding="utf-8") as _f:
    TRIGGERS = {t["code"]: (t["name"], t["meaning"]) for t in json.load(_f)}

NAME_TO_CODE = {name: code for code, (name, _) in TRIGGERS.items()}


def code(name: str) -> int:
    return NAME_TO_CODE[name]


if __name__ == "__main__":
    for c, (n, m) in TRIGGERS.items():
        print(f"{c:3d}  {n:14s} {m}")
