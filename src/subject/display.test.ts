import { describe, expect, it } from "vitest";
import { breakElapsedText, subjectCanAdvance } from "./display";
import type { Tick } from "../lib/types/session";

describe("subjectCanAdvance", () => {
  it("allows the subject in subject and both modes during plan, solve and break", () => {
    for (const state of ["plan", "solve", "break"] as const) {
      expect(subjectCanAdvance("subject", state)).toBe(true);
      expect(subjectCanAdvance("both", state)).toBe(true);
      expect(subjectCanAdvance("experimenter", state)).toBe(false);
    }
  });

  it("never during rest or setup", () => {
    for (const state of ["configured", "rest_pre", "rest_post", "done"] as const) {
      expect(subjectCanAdvance("both", state)).toBe(false);
    }
  });
});

describe("breakElapsedText", () => {
  const tick = (state: Tick["state"], elapsed: number | null): Tick => ({
    state,
    trial: 1,
    remaining: null,
    elapsed,
  });

  it("shows whole seconds during a break", () => {
    expect(breakElapsedText("break", tick("break", 12.9))).toBe("12 s");
  });

  it("shows nothing otherwise, including a stale tick", () => {
    expect(breakElapsedText("rest_pre", tick("rest_pre", null))).toBe("");
    expect(breakElapsedText("break", tick("plan", 3))).toBe("");
    expect(breakElapsedText("break", null)).toBe("");
  });
});
