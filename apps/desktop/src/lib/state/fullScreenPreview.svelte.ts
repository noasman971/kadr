// The preview in full screen (docs/ux.md, "Watch and move around"): the preview
// panel covers the whole window, and the window covers the whole screen. F or
// the transport bar's button switches it, Escape leaves it.

import { getCurrentWindow } from "@tauri-apps/api/window";

class FullScreenPreview {
  /** Whether the preview covers the window. */
  isOn = $state(false);

  toggle(): void {
    void this.set(!this.isOn);
  }

  leave(): void {
    void this.set(false);
  }

  private async set(isOn: boolean): Promise<void> {
    if (isOn === this.isOn) {
      return;
    }
    this.isOn = isOn;
    try {
      await getCurrentWindow().setFullscreen(isOn);
    } catch {
      // Without the window's full screen, the preview still covers the window.
    }
  }
}

export const fullScreenPreview = new FullScreenPreview();
