// Keyboard shortcuts for both windows: Space = advance, d = DNF (control
// panel only). Auto-repeat and keys typed into form fields are ignored.

export type KeyAction = "advance" | "dnf" | null;
export type WindowKind = "main" | "subject";

export interface KeyLike {
  code: string;
  key: string;
  repeat: boolean;
  target: EventTarget | null;
}

const TYPING_TAGS = ["INPUT", "TEXTAREA", "SELECT"];

export function isTypingTarget(target: EventTarget | null): boolean {
  const tag = (target as { tagName?: unknown } | null)?.tagName;
  return typeof tag === "string" && TYPING_TAGS.includes(tag);
}

export function keyAction(e: KeyLike, window: WindowKind): KeyAction {
  if (e.repeat || isTypingTarget(e.target)) return null;
  if (e.code === "Space") return "advance";
  if (window === "main" && e.key.toLowerCase() === "d") return "dnf";
  return null;
}
