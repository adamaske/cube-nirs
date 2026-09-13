// Typed wrappers around `invoke`, one per command registered in
// src-tauri/src/lib.rs. A failure is shown as a toast and re-thrown.

import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { toasts } from "../toasts.svelte";
import type {
  AdvanceMode,
  AdvanceSource,
  AudioStatus,
  CommandReply,
  LslStatus,
  MonitorInfo,
  ProjectDirInfo,
  SavedConfig,
  SessionConfig,
  SessionLog,
  SessionsList,
  Snapshot,
  SubjectWindowStatus,
} from "../types/session";

/** The sentence inside an IPC error, whatever shape it arrived in. */
export function formatIpcError(err: unknown): string {
  if (err == null) return "Unknown error";
  if (typeof err === "string") return err;
  if (err instanceof Error) return err.message;
  if (typeof err === "object") {
    const keys = Object.keys(err as Record<string, unknown>);
    if (keys.length === 1) {
      const inner = (err as Record<string, unknown>)[keys[0]];
      if (typeof inner === "string") return inner;
    }
    try {
      return JSON.stringify(err);
    } catch {
      return String(err);
    }
  }
  return String(err);
}

async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await tauriInvoke<T>(command, args);
  } catch (err) {
    console.error(`[ipc] ${command} failed:`, err);
    toasts.error(formatIpcError(err));
    throw err;
  }
}

export const projectDirGet = () => invoke<ProjectDirInfo>("project_dir_get");
export const projectDirSet = (path: string) => invoke<ProjectDirInfo>("project_dir_set", { path });
export const configGet = () => invoke<SavedConfig>("config_get");
export const configSet = (config: SessionConfig, advance_mode: AdvanceMode) =>
  invoke<SavedConfig>("config_set", { config, advance_mode });
export const nextSessionNumber = (subject: number) =>
  invoke<number>("next_session_number", { subject });
export const lslStatus = () => invoke<LslStatus>("lsl_status");
export const audioStatus = () => invoke<AudioStatus>("audio_status");
export const sessionStart = (config: SessionConfig, advance_mode: AdvanceMode) =>
  invoke<Snapshot>("session_start", { config, advance_mode });
export const sessionAdvance = (from_state: string, source: AdvanceSource) =>
  invoke<CommandReply>("session_advance", { from_state, source });
export const sessionDnf = () => invoke<CommandReply>("session_dnf");
export const sessionAbort = () => invoke<CommandReply>("session_abort");
export const sessionSnapshot = () => invoke<Snapshot>("session_snapshot");
export const sessionsList = () => invoke<SessionsList>("sessions_list");
export const sessionLog = (base: string) => invoke<SessionLog>("session_log", { base });
export const monitorsList = () => invoke<MonitorInfo[]>("monitors_list");
export const subjectWindowShow = (monitor: number | null) =>
  invoke<SubjectWindowStatus>("subject_window_show", { monitor });
export const subjectWindowHide = () => invoke<SubjectWindowStatus>("subject_window_hide");
export const appQuit = () => invoke<void>("app_quit");
