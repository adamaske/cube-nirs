// Mirrors of the Rust DTOs (src-tauri/src/session/mod.rs, state.rs,
// commands.rs, beeper.rs, events.rs, subject_window.rs).

export type SessionStateName =
  | "idle"
  | "configured"
  | "rest_pre"
  | "plan"
  | "solve"
  | "rest_post"
  | "break"
  | "done"
  | "aborted";

export type AdvanceMode = "experimenter" | "subject" | "both";
export type AdvanceSource = "experimenter" | "subject";

export interface SessionConfig {
  subject: number;
  session: number;
  trials: number;
  rest_pre: number;
  rest_post: number;
  scramble_len: number;
  seed: number | null;
  stream_name: string;
  stream_type: string;
  source_id: string;
  no_lsl: boolean;
  no_beep: boolean;
  comment: string;
}

export const DEFAULT_CONFIG: SessionConfig = {
  subject: 1,
  session: 1,
  trials: 5,
  rest_pre: 20,
  rest_post: 45,
  scramble_len: 20,
  seed: null,
  stream_name: "Trigger",
  stream_type: "Markers",
  source_id: "cube-nirs",
  no_lsl: false,
  no_beep: false,
  comment: "",
};

export interface TrialRecord {
  trial: number;
  scramble: string;
  dnf: boolean;
  t_rest_pre: number;
  t_plan: number;
  t_solve: number;
  t_rest_post: number;
  plan_s: number;
  solve_s: number;
  /** Absent on the last trial. */
  break_s?: number;
}

export interface Marker {
  code: number;
  name: string;
  t_wall: number;
  t_lsl: number | null;
}

export interface Snapshot {
  state: SessionStateName;
  trial: number;
  trials_planned: number;
  scramble: string;
  dnf_pending: boolean;
  config: SessionConfig | null;
  results: TrialRecord[];
  base: string;
  started: string;
  completed: boolean;
  error: string | null;
  advance_mode: AdvanceMode;
}

export function idleSnapshot(advance_mode: AdvanceMode = "both"): Snapshot {
  return {
    state: "idle",
    trial: 0,
    trials_planned: 0,
    scramble: "",
    dnf_pending: false,
    config: null,
    results: [],
    base: "",
    started: "",
    completed: false,
    error: null,
    advance_mode,
  };
}

export interface Tick {
  state: SessionStateName;
  trial: number;
  remaining: number | null;
  elapsed: number | null;
}

export interface CommandReply {
  accepted: boolean;
  reason: string;
}

export interface SavedConfig {
  config: SessionConfig;
  advance_mode: AdvanceMode;
}

export interface ProjectDirInfo {
  path: string | null;
  writable: boolean;
  error: string | null;
}

export interface LslStatus {
  available: boolean;
  error: string | null;
}

export type AudioDevice = "opening" | "ready" | "missing";

export interface AudioStatus {
  device: AudioDevice | null;
}

/** One CSV row keyed by header; every value is the cell text. */
export type CsvRow = Record<string, string>;

export interface SessionsList {
  sessions: CsvRow[];
  solves: CsvRow[];
}

export interface SessionLog {
  subject: number;
  session: number;
  started: string;
  params: SessionConfig;
  seed: number;
  stream: { name: string; type: string; source_id: string };
  triggers: Record<string, string>;
  markers: Marker[];
  trials: TrialRecord[];
  completed: boolean;
  ended?: string;
}

export interface MonitorInfo {
  index: number;
  name: string;
  is_primary: boolean;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface SubjectWindowStatus {
  visible: boolean;
  monitor: number | null;
  note: string | null;
}

export interface RejectedPayload {
  command: string;
  reason: string;
}

export interface DnfPayload {
  trial: number;
}

export interface TrialCompletedPayload {
  trial: TrialRecord;
}

export interface EndedPayload {
  completed: boolean;
  error: string | null;
}
