// What the subject display may show and when the subject may advance.

import type { AdvanceMode, SessionStateName, Tick } from "../lib/types/session";

export const SUBJECT_ADVANCE_STATES: SessionStateName[] = ["plan", "solve", "break"];

export const SUBJECT_BUTTON_LABELS: Partial<Record<SessionStateName, string>> = {
  plan: "PRESS AT FIRST TURN",
  solve: "PRESS WHEN CUBE IS DOWN",
  break: "START NEXT TRIAL",
};

/** The subject's button and Space key work only in subject/both mode, in plan/solve/break. */
export function subjectCanAdvance(mode: AdvanceMode, state: SessionStateName): boolean {
  return (mode === "subject" || mode === "both") && SUBJECT_ADVANCE_STATES.includes(state);
}

/** Whole seconds during a break; nothing in any other state (no numbers during trials). */
export function breakElapsedText(state: SessionStateName, tick: Tick | null): string {
  if (state !== "break" || tick?.state !== "break" || tick.elapsed == null) return "";
  return `${Math.floor(tick.elapsed)} s`;
}
