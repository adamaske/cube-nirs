import type { SessionStateName } from "../lib/types/session";

export const STATE_LABELS: Record<SessionStateName, string> = {
  idle: "IDLE",
  configured: "READY — scramble the cube",
  rest_pre: "REST (pre)",
  plan: "PLAN",
  solve: "SOLVE",
  rest_post: "REST (post)",
  break: "BREAK — scramble for next trial",
  done: "SESSION COMPLETE",
  aborted: "ABORTED",
};

export const ADVANCE_LABELS: Partial<Record<SessionStateName, string>> = {
  configured: "START SESSION (Aurora recording?)",
  plan: "ADVANCE — first turn made",
  solve: "ADVANCE — cube is down",
  break: "ADVANCE — start next trial",
};

export const SELF_PACED: SessionStateName[] = ["configured", "plan", "solve", "break"];

export function isLive(state: SessionStateName): boolean {
  return !["idle", "done", "aborted"].includes(state);
}

/** A number with `digits` decimals, or an em dash when there is none. */
export function fmt(x: number | string | null | undefined, digits = 1): string {
  return x == null || x === "" ? "—" : Number(x).toFixed(digits);
}
