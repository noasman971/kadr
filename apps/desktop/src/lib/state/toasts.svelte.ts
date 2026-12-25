// Notifications shown at the bottom of the preview (docs/ux.md, "Notifications").
// At most three at once; each disappears after a few seconds, longer when it
// offers an action.

export type ToastTone = "success" | "info" | "error";

export interface ToastAction {
  label: string;
  run: () => void;
  /** Whether the action still makes sense (read reactively: the button hides once it does not). */
  isAvailable?: () => boolean;
}

export interface Toast {
  id: number;
  tone: ToastTone;
  message: string;
  details?: string;
  action?: ToastAction;
  /** A new toast replaces a visible one of the same group (undo and redo, say). */
  group?: string;
}

const MAXIMUM_VISIBLE_TOASTS = 3;
const PLAIN_TOAST_DURATION_IN_MILLISECONDS = 5_000;
const TOAST_WITH_ACTION_DURATION_IN_MILLISECONDS = 8_000;
const ERROR_TOAST_DURATION_IN_MILLISECONDS = 10_000;

class Toasts {
  visible = $state<Toast[]>([]);
  private nextId = 1;

  show(toast: Omit<Toast, "id">): void {
    const id = this.nextId++;
    const others = toast.group ? this.visible.filter((visible) => visible.group !== toast.group) : this.visible;
    this.visible = [...others, { ...toast, id }].slice(-MAXIMUM_VISIBLE_TOASTS);
    const duration =
      toast.tone === "error"
        ? ERROR_TOAST_DURATION_IN_MILLISECONDS
        : toast.action
          ? TOAST_WITH_ACTION_DURATION_IN_MILLISECONDS
          : PLAIN_TOAST_DURATION_IN_MILLISECONDS;
    window.setTimeout(() => this.dismiss(id), duration);
  }

  dismiss(id: number): void {
    this.visible = this.visible.filter((toast) => toast.id !== id);
  }

  /** Takes away what is no longer true. */
  dismissGroup(group: string): void {
    this.visible = this.visible.filter((toast) => toast.group !== group);
  }
}

export const toasts = new Toasts();
