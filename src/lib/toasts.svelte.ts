// Global toast notifications, rendered once by <Toasts /> in App.svelte.
//   toasts.error("...")  sticky until dismissed
//   toasts.info("...")   auto-dismisses after 6 s

export type ToastKind = "error" | "info";

export interface Toast {
  id: number;
  kind: ToastKind;
  message: string;
}

const DEFAULT_TIMEOUT_MS = 6000;
const TOAST_CAP = 6;

class ToastStore {
  items = $state<Toast[]>([]);
  #nextId = 1;

  show(kind: ToastKind, message: string): void {
    if (this.items.some((t) => t.message === message)) return;
    const capped = this.items.length >= TOAST_CAP ? this.items.slice(1) : this.items;
    const id = this.#nextId++;
    this.items = [...capped, { id, kind, message }];
    if (kind !== "error") setTimeout(() => this.dismiss(id), DEFAULT_TIMEOUT_MS);
  }

  error(message: string): void {
    this.show("error", message);
  }

  info(message: string): void {
    this.show("info", message);
  }

  dismiss(id: number): void {
    this.items = this.items.filter((t) => t.id !== id);
  }
}

export const toasts = new ToastStore();
