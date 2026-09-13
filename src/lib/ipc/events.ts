// Typed mirror of the backend event registry (src-tauri/src/events.rs).
// Subscribe with listenTo(EVENTS.x, handler); a Rust test pins this table
// to AppEvent::topic(), so a renamed event fails `cargo test`.

import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  DnfPayload,
  EndedPayload,
  Marker,
  RejectedPayload,
  Snapshot,
  Tick,
  TrialCompletedPayload,
} from "../types/session";

export const EVENTS = {
  sessionState: "session-state",
  sessionTick: "session-tick",
  sessionMarker: "session-marker",
  sessionCommandRejected: "session-command-rejected",
  sessionDnfFlagged: "session-dnf-flagged",
  sessionTrialCompleted: "session-trial-completed",
  sessionEnded: "session-ended",
  appCloseBlocked: "app-close-blocked",
} as const;

export interface EventPayloads {
  "session-state": Snapshot;
  "session-tick": Tick;
  "session-marker": Marker;
  "session-command-rejected": RejectedPayload;
  "session-dnf-flagged": DnfPayload;
  "session-trial-completed": TrialCompletedPayload;
  "session-ended": EndedPayload;
  "app-close-blocked": null;
}

export type EventTopic = keyof EventPayloads;

// Every EVENTS value is a topic with a payload type.
const _topicsAreTyped: Record<string, EventTopic> = EVENTS;
void _topicsAreTyped;

/** `listen` with the payload type resolved from the topic. */
export async function listenTo<K extends EventTopic>(
  topic: K,
  handler: (payload: EventPayloads[K]) => void
): Promise<UnlistenFn> {
  return listen<EventPayloads[K]>(topic, (event) => handler(event.payload));
}
