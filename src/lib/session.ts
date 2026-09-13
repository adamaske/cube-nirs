// The transport adapter: the same stores app/web/src/lib/ws.js exposed
// (state, tick, connected, events), fed by Tauri events instead of a
// WebSocket. Components render from these and nothing else.

import { writable } from "svelte/store";
import { sessionAbort, sessionAdvance, sessionDnf, sessionSnapshot } from "./ipc/commands";
import { EVENTS, listenTo } from "./ipc/events";
import {
  idleSnapshot,
  type AdvanceSource,
  type CommandReply,
  type DnfPayload,
  type EndedPayload,
  type Marker,
  type RejectedPayload,
  type Snapshot,
  type Tick,
} from "./types/session";

export type LogKind = "marker" | "rejected" | "dnf" | "ended";

export interface LogEntry {
  t: string;
  kind: LogKind;
  text: string;
}

export type LogLine = Omit<LogEntry, "t">;

export const state = writable<Snapshot>(idleSnapshot());
export const tick = writable<Tick | null>(null);
export const connected = writable(false);
export const events = writable<LogEntry[]>([]);

export const LOG_CAP = 200;

export const markerLine = (m: Marker): LogLine => ({
  kind: "marker",
  text: `marker ${m.code} ${m.name}`,
});

export const rejectedLine = (r: RejectedPayload): LogLine => ({
  kind: "rejected",
  text: `${r.command} rejected: ${r.reason}`,
});

export const dnfLine = (d: DnfPayload): LogLine => ({
  kind: "dnf",
  text: `trial ${d.trial} flagged DNF`,
});

export const endedLine = (e: EndedPayload): LogLine => ({
  kind: "ended",
  text: e.error
    ? `session ended with error: ${e.error}`
    : e.completed
      ? "session completed"
      : "session aborted",
});

/** A tick belongs to the state it was emitted in; drop it on a transition. */
export function tickAfterState(current: Tick | null, next: Snapshot): Tick | null {
  return current && current.state === next.state ? current : null;
}

/** Append, keeping the newest LOG_CAP entries. */
export function appendLog(log: LogEntry[], entry: LogEntry): LogEntry[] {
  return [...log.slice(-(LOG_CAP - 1)), entry];
}

function log(line: LogLine): void {
  const t = new Date().toLocaleTimeString();
  events.update((l) => appendLog(l, { t, ...line }));
}

/** Subscribe, then seed from session_snapshot. Returns the disconnect function. */
export async function connect(): Promise<() => void> {
  const unlisten = await Promise.all([
    listenTo(EVENTS.sessionState, (s) => {
      state.set(s);
      tick.update((t) => tickAfterState(t, s));
    }),
    listenTo(EVENTS.sessionTick, (t) => tick.set(t)),
    listenTo(EVENTS.sessionMarker, (m) => log(markerLine(m))),
    listenTo(EVENTS.sessionCommandRejected, (r) => log(rejectedLine(r))),
    listenTo(EVENTS.sessionDnfFlagged, (d) => log(dnfLine(d))),
    listenTo(EVENTS.sessionEnded, (e) => log(endedLine(e))),
  ]);
  state.set(await sessionSnapshot());
  connected.set(true);
  return () => {
    unlisten.forEach((u) => u());
    connected.set(false);
  };
}

export const advance = (fromState: string, source: AdvanceSource): Promise<CommandReply> =>
  sessionAdvance(fromState, source);
export const dnf = (): Promise<CommandReply> => sessionDnf();
export const abort = (): Promise<CommandReply> => sessionAbort();
