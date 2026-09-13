import { describe, expect, it } from "vitest";
import {
  LOG_CAP,
  appendLog,
  dnfLine,
  endedLine,
  markerLine,
  rejectedLine,
  tickAfterState,
  type LogEntry,
} from "./session";
import { idleSnapshot, type Tick } from "./types/session";

describe("event log lines keep the WebSocket client's wording", () => {
  it("markers, rejections and DNF flags", () => {
    expect(markerLine({ code: 20, name: "PLAN", t_wall: 1, t_lsl: null }).text).toBe(
      "marker 20 PLAN"
    );
    expect(rejectedLine({ command: "advance", reason: "advance already pending" })).toEqual({
      kind: "rejected",
      text: "advance rejected: advance already pending",
    });
    expect(dnfLine({ trial: 3 }).text).toBe("trial 3 flagged DNF");
  });

  it("session endings", () => {
    expect(endedLine({ completed: true, error: null }).text).toBe("session completed");
    expect(endedLine({ completed: false, error: null }).text).toBe("session aborted");
    expect(endedLine({ completed: false, error: "sink exploded" }).text).toBe(
      "session ended with error: sink exploded"
    );
  });
});

describe("tickAfterState", () => {
  const tick: Tick = { state: "rest_pre", trial: 1, remaining: 12.3, elapsed: null };

  it("keeps the tick while the state is unchanged", () => {
    expect(tickAfterState(tick, { ...idleSnapshot(), state: "rest_pre" })).toBe(tick);
  });

  it("drops it on a transition", () => {
    expect(tickAfterState(tick, { ...idleSnapshot(), state: "plan" })).toBeNull();
    expect(tickAfterState(null, idleSnapshot())).toBeNull();
  });
});

describe("appendLog", () => {
  it("keeps the newest entries up to the cap", () => {
    let log: LogEntry[] = [];
    for (let i = 0; i < LOG_CAP + 5; i++) {
      log = appendLog(log, { t: "", kind: "marker", text: String(i) });
    }
    expect(log).toHaveLength(LOG_CAP);
    expect(log[0].text).toBe("5");
    expect(log[LOG_CAP - 1].text).toBe(String(LOG_CAP + 4));
  });
});
