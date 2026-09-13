// Data shaping for the dashboard: solves.csv rows -> trend-chart points,
// and marker times relative to the first marker.

import type { CsvRow, Marker } from "../lib/types/session";

export interface ChartPoint {
  x: number;
  session: number;
  trial: number;
  solve: number;
  plan: number;
  dnf: boolean;
}

export function chartPoints(solves: CsvRow[]): ChartPoint[] {
  return solves.map((r, i) => ({
    x: i,
    session: Number(r.session),
    trial: Number(r.trial),
    solve: Number(r.solve_s),
    plan: Number(r.plan_s),
    dnf: r.dnf === "1",
  }));
}

/** Top of the y axis: 10 % above the largest time, never below 11 s. */
export function yMax(points: ChartPoint[]): number {
  return Math.max(10, ...points.map((p) => Math.max(p.solve, p.plan))) * 1.1;
}

/** x of every point that starts a new session (vertical separators). */
export function sessionStarts(points: ChartPoint[]): number[] {
  return points.filter((p, i) => i > 0 && points[i - 1].session !== p.session).map((p) => p.x);
}

/** SVG path through the non-DNF points of one series. */
export function linePath(
  points: ChartPoint[],
  key: "solve" | "plan",
  xs: (x: number) => number,
  ys: (v: number) => number
): string {
  return points
    .filter((p) => !p.dnf)
    .map((p, i) => `${i === 0 ? "M" : "L"}${xs(p.x)},${ys(p[key])}`)
    .join(" ");
}

/** Seconds since the first marker, one decimal (LSL clock when present). */
export function markerOffset(m: Marker, first: Marker): string {
  return ((m.t_lsl ?? m.t_wall) - (first.t_lsl ?? first.t_wall)).toFixed(1);
}
