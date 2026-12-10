import { describe, expect, it } from "vitest";

import type { TrackView } from "../api/types";
import { muteAllStateOf } from "./muteAll";

function track(id: number, hasSound: boolean, isMuted: boolean): TrackView {
  return {
    id,
    kind: hasSound ? "audio" : "video",
    name: `Track ${id}`,
    isMuted,
    hasSound,
    isHidden: false,
    subtitleStyle: null,
    clips: [],
  };
}

describe("muteAllStateOf", () => {
  it("is all muted only when every track with sound is", () => {
    expect(muteAllStateOf([track(1, true, true), track(2, false, false)])).toEqual({ hasSound: true, isAllMuted: true });
    expect(muteAllStateOf([track(1, true, true), track(2, true, false)])).toEqual({ hasSound: true, isAllMuted: false });
  });

  it("has nothing to mute without sound", () => {
    expect(muteAllStateOf([track(1, false, true)])).toEqual({ hasSound: false, isAllMuted: false });
    expect(muteAllStateOf([])).toEqual({ hasSound: false, isAllMuted: false });
  });
});
