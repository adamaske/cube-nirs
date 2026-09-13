import { describe, expect, it } from "vitest";
import { chartPoints, linePath, markerOffset, sessionStarts, yMax } from "./chart";

const rows = [
  { subject: "1", session: "1", trial: "1", plan_s: "4.2", solve_s: "30.5", dnf: "0" },
  { subject: "1", session: "1", trial: "2", plan_s: "3.1", solve_s: "0.0", dnf: "1" },
  { subject: "1", session: "2", trial: "1", plan_s: "2.0", solve_s: "25.25", dnf: "0" },
];

describe("chartPoints", () => {
  it("parses the CSV text cells", () => {
    const points = chartPoints(rows);
    expect(points[0]).toEqual({ x: 0, session: 1, trial: 1, solve: 30.5, plan: 4.2, dnf: false });
    expect(points[1].dnf).toBe(true);
  });

  it("finds session boundaries and the axis top", () => {
    const points = chartPoints(rows);
    expect(sessionStarts(points)).toEqual([2]);
    expect(yMax(points)).toBeCloseTo(33.55);
    expect(yMax([])).toBeCloseTo(11);
  });

  it("draws only non-DNF points", () => {
    const d = linePath(
      chartPoints(rows),
      "solve",
      (x) => x * 10,
      (v) => v
    );
    expect(d).toBe("M0,30.5 L20,25.25");
  });
});

describe("markerOffset", () => {
  it("uses the LSL clock when present, else wall time", () => {
    const first = { code: 1, name: "SESSION_START", t_wall: 100, t_lsl: 5000 };
    expect(markerOffset({ code: 10, name: "REST_PRE", t_wall: 101, t_lsl: 5012.34 }, first)).toBe(
      "12.3"
    );
    const wall = { code: 1, name: "SESSION_START", t_wall: 100, t_lsl: null };
    expect(markerOffset({ code: 10, name: "REST_PRE", t_wall: 102.5, t_lsl: null }, wall)).toBe(
      "2.5"
    );
  });
});
