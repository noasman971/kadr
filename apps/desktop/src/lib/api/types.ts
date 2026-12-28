// The shapes the Rust back end sends and accepts. They mirror
// `src-tauri/src/project_view.rs`, `editing.rs` and `command_error.rs`: change
// both sides together.
//
// Times are integer ticks: 705 600 000 per second (see `lib/time/ticks.ts`).

export type MediaKind = "video" | "audio" | "image";
export type TrackKind = "video" | "audio" | "subtitle";
/** `freezeFrame`: one picture of a video, held (decision record 0097). */
export type ClipKind = "video" | "audio" | "image" | "freezeFrame" | "text" | "subtitle";
export type TextAlignment = "left" | "center" | "right";

export interface SettingsView {
  canvasWidth: number;
  canvasHeight: number;
  frameRateNumerator: number;
  frameRateDenominator: number;
  audioSampleRate: number;
  /** `#RRGGBBAA`. */
  backgroundColor: string;
}

export interface MediaView {
  id: number;
  name: string;
  filePath: string;
  kind: MediaKind;
  durationTicks: number | null;
  width: number | null;
  height: number | null;
  hasPicture: boolean;
  hasSound: boolean;
  useCount: number;
  isMissing: boolean;
}

/** A value that may be animated (`project_view.rs`). */
export interface PropertyView {
  /** The value when it is not animated. */
  value: number;
  /** Sorted by time; empty when the value is constant. */
  keyframes: KeyframeView[];
}

/** How a value travels from a keyframe to the next (`editing/keyframes.rs`). */
export type KeyframeCurve =
  | { type: "linear" }
  | { type: "easeIn" }
  | { type: "easeOut" }
  | { type: "easeInOut" }
  | { type: "hold" }
  /** CSS-like `cubic-bezier(x1, y1, x2, y2)`; every number from 0 to 1. */
  | { type: "bezier"; x1: number; y1: number; x2: number; y2: number };

export interface KeyframeView {
  /** From the clip's start. */
  offsetTicks: number;
  /** In the value's own unit (multiplier, pixels from the centre, degrees). */
  value: number;
  /** To the next keyframe. */
  curve: KeyframeCurve;
}

/** Why a video gets a proxy (`kadr_engine::proxies::proxy_need_of`, decision record 0055). */
export type ProxyReason = "largePicture" | "slowToDecode" | "highBitRate";

/** A video's proxy, as `proxy_jobs.rs` sends it; `reason` is `null` when the user asked for it. */
export type ProxyState =
  | { state: "queued"; reason: ProxyReason | null }
  | { state: "making"; reason: ProxyReason | null; fraction: number }
  | { state: "ready"; width: number; height: number }
  | { state: "stopped" }
  | { state: "failed"; details: string };

/**
 * What a preview frame is for (`media_workers.rs`): the frame under the playhead, a
 * quick picture near it while it is dragged, or one of playback's next frames.
 */
export type PreviewFrameKind = "still" | "quickStill" | "playback";

/** The `proxy-changed` event: one video's proxy, `null` when it has none. */
export interface ProxyStatus {
  /** The video, as `MediaView.filePath` names it. */
  filePath: string;
  proxy: ProxyState | null;
}

export interface ProxyOverview {
  /** Heavy videos get proxies automatically, and the preview uses them. */
  isAutomatic: boolean;
  cacheSizeInBytes: number;
  cacheFolder: string;
  statuses: ProxyStatus[];
}

export interface ProxyCacheCleared {
  freedBytes: number;
  overview: ProxyOverview;
}

export interface CropView {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface TextView {
  text: string;
  fontFamily: string;
  fontSize: number;
  color: string;
  alignment: TextAlignment;
  isBold: boolean;
  isItalic: boolean;
  isUnderlined: boolean;
  /** How the letters are shown; the words stay as typed. */
  letterCase: LetterCase;
  /** Extra space between letters, in canvas pixels. */
  letterSpacing: number;
  /** Distance between lines, as a multiple of the usual one. */
  lineSpacing: number;
  outline: TextOutlineView | null;
  shadow: TextShadowView | null;
  glow: TextGlowView | null;
  background: TextBackgroundView | null;
}

/** How a text's letters are shown (`title_style_settings.rs`). */
export type LetterCase = "asTyped" | "uppercase" | "lowercase" | "titleCase";

/** A title's outline. Colours are `#RRGGBBAA`, lengths canvas pixels. */
export interface TextOutlineView {
  color: string;
  width: number;
}

/** A shadow (titles and subtitle tracks). */
export interface TextShadowView {
  color: string;
  /** Right positive. */
  offsetX: number;
  /** Down positive. */
  offsetY: number;
  softness: number;
}

/** A soft light around the letters (titles and subtitle tracks). */
export interface TextGlowView {
  color: string;
  radius: number;
  /** 0 to 1. */
  strength: number;
}

/** A box behind a title's lines. */
export interface TextBackgroundView {
  color: string;
  padding: number;
  cornerRadius: number;
}

/**
 * A change to one effect: `{ enabled: false }` removes it; other settings
 * change it, turning it on (with defaults suited to the size) when it was off.
 */
export type EffectChange<View> = Partial<View> & { enabled?: boolean };

/** The effects of a title's style, by name. */
export interface TextEffectViews {
  outline: TextOutlineView;
  shadow: TextShadowView;
  glow: TextGlowView;
  background: TextBackgroundView;
}

export type TextEffectName = keyof TextEffectViews;

export interface ColorAdjustmentView {
  effectId: number;
  isEnabled: boolean;
  exposure: number;
  contrast: number;
  saturation: number;
  temperature: number;
  /** −1 greener to 1 more magenta. */
  tint: number;
  /** −180 to 180 degrees around the colour wheel. */
  hue: number;
  /** −1 darker to 1 brighter light tones. */
  highlights: number;
  /** −1 darker to 1 brighter dark tones. */
  shadows: number;
}

/** How a clip's colours combine with what is below (decision record 0105). */
export type BlendModeName =
  | "normal"
  | "multiply"
  | "screen"
  | "overlay"
  | "add"
  | "darken"
  | "lighten"
  | "softLight"
  | "difference";

export type BackgroundFillKind = "none" | "blurredCopy" | "color";

/** What fills the canvas behind a clip (decision record 0106). */
export interface BackgroundFillView {
  kind: Exclude<BackgroundFillKind, "none">;
  /** 0 to 1, for a blurred copy. */
  blurStrength: number | null;
  /** `#RRGGBB`, for a colour. */
  color: string | null;
}

/** A clip's chroma key (decision record 0107). */
export interface ChromaKeyView {
  effectId: number;
  isEnabled: boolean;
  /** `#RRGGBB`: the colour made transparent. */
  keyColor: string;
  /** 0 to 1. */
  similarity: number;
  /** 0 to 1. */
  softness: number;
  /** 0 to 1. */
  spillSuppression: number;
}

export interface VignetteView {
  /** 0 to 1: how dark the corners get. */
  amount: number;
  /** 0 (a sharp ring) to 1 (gradual). */
  softness: number;
}

/** The first colour LUT of a clip (`project_view.rs`). */
export interface ColorLutView {
  effectId: number;
  isEnabled: boolean;
  /** The `.cube` file. */
  filePath: string;
  fileName: string;
  /** 0 (no look) to 1 (the full look). */
  strength: number;
  /** The file has gone: the clip is drawn without its look. */
  isMissing: boolean;
}

/** What *On every clip* gives the other clips: the colour settings, the look, or the background fill. */
export type CopiedSetting = "color" | "look" | "background";

export type BlurStyleChoice = "blur" | "pixels" | "mask";
export type BlurShapeChoice = "ellipse" | "rectangle";
export type Confidence = "confident" | "uncertain" | "lost";

/** What the inspector shows and changes about a tracked blur (`editing/blur_settings.rs`). */
export interface BlurSettings {
  style: BlurStyleChoice;
  /** Blur radius or square size, in source pixels. */
  strength: number;
  /** `#RRGGBB`, for the mask. */
  maskColor: string;
  shape: BlurShapeChoice;
  marginInPercent: number;
}

/** A stretch where a blur's tracker was not sure (or a stabilisation could not follow the camera), on the timeline. */
export interface UnsureRangeView {
  startTicks: number;
  /** Excluded. */
  endTicks: number;
  confidence: Exclude<Confidence, "confident">;
  /**
   * Which of its frames a blur never analysed (shown since by a transition or
   * a longer clip), lost whatever the tracker said: none, part (the tracker's
   * own unsure stretch with them beside it, listed as one) or all. Always
   * "none" for a stabilisation's stretches.
   */
  framesNeverAnalysed: "none" | "part" | "all";
}

export interface TrackedBlurView {
  effectId: number;
  isEnabled: boolean;
  settings: BlurSettings;
  correctionCount: number;
  unsureRanges: UnsureRangeView[];
  /** The boxes placed by hand the clip shows, in timeline order (decision record 0130). */
  handPlacedBoxes: HandPlacedBoxView[];
  /** Where the blur hides nothing, on the timeline. */
  offRanges: TimelineRangeView[];
}

/** A box placed by hand on one frame of a tracked blur. */
export interface HandPlacedBoxView {
  /** Where its frame starts on the timeline. */
  timeTicks: number;
}

/** A stretch of the timeline, its end excluded. */
export interface TimelineRangeView {
  startTicks: number;
  endTicks: number;
}

/** A box in the source video's pixels. */
export interface SourceRegion {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface BlurBoxView {
  effectId: number;
  isEnabled: boolean;
  shape: BlurShapeChoice;
  region: SourceRegion;
  hiddenArea: SourceRegion;
  confidence: Confidence;
  /** Placed by hand on this frame. */
  isHandPlaced: boolean;
  /** `false` where the blur hides nothing (a stretch without blur). */
  isHidingHere: boolean;
}

/** Where a title's picture is on the canvas at one moment (`title_overlay.rs`, decision record 0150). */
export interface TitleOverlay {
  clipId: number;
  /** Its picture's size (its words, their effects and a margin), before its own scale. */
  pictureWidth: number;
  pictureHeight: number;
  /** Picture pixels to canvas pixels, in SVG's `matrix(a, b, c, d, e, f)` order. */
  pictureToCanvas: [number, number, number, number, number, number];
  /** Left, top, right, bottom on the canvas of its own place, without its animation. */
  restingBounds: [number, number, number, number];
}

/** What the preview draws on top of a clip at one moment (`blur_overlay.rs`). */
export interface ClipOverlay {
  clipId: number;
  sourceWidth: number;
  sourceHeight: number;
  sourceTimeTicks: number;
  /** Source pixels to canvas pixels, in SVG's `matrix(a, b, c, d, e, f)` order. */
  sourceToCanvas: [number, number, number, number, number, number];
  /** Left, top, right, bottom of the visible part of the source. */
  visibleSource: [number, number, number, number];
  /** Left, top, right, bottom on the canvas of its own place, without a transition's motion nor a stabilisation's. */
  restingBounds: [number, number, number, number];
  /** The shortest side a box may have to be followed, in source pixels. */
  minimumRegionSide: number;
  blurBoxes: BlurBoxView[];
}

/** What a running analysis reports (`tracking_job.rs`). */
export type TrackingEvent =
  | { type: "progress"; analysedFrameCount: number; totalFrameCount: number; elapsedSeconds: number }
  | {
      type: "finished";
      view: ProjectView;
      clipId: number;
      effectId: number;
      isCorrection: boolean;
      uncertainRangeCount: number;
      lostRangeCount: number;
    }
  | { type: "failed"; code: ErrorCode; details: string }
  | { type: "cancelled" };

/** A clip's stabilisation (`project_view.rs`); the camera path itself stays in the back end. */
export interface StabilizationView {
  effectId: number;
  isEnabled: boolean;
  smoothingInSeconds: number;
  /** The enlargement hiding the moving edges (1 = none). */
  zoomFactor: number;
  /** False when the clip shows frames the analysis did not cover (made longer since). */
  coversClip: boolean;
  /** Where the camera's motion could not be followed. */
  unmeasuredRanges: UnsureRangeView[];
}

/** The smoothing range of a stabilisation, in seconds (`Stabilization` in kadr-core). */
export const STABILIZATION_SMOOTHING_RANGE = { minimum: 0.1, maximum: 10, default: 0.5 } as const;

/** What a running stabilisation analysis reports (`stabilization_job.rs`). */
export type StabilizationEvent =
  | { type: "progress"; analysedFrameCount: number; totalFrameCount: number; elapsedSeconds: number }
  | {
      type: "finished";
      view: ProjectView;
      clipId: number;
      effectId: number;
      isNew: boolean;
      zoomFactor: number;
      unmeasuredFrameCount: number;
    }
  | { type: "failed"; code: ErrorCode; details: string }
  | { type: "cancelled" };

/** Which way a clip plays (phase 8q). */
export type ClipDirection = "forward" | "reversed" | "reversedWithoutSound";

/** How a speed goes from a point of a speed curve to the next. */
export type SpeedCurveShape = "linear" | "easeIn" | "easeOut" | "easeInOut" | "hold";

/** A ready-made speed curve. */
export type SpeedPreset = "montage" | "hero" | "bullet" | "flashIn" | "flashOut";

export interface SpeedPointView {
  timeInClipTicks: number;
  /** From 0 (the clip's start) to 1 (its end). */
  position: number;
  speed: number;
  curve: SpeedCurveShape;
}

/** A clip's speed curve: its points inside the clip, with one at each end. */
export interface SpeedCurveView {
  points: SpeedPointView[];
  slowest: number;
  fastest: number;
}

export interface ClipView {
  id: number;
  trackId: number;
  kind: ClipKind;
  name: string;
  startTicks: number;
  durationTicks: number;
  mediaId: number | null;
  sourceStartTicks: number | null;
  sourceEndTicks: number | null;
  sourceDurationTicks: number | null;
  /** 1 for a clip following a speed curve (see `speedCurve`). */
  speed: number;
  direction: ClipDirection;
  speedCurve: SpeedCurveView | null;
  /**
   * For a clip played backwards or along a speed curve: moments along it with
   * the moment of the file shown then, `[time in the clip, file time]` in ticks,
   * to interpolate between (`sourceTicksAt`).
   */
  sourceTimeMap: Array<[number, number]> | null;
  /** Whether its sound keeps its pitch at that speed; `false`: it rises and falls with it, like a tape (decision record 0111). */
  keepsPitch: boolean;
  hasPicture: boolean;
  hasSound: boolean;
  volume: PropertyView;
  /** How its sound rises at its start and falls at its end (0: no fade); a shorter clip plays them shortened. */
  soundFades: SoundFadesView;
  /** Its sound effects, in the order the sound goes through them (decision record 0110). */
  soundEffects: SoundEffectView[];
  /** The beat markers it plays, if its beats were found (decision record 0112). */
  beats: BeatsView | null;
  opacity: PropertyView;
  positionX: PropertyView;
  positionY: PropertyView;
  scale: PropertyView;
  rotation: PropertyView;
  crop: CropView;
  /** Mirrored left to right; the crop and blurs stay on the same part of the picture. */
  isFlippedHorizontally: boolean;
  /** Mirrored top to bottom. */
  isFlippedVertically: boolean;
  text: TextView | null;
  /** The words of a subtitle cue (line breaks, `<i>`, `<b>`); its look is its track's `subtitleStyle`. */
  cueText: string | null;
  colorAdjustment: ColorAdjustmentView | null;
  colorLut: ColorLutView | null;
  blendMode: BlendModeName;
  backgroundFill: BackgroundFillView | null;
  chromaKey: ChromaKeyView | null;
  /** Sharpening amount (0 to 1), `null` when not sharpened. */
  sharpen: number | null;
  vignette: VignetteView | null;
  trackedBlurs: TrackedBlurView[];
  stabilization: StabilizationView | null;
  effectCount: number;
  /** The transitions at the clip's edges. */
  transitions: ClipTransitionsView;
  /** How a title appears and disappears; `null` for other clips. */
  textAnimations: TextAnimationsView | null;
}

/** A sound effect's settings (`sound_view.rs`); a cut of `null` is off. */
export type SoundEffectSettings =
  | {
      kind: "equalizer";
      lowCutHertz: number | null;
      lowGainDecibels: number;
      lowFrequencyHertz: number;
      midGainDecibels: number;
      midFrequencyHertz: number;
      highGainDecibels: number;
      highFrequencyHertz: number;
      highCutHertz: number | null;
    }
  | { kind: "echo"; delaySeconds: number; feedback: number; volume: number }
  | { kind: "reverb"; roomSize: number; damping: number; mix: number }
  | { kind: "pitchShift"; semitones: number };

/** The kinds of sound effect. */
export type SoundEffectKind = SoundEffectSettings["kind"];

/** One sound effect of a clip; turned off, it is kept but not heard. */
export type SoundEffectView = SoundEffectSettings & { effectId: number; isEnabled: boolean };

/**
 * The settings of one sound effect that change (`SoundEffectChanges`): the
 * others keep their value in the project (their defaults for a new effect). A
 * cut of 0 turns it off.
 */
export type SoundEffectChanges =
  | {
      kind: "equalizer";
      lowCutHertz?: number;
      lowGainDecibels?: number;
      lowFrequencyHertz?: number;
      midGainDecibels?: number;
      midFrequencyHertz?: number;
      highGainDecibels?: number;
      highFrequencyHertz?: number;
      highCutHertz?: number;
    }
  | { kind: "echo"; delaySeconds?: number; feedback?: number; volume?: number }
  | { kind: "reverb"; roomSize?: number; damping?: number; mix?: number }
  | { kind: "pitchShift"; semitones?: number };

/** The voice presets (`VoicePresetChoice`). */
export type VoicePresetChoice = "deeper" | "higher" | "robot" | "telephone" | "radio";

/** The beat markers a clip plays (`sound_view.rs`, decision record 0112). */
export interface BeatsView {
  /** The tempo as the clip plays it, in beats per minute; `null` without a steady tempo. */
  tempoBpm: number | null;
  /** Where each beat falls on the timeline, in order. */
  beatTicks: number[];
  /** How marked each beat is, from 0 to 1, in the same order. */
  strengths: number[];
}

/** How a clip's sound fades in and out (`project_view.rs`, decision record 0085). */
export interface SoundFadesView {
  fadeInTicks: number;
  fadeOutTicks: number;
}

/** One clip's loudness (`loudness_jobs.rs`, decision record 0086). */
export interface ClipLoudnessView {
  clipId: number;
  /** Integrated loudness in LUFS with the clip's volume and fades; `null` when silent. */
  loudnessLufs: number | null;
  /** After normalising: what the volume was multiplied by. */
  volumeFactor: number | null;
  /** After normalising: the loudness now. */
  loudnessAfterLufs: number | null;
  /** After normalising: the volume reached its maximum (400 %) before the target. */
  isLimitedByMaximumVolume: boolean;
}

/** The answer to a loudness measure or normalisation. */
export interface LoudnessReport {
  clips: ClipLoudnessView[];
  /** After normalising: how many clips changed volume. */
  changedClipCount: number;
}

/** The answer to a normalisation: the project after it, and each clip's loudness. */
export interface NormalizeLoudnessResponse {
  view: ProjectView;
  report: LoudnessReport;
}

/** How a title appears; it disappears the same way backwards. */
export type TextAnimationKind =
  | "fade"
  | "slide"
  | "pop"
  | "typeOn"
  | "cursorTyping"
  | "wordByWord"
  | "wordPop"
  | "riseByLetter"
  | "dropByLetter"
  | "waveIn"
  | "bounceByLetter"
  | "blurByLetter"
  | "blurIn"
  | "zoomIn"
  | "zoomOut"
  | "lineReveal"
  | "wipe"
  | "elasticSlide"
  | "stretch"
  | "trackingExpand"
  | "rotateIn"
  | "flip"
  | "swing"
  | "spinIn"
  | "stamp"
  | "randomLetters"
  | "neonFlicker"
  | "glowIn";
/** What a title does again and again while it stays. */
export type TextLoopKind =
  | "pulse"
  | "float"
  | "swing"
  | "wave"
  | "bounce"
  | "shake"
  | "blink"
  | "neonFlicker"
  | "glowPulse"
  | "rainbow"
  | "jelly"
  | "slowZoom";
/** Which way a sliding title moves. */
export type TextSlideDirection = "up" | "down" | "left" | "right";

/** How a title appears or disappears (`editing/text_animations.rs`). */
export interface TextAnimationView {
  kind: TextAnimationKind;
  /** `null` except for a slide. */
  direction: TextSlideDirection | null;
  durationTicks: number;
}

/** What a title does while it stays, once every `periodTicks`. */
export interface TextLoopView {
  kind: TextLoopKind;
  periodTicks: number;
}

/** A title's entry (over its first moments), its exit (over its last ones), and its loop in between. */
export interface TextAnimationsView {
  entry: TextAnimationView | null;
  /** The back end always sends it (`null` for none). */
  loop?: TextLoopView | null;
  exit: TextAnimationView | null;
}

/** The frame rates the project inspector offers. */
export type FrameRateChoice = "23.976" | "24" | "25" | "29.97" | "30" | "50" | "59.94" | "60";

/** Every transition style (`kadr_core::transition_style`); its categories and directions are in `transitions/transitions.ts`. */
export type TransitionKind =
  | "fade"
  | "dipToBlack"
  | "dipToWhite"
  | "slide"
  | "zoom"
  | "cover"
  | "reveal"
  | "stretch"
  | "spin"
  | "shrink"
  | "blurDissolve"
  | "zoomBlur"
  | "whipPan"
  | "whiteFlash"
  | "lightFade"
  | "filmBurn"
  | "wipe"
  | "diagonalWipe"
  | "circleOpen"
  | "circleClose"
  | "diamond"
  | "clockWipe"
  | "blinds"
  | "splitDoors"
  | "slices"
  | "blink"
  | "pixelate"
  | "glitch"
  | "noiseDissolve"
  | "vapourWipe"
  | "wave"
  | "heatHaze"
  | "shake";
/**
 * Which way a style goes: `left`, `right`, `up`, `down` for a movement or an
 * edge; `in`, `out` for a zoom; `horizontal`, `vertical` for slats and doors.
 */
export type TransitionDirection = "left" | "right" | "up" | "down" | "in" | "out" | "horizontal" | "vertical";
export type ClipEdgeName = "start" | "end";

/** A transition at one clip edge (`editing/transitions.rs`). */
export interface TransitionView {
  kind: TransitionKind;
  /** `null` for a kind that has none. */
  direction: TransitionDirection | null;
  durationTicks: number;
}

/**
 * The transitions at a clip's edges. A transition at a cut is the entry of the
 * clip after it: the end of a clip with a `nextClipId` shows that clip's entry.
 */
export interface ClipTransitionsView {
  /** A video or an image: texts take animations, sounds nothing. */
  canHaveTransitions: boolean;
  entry: TransitionView | null;
  exit: TransitionView | null;
  /** The clip ending exactly where this one starts (same video track). */
  previousClipId: number | null;
  /** The clip starting exactly where this one ends, holding the transition at that cut. */
  nextClipId: number | null;
  /** How long the previous clip's last frame is held during the entry (its file ends). */
  heldFrameTicks: number;
  /** How long the previous clip's file goes on past the cut; `null` without a limit (a photo) or a previous clip. */
  handleTicks: number | null;
  /** How much the previous clip ends earlier to lend its last pictures to the entry (`setTransitionAtCut`). */
  borrowedTicks: number;
  /**
   * The longest transitions that show only real pictures, at the clip's start
   * and at its end (at a cut, the next clip's start), pictures lent by the clip
   * before the cut included. `setTransitionAtCut` shortens to them; 0: none fits.
   */
  longestTransitionTicks: { start: number; end: number };
}

/**
 * The transition an "everywhere" action puts at every cut: the one at a clip
 * edge, read by the back end when it applies the request (so a change not
 * answered yet is not undone), or one chosen in the project inspector.
 */
export type TransitionSource =
  | { type: "edge"; clipId: number; edge: ClipEdgeName }
  | { type: "chosen"; kind: TransitionKind; direction: TransitionDirection | null; durationTicks: number };

/** Where an "everywhere" transition action applies. */
export type TransitionScope =
  | { type: "wholeTimeline" }
  | { type: "track"; trackId: number }
  | { type: "clips"; clipIds: number[] };

export interface TrackView {
  id: number;
  kind: TrackKind;
  name: string;
  isMuted: boolean;
  /** Whether it plays sound: an audio track, or a video track holding a video with sound ("mute all" mutes these). */
  hasSound: boolean;
  isHidden: boolean;
  /** How the cues of a subtitle track look; `null` on other tracks. */
  subtitleStyle: SubtitleStyleView | null;
  clips: ClipView[];
}

export type SubtitleBackdrop = "none" | "outline" | "box";
export type SubtitlePlacement = "bottom" | "top";

/** The style every cue of a subtitle track is drawn with (`project_view.rs`). */
export interface SubtitleStyleView {
  fontFamily: string;
  /** Canvas pixels. */
  fontSize: number;
  isBold: boolean;
  isItalic: boolean;
  letterCase: LetterCase;
  /** Extra space between letters, in canvas pixels. */
  letterSpacing: number;
  /** `#RRGGBBAA`. */
  textColor: string;
  backdrop: SubtitleBackdrop;
  /** `#RRGGBBAA` of the outline or box; `null` without a backdrop. */
  backdropColor: string | null;
  /** Canvas pixels, for an outline. */
  outlineWidth: number | null;
  placement: SubtitlePlacement;
  /** From that edge of the canvas to the nearest line, in canvas pixels. */
  margin: number;
  /** The widest line, as a fraction of the canvas width (0.2 to 1). */
  maximumLineWidth: number;
  shadow: TextShadowView | null;
  glow: TextGlowView | null;
}

/** The settings of a subtitle style a request may change. */
export type SubtitleStyleChanges = Partial<
  Omit<SubtitleStyleView, "backdropColor" | "outlineWidth" | "shadow" | "glow">
> & {
  backdropColor?: string;
  outlineWidth?: number;
  shadow?: EffectChange<TextShadowView>;
  glow?: EffectChange<TextGlowView>;
};

/** The words or times of a cue a request may change. */
export interface CueChanges {
  text?: string;
  startTicks?: number;
  endTicks?: number;
}

export interface ProjectView {
  /** Which opening of the project this is: kept by renaming, new for each project opened. */
  openingIdentity: number;
  revision: number;
  name: string;
  filePath: string;
  /** Why the last save that ended failed; the change this view shows may still be on its way (`SaveOutcome`). */
  saveFailure: string | null;
  settings: SettingsView;
  adoptsFirstVideoFormat: boolean;
  durationTicks: number;
  media: MediaView[];
  /** Video and subtitle tracks from the top layer down, then audio tracks. */
  tracks: TrackView[];
  undoLabel: string | null;
  redoLabel: string | null;
}

/** How the saving of the changes made so far ended (`project_commands.rs`). */
export interface SaveOutcome {
  openingIdentity: number;
  /** Why the project could not be saved, or `null`. */
  saveFailure: string | null;
  /** A file the last view shows was lost or found since: it is out of date. */
  missingFilesChanged: boolean;
}

/** What Claude did to the project, sent by the back end (`claude_link.rs`). */
export interface ClaudeChange {
  view: ProjectView;
  /** Claude opened or created this project: the window shows it now. */
  openedProject: boolean;
  /** The step Claude added to the history, without "Claude: ". */
  stepLabel: string | null;
  /** Clips Claude added or changed. */
  changedClipIds: number[];
}

/** The Connect to Claude screen (`claude_setup.rs`). */
export interface ClaudeSetupView {
  /** `kadr-mcp` next to the app; `null` when missing. */
  kadrMcpPath: string | null;
  settingsFile: string;
  allowedFolders: Array<{ path: string; exists: boolean }>;
  claudeDesktopConfig: string;
  claudeDesktopConfigExists: boolean;
  connection: "connected" | "notConnected" | "otherKadr" | "unreadable";
  claudeCodeCommand: string | null;
}

export interface RecentProject {
  filePath: string;
  name: string;
  lastOpenedInMilliseconds: number;
  exists: boolean;
}

export type ProjectFormatChoice = "automatic" | "landscape" | "vertical" | "square";

/** A change asked of the back end; one request is one undo step. */
/** One user gesture, applied by the back end as one undo step (`editing.rs`). */
export type EditRequest =
  | { type: "addMediaAtEnd"; mediaId: number }
  /** `trackId: null` puts the clip on a new track on top. */
  | { type: "addMediaAt"; mediaId: number; trackId: number | null; startTicks: number }
  | { type: "moveClip"; clipId: number; trackId: number | null; startTicks: number }
  | { type: "moveClipInTrackOrder"; clipId: number; newPlace: number }
  | { type: "trimClip"; clipId: number; edge: "start" | "end"; timeTicks: number }
  /**
   * The clip lasts `durationTicks`, its start staying in place; the later clips
   * of its track and the subtitles move by the difference (the mobile editor).
   */
  | { type: "rippleTrimClip"; clipId: number; edge: "start" | "end"; durationTicks: number }
  /** An empty `clipIds` cuts every clip under `timeTicks`. */
  | { type: "splitClips"; clipIds: number[]; timeTicks: number }
  /** `closeGaps` (Shift+Delete): later clips of their tracks move earlier, subtitle cues follow. */
  | { type: "removeClips"; clipIds: number[]; closeGaps?: boolean }
  /** Copies, each after its original on its track or at the first free place after it (Ctrl+D). */
  | { type: "duplicateClips"; clipIds: number[] }
  /** The clip shows `mediaId` from its beginning, keeping its place and settings. */
  | { type: "replaceClipMedia"; clipId: number; mediaId: number }
  /** Holds the picture at `timeTicks` (inside the clip, or its end) and pushes the rest of the track. */
  | { type: "freezeFrame"; clipId: number; timeTicks: number; durationTicks: number }
  /** A side left out keeps the value the project has. */
  | { type: "setClipFlip"; clipId: number; horizontally?: boolean; vertically?: boolean }
  | { type: "setTrackMuted"; trackId: number; isMuted: boolean }
  | { type: "setTrackHidden"; trackId: number; isHidden: boolean }
  /** Mutes or unmutes every track with sound in one undo step (none when nothing changes). */
  | { type: "setAllTracksMuted"; isMuted: boolean }
  /** Only the fades that change (0 removes one); the other keeps its length in the project. */
  | { type: "setSoundFades"; clipId: number; changes: { fadeInTicks?: number; fadeOutTicks?: number } }
  /** Moves a video's sound to a sound clip on an audio track and silences the video; the sound clip is the created clip. */
  | { type: "extractAudio"; clipId: number }
  | { type: "removeTrack"; trackId: number }
  /**
   * The project inspector's format, or an export preset of another shape (one
   * undo step, titles refitted). A side left out keeps the project's value.
   */
  | { type: "setCanvasSize"; width?: number; height?: number }
  /** Only the settings that change; a frame rate ends the "Automatic" format. */
  | { type: "setProjectSettings"; changes: { frameRate?: FrameRateChoice; backgroundColor?: string } }
  /**
   * Units: volume and scale are multipliers, opacity 0–1, positions pixels from
   * the centre, rotation degrees. An animated value (as the back end has it)
   * gets a keyframe at `timeTicks`, the playhead, instead.
   */
  | { type: "setClipValue"; clipId: number; value: ClipValueName; amount: number; timeTicks?: number }
  /** Several values as one undo step (a title moved by a finger on the phone, decision record 0150). */
  | {
      type: "setClipValues";
      clipId: number;
      changes: Array<{ value: ClipValueName; amount: number }>;
      timeTicks?: number | null;
    }
  /** A keyframe at the playhead holding the value there; the first one starts the animation. */
  | { type: "addKeyframe"; clipId: number; value: ClipValueName; timeTicks: number }
  /** A keyframe of each value at the playhead, one undo step (the phone's diamond, decision record 0144). */
  | { type: "addKeyframes"; clipId: number; values: ClipValueName[]; timeTicks: number }
  /** Offsets are from the clip's start. An empty `values` moves every keyframe at that moment. */
  | { type: "moveKeyframe"; clipId: number; values: ClipValueName[]; fromOffsetTicks: number; toOffsetTicks: number }
  | { type: "setKeyframeCurve"; clipId: number; value: ClipValueName; offsetTicks: number; curve: KeyframeCurve }
  /** An empty `values` changes every keyframe at that moment; one undo step. */
  | { type: "setKeyframesCurve"; clipId: number; values: ClipValueName[]; offsetTicks: number; curve: KeyframeCurve }
  /** An empty `values` removes every keyframe at that moment; a last keyframe's value is kept. */
  | { type: "removeKeyframe"; clipId: number; values: ClipValueName[]; offsetTicks: number }
  /**
   * Crop, colour and text requests name only the settings they change: the back
   * end keeps the others as the project has them when it applies the request.
   * The view here can be behind (an earlier change not answered yet), so sending
   * every setting from it would put old values back.
   */
  | { type: "setClipCrop"; clipId: number; changes: Partial<CropView> }
  | { type: "resetClipPicture"; clipId: number }
  /** One speed for the whole clip (a speed curve goes). */
  /** `movesLaterClips`: the later clips of its track follow its end (a phone's magnetic main track, decision record 0142). */
  | { type: "setClipSpeed"; clipId: number; speed: number; movesLaterClips?: boolean }
  | { type: "setClipDirection"; clipId: number; direction: ClipDirection }
  /** A ready-made curve, or the curve's points; neither removes the curve. */
  | {
      type: "setClipSpeedCurve";
      clipId: number;
      preset?: SpeedPreset;
      points?: Array<{ position: number; speed: number; curve: SpeedCurveShape }>;
      movesLaterClips?: boolean;
    }
  /** Only what changes in point `index` (as `speedCurve.points` lists them). */
  | {
      type: "setSpeedCurvePoint";
      clipId: number;
      index: number;
      changes: Partial<{ position: number; speed: number; curve: SpeedCurveShape }>;
    }
  | { type: "addSpeedCurvePoint"; clipId: number; position: number }
  | { type: "removeSpeedCurvePoint"; clipId: number; index: number }
  /** Sharpening and vignette amounts of 0 remove them. */
  | { type: "setClipColor"; clipId: number; changes: Partial<ColorSettings> }
  /** Removes the colour adjustment, the colour LUT, the sharpening and the vignette. */
  | { type: "resetClipColor"; clipId: number }
  | { type: "setClipBlendMode"; clipId: number; blendMode: BlendModeName }
  /** A new blurred copy starts at strength 0.5, a new colour black. */
  | {
      type: "setClipBackgroundFill";
      clipId: number;
      changes: { kind?: BackgroundFillKind; blurStrength?: number; color?: string };
    }
  /** Without a key, a `keyColor` adds one (with the default settings); other settings alone change nothing. */
  | { type: "setClipChromaKey"; clipId: number; changes: Partial<Omit<ChromaKeyView, "effectId" | "isEnabled">> }
  | { type: "removeClipChromaKey"; clipId: number }
  /** Only the strength: a file is chosen with `backend.chooseClipLutFile`, which reads it first. */
  | { type: "setClipLut"; clipId: number; changes: { strength?: number } }
  | { type: "removeClipLut"; clipId: number }
  /** The other clips of the clip's track become like it for `setting`, and for nothing else. */
  | { type: "copySettingsToClips"; clipId: number; setting: CopiedSetting }
  | { type: "setClipText"; clipId: number; changes: TextChanges }
  | { type: "addTitle"; startTicks: number; text: string; style: TitleStyle }
  /** How a title appears (`start`) or disappears (`end`): only what changes; a new one starts as a 0.8 s fade. */
  | { type: "setTextAnimation"; clipId: number; edge: ClipEdgeName; changes: Partial<TextAnimationView> }
  | { type: "removeTextAnimation"; clipId: number; edge: ClipEdgeName }
  /** What a title does while it stays: only what changes; another kind starts at its own speed. */
  | { type: "setTextLoop"; clipId: number; changes: Partial<TextLoopView> }
  | { type: "removeTextLoop"; clipId: number }
  /** Gives a title a template's look, size, animations, and place unless the user moved it. */
  | { type: "applyTextTemplate"; clipId: number; templateId: string }
  | { type: "addTextTemplate"; startTicks: number; text: string; templateId: string }
  /** Gives a title one of Kadr's letterings (a built-in look), keeping its size and animations. */
  | { type: "applyTextEffect"; clipId: number; effectId: string }
  | { type: "addTextEffect"; startTicks: number; text: string; effectId: string }
  | { type: "setBlurSettings"; clipId: number; effectId: number; changes: Partial<BlurSettings> }
  | { type: "setBlurEnabled"; clipId: number; effectId: number; isEnabled: boolean }
  | { type: "removeBlur"; clipId: number; effectId: number }
  | { type: "placeBlurBox"; clipId: number; effectId: number; timeTicks: number; region: SourceRegion }
  | { type: "removeBlurBox"; clipId: number; effectId: number; timeTicks: number }
  | { type: "setBlurShownFrom"; clipId: number; effectId: number; timeTicks: number; isShown: boolean }
  | { type: "removeBlurWhereLost"; clipId: number; effectId: number }
  | {
      type: "setStabilizationSettings";
      clipId: number;
      effectId: number;
      changes: { smoothingInSeconds?: number };
    }
  | { type: "setStabilizationEnabled"; clipId: number; effectId: number; isEnabled: boolean }
  | { type: "removeStabilization"; clipId: number; effectId: number }
  /** Adds the effect of `changes.kind`, or changes the clip's one (decision record 0110). */
  | { type: "setSoundEffect"; clipId: number; changes: SoundEffectChanges }
  | { type: "setSoundEffectEnabled"; clipId: number; effectId: number; isEnabled: boolean }
  | { type: "removeSoundEffect"; clipId: number; effectId: number }
  /** Replaces the clip's sound effects with a preset's; `null` removes them all. */
  | { type: "applyVoicePreset"; clipId: number; preset: VoicePresetChoice | null }
  | { type: "setSpeedKeepsPitch"; clipId: number; keepsPitch: boolean }
  | { type: "removeBeats"; clipId: number }
  /** Ends a sound with the last picture, with a one-second fade; nothing when it ends before. */
  | { type: "fitSoundToVideo"; clipId: number }
  /** The phone's overlays (decision record 0157): a main-track clip over the others, back into them, or deleted with its lane. */
  | { type: "moveClipToOverlay"; clipId: number }
  | { type: "moveOverlayToMain"; clipId: number; beforeClipId: number | null }
  | { type: "removeOverlay"; clipId: number }
  | { type: "duplicateOverlay"; clipId: number }
  | { type: "resetOverlayPicture"; clipId: number }
  | { type: "setOverlaySpeed"; clipId: number; speed: number }
  | { type: "setOverlaySpeedCurve"; clipId: number; preset?: SpeedPreset }
  /** Cuts the parts the silence dialog found and closes the gaps on the clip's track (and the subtitle tracks). */
  | { type: "removeSilences"; clipId: number; cuts: TickRange[] }
  /** Subtitle cues and styles name only what changes, like titles. */
  | { type: "setSubtitleCue"; clipId: number; changes: CueChanges }
  /** `trackId: null` uses the top subtitle track (made if there is none). */
  | { type: "addSubtitleCue"; startTicks: number; trackId: number | null; text: string }
  | { type: "mergeSubtitleWithNext"; clipId: number }
  | { type: "setSubtitleStyle"; trackId: number; changes: SubtitleStyleChanges }
  /**
   * The transition at a clip edge (at a cut, the cut's own): only what changes;
   * a new one starts as a half-second fade.
   */
  | {
      type: "setEdgeTransition";
      clipId: number;
      edge: ClipEdgeName;
      changes: Partial<TransitionView>;
    }
  | { type: "removeEdgeTransition"; clipId: number; edge: ClipEdgeName }
  /** Puts a transition at every cut of `scope` (one undo step). */
  | { type: "applyTransitionToCuts"; source: TransitionSource; scope: TransitionScope }
  | { type: "removeTransitions"; scope: TransitionScope }
  /**
   * The phone's transitions, which never hold a picture (decision record 0154):
   * on the main track, the clip before the cut ends earlier when its file has
   * too few pictures left, and the later clips close up. Only what changes; the
   * duration is shortened to `transitions.longestTransitionTicks`.
   */
  | { type: "setTransitionAtCut"; clipId: number; edge: ClipEdgeName; changes: Partial<TransitionView> }
  /** Gives back the pictures lent to it. */
  | { type: "removeTransitionAtCut"; clipId: number; edge: ClipEdgeName }
  /** At every cut of a track, each shortened to its own longest duration (one undo step). */
  | { type: "applyTransitionAtEveryCut"; trackId: number; source: TransitionSource }
  | { type: "removeTransitionsAtEveryCut"; trackId: number };

/** A stretch of the timeline, in ticks: `startTicks` included, `endTicks` excluded. */
export interface TickRange {
  startTicks: number;
  endTicks: number;
}

export type SpeechModelName = "fast" | "balanced" | "accurate";

/** A speech recognition model (`speech_jobs.rs`). */
export interface SpeechModelView {
  name: SpeechModelName;
  sizeInMegabytes: number;
  /** Whether it is on this computer already. */
  isDownloaded: boolean;
}

/** What the automatic-subtitles dialog shows about models. */
export interface SpeechModelsView {
  /** Quickest first. */
  models: SpeechModelView[];
  defaultModel: SpeechModelName;
  /** Where models are downloaded from, said before a download. */
  source: string;
  /** Where they are kept. */
  folder: string;
}

/** What the automatic-subtitles dialog asks for. */
export interface TranscriptionSettings {
  model: SpeechModelName;
  /** `"fr"`, `"en"`…, or `null` to detect the language. */
  language: string | null;
  /** The part of the timeline, or `null` for all of it. */
  range: TickRange | null;
  /** The user agreed to download the model if it is missing. */
  allowModelDownload: boolean;
}

export type TranscriptionStage = "downloadingModel" | "loadingModel" | "mixingSound" | "recognisingSpeech";

export interface TranscriptionProgress {
  stage: TranscriptionStage;
  /** How far that stage is, from 0 to 1. */
  fraction: number;
}

/** One cue a transcription found, on the timeline. */
export interface TranscribedCue {
  startTicks: number;
  endTicks: number;
  text: string;
}

/** What a transcription found; nothing is added before the dialog sends it back as an edit. */
export interface Transcript {
  cues: TranscribedCue[];
  /** The language spoken (asked for or detected). */
  language: string;
  range: TickRange;
  /** Where the sound heard was on the timeline; sent back with the cues. */
  soundLayout: string;
  /** The opening of the project transcribed; sent back with the cues. */
  openingIdentity: number;
}

/**
 * The cues of a transcription to add (`speech_jobs.rs`): on a new subtitle
 * track (`trackId: null`), or replacing those of `trackId` over `range`.
 * Refused if another project than `openingIdentity` is open, or if the sound
 * heard moved on the timeline since `soundLayout`.
 */
export interface TranscribedSubtitles {
  cues: TranscribedCue[];
  language: string;
  range: TickRange;
  trackId: number | null;
  soundLayout: string;
  openingIdentity: number;
}

/** What the silence dialog looks for (`silence_search.rs`). */
export interface SilenceSearchSettings {
  /** Quieter than this many dBFS is silence (−40 by default). */
  thresholdInDecibels: number;
  /** Only silences at least this long are shortened. */
  minimumSilenceInSeconds: number;
  /** How long each silence lasts once shortened. */
  keptPauseInSeconds: number;
}

/** What removing a clip's silences would cut. */
export interface SilencePlan {
  /** On the timeline as the clip is now, in order. */
  cuts: TickRange[];
  /** How much shorter the clip gets. */
  removedTicks: number;
  /** The clip is silent from start to end: nothing would be left, so nothing is cut. */
  wholeClipIsSilent: boolean;
}

export type ClipValueName = "volume" | "opacity" | "positionX" | "positionY" | "scale" | "rotation";

export interface ColorSettings {
  /** Photographic stops. */
  exposure: number;
  /** Multiplier, 1 unchanged. */
  contrast: number;
  /** Multiplier, 1 unchanged. */
  saturation: number;
  /** −1 cooler to 1 warmer. */
  temperature: number;
  /** −1 greener to 1 more magenta. */
  tint: number;
  /** −180 to 180 degrees. */
  hue: number;
  /** −1 to 1. */
  highlights: number;
  /** −1 to 1. */
  shadows: number;
  /** 0 (none) to 1. */
  sharpen: number;
  /** 0 (none) to 1. */
  vignette: number;
  /** 0 (a sharp ring) to 1 (gradual). */
  vignetteSoftness: number;
}

export interface TextSettings {
  text: string;
  fontFamily: string;
  fontSize: number;
  /** `#RRGGBB` or `#RRGGBBAA`. */
  color: string;
  alignment: TextAlignment;
}

/** The settings of a title a request may change (`TextChanges`). */
export type TextChanges = Partial<TextSettings> & {
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  letterCase?: LetterCase;
  letterSpacing?: number;
  lineSpacing?: number;
  outline?: EffectChange<TextOutlineView>;
  shadow?: EffectChange<TextShadowView>;
  glow?: EffectChange<TextGlowView>;
  background?: EffectChange<TextBackgroundView>;
};

/** How a moving tile plays (`text_library.rs`). */
export interface TileCycleView {
  /** The time from one start to the next. */
  durationTicks: number;
  /** A moment when all the words show: the one to draw for a still picture. */
  wholeAtTicks: number;
}

/** One named title style (`text_library.rs`). */
export interface TitleStyleEntry {
  /** A built-in style's id (`bold_outline`), or the name the user gave. */
  name: string;
  isBuiltIn: boolean;
  /** How its tile plays; `null` for a look without animations. */
  cycle?: TileCycleView | null;
}

/** The named title styles on offer. */
export interface TitleStylesView {
  /** The built-in styles, then the saved ones. */
  styles: TitleStyleEntry[];
  /** Saved styles written by a newer Kadr, left out. */
  unreadableCount: number;
  /** Why the saved styles are left out, when their file cannot be read. */
  problem: string | null;
}

/** The answer to saving a title style. */
export interface SavedTitleStyleResponse {
  styles: TitleStylesView;
  /** Whether a saved style of that name was replaced. */
  replaced: boolean;
}

/** One text template: a title that already moves, applied in one tap. */
export interface TextTemplateEntry {
  /** Its id (`big_headline`): `textTemplate.name.…` in the messages. */
  id: string;
  /** Its category's id (`titles`): `textTemplate.category.…`. */
  category: string;
  cycle: TileCycleView | null;
}

/** One font family that is part of Kadr. */
export interface FontEntry {
  family: string;
  /** Its categories' ids, the main one first: `font.category.…`. */
  categories: string[];
}

/** Everything the title tools offer (`text_library.rs`). */
export interface TextLibraryView {
  templateCategories: string[];
  templates: TextTemplateEntry[];
  /** Kadr's letterings ("effects"), then the looks the user saved. */
  titleStyles: TitleStylesView;
  /** The ways to appear or disappear; both edges take them all. */
  animations: Array<{ kind: TextAnimationKind }>;
  loops: Array<{ kind: TextLoopKind; defaultPeriodTicks: number }>;
  fontCategories: string[];
  /** Kadr's own fonts, Inter first. */
  fonts: FontEntry[];
}

/** What a tile shows. */
export type TextTileSubject =
  | { kind: "template"; id: string }
  | { kind: "titleStyle"; name: string }
  | { kind: "entry"; animation: TextAnimationKind; direction?: TextSlideDirection }
  | { kind: "exit"; animation: TextAnimationKind; direction?: TextSlideDirection }
  | { kind: "loop"; animation: TextLoopKind }
  | { kind: "font"; family: string };

/** One tile to draw; its time may just grow, the tile starts again by itself. */
export interface TextTileRequest {
  subject: TextTileSubject;
  text: string;
  /** In real pixels, 1 to 1024 on each side. */
  width: number;
  height: number;
  timeTicks: number;
}

/** Which faces a font has: bold and italic are otherwise made by Kadr. */
export interface FontFacesView {
  isInstalled: boolean;
  hasBoldFace: boolean;
  hasItalicFace: boolean;
}

export type TitleStyle = "title" | "subtitle" | "bigWord";

/** One tracked blur of a clip, named in a notice. */
export interface BlurOfClip {
  clipId: number;
  effectId: number;
}

export type EditNotice =
  | {
      type: "formatAdopted";
      mediaName: string;
      width: number;
      height: number;
    }
  | {
      type: "transitionsApplied";
      cutCount: number;
      /** Cuts where the clip before holds its last frame (its file ends). */
      heldFrameCutCount: number;
      /** Cuts whose clips are too short for one (`applyTransitionAtEveryCut`). */
      skippedCutCount: number;
    }
  | {
      /**
       * A transition change made tracked blurs show frames they never analysed
       * (`editing/transitions.rs`): their box stays put there, a red stretch to check.
       */
      type: "blurFramesNeverAnalysedShown";
      blurs: BlurOfClip[];
    }
  | {
      type: "subtitlesImported";
      cueCount: number;
      /** What was changed to read the file, in English (from the engine). */
      warnings: string[];
    }
  | {
      /** A clip shows another media: what it lost (`editing/clip_operations.rs`). */
      type: "mediaReplaced";
      /** Tracked blurs and stabilisations, measured on the old pictures. */
      removedEffectCount: number;
      /** The new media ended sooner: the clip got shorter. */
      wasShortened: boolean;
    }
  | {
      /** The phone moved a clip over the main video: its subtitles went, though it is still heard (`editing/overlays.rs`). */
      type: "subtitlesRemoved";
      cueCount: number;
    }
  | {
      /** The other clips of a track became like one of them (`editing/copied_settings.rs`). */
      type: "settingsCopied";
      setting: CopiedSetting;
      /** How many other clips there are. */
      clipCount: number;
      /** How many of them were not like it already: with none, there is no step to undo. */
      changedClipCount: number;
    }
  | {
      type: "subtitlesTranscribed";
      /** None when no speech was found. */
      cueCount: number;
      language: string;
    };

export interface EditOutcome {
  createdClipIds: number[];
  notices: EditNotice[];
}

export interface EditResponse {
  view: ProjectView;
  outcome: EditOutcome;
}

export interface ImportFailure {
  filePath: string;
  fileName: string;
  details: string;
}

export interface ImportResponse {
  view: ProjectView;
  mediaIds: number[];
  failures: ImportFailure[];
}

/** What a search for sounds looks for: pieces of music, or noises. */
export type SoundKind = "music" | "effects";

/** What a found sound's licence asks of the video it is used in. */
export type SoundUse = "free" | "credit" | "nonCommercial" | "shareAlike" | "nonCommercialShareAlike";

/** The site a found sound comes from. */
export type SoundSource = "incompetech" | "internetArchive" | "wikimediaCommons";

/** A sound found on the internet (`kadr-sounds`, decision record 0156). */
export interface FoundSound {
  /** Names the sound in the calls to the back end, which only knows those it gave. */
  id: string;
  title: string;
  author: string;
  /** None when the site does not say. */
  durationSeconds: number | null;
  sizeBytes: number | null;
  kind: SoundKind;
  /** Genres, moods or a category, in English, as the site writes them. */
  tags: string[];
  use: SoundUse;
  /** For example "CC BY 4.0". */
  licenceName: string;
  licenceUrl: string;
  /** The sound's own page, for the credit. */
  pageUrl: string;
  source: SoundSource;
}

/** A search for sounds (`sound_search.rs`). */
export interface SoundSearchRequest {
  /** The words, in French or in English. */
  query: string;
  kind: SoundKind;
  /** Also gives the sounds of limited use (non-commercial, share alike). */
  showsRestricted: boolean;
  /** From 1; the next one after a `done` with `hasMore`. */
  page: number;
}

/**
 * What a search for sounds sends while it runs. `results` are new rows to add
 * after those there: none is ever sent twice nor meant to be put before.
 * `done` means that nothing is waited for any more. For effects, one comes after
 * those the app holds; the extra ones of a site that is often busy may follow
 * later, with a second `done`.
 */
export type SoundSearchEvent =
  | { type: "results"; sounds: FoundSound[] }
  /** `details` is for a log, not for people. */
  | { type: "sourceFailed"; source: SoundSource; reason: "offline" | "busy"; details: string }
  | {
      type: "done";
      hasMore: boolean;
      /** The words look like the name of a known song, which Kadr cannot provide. */
      mayBeKnownSong: boolean;
    };

/** A found sound to put on the timeline. */
export interface AddFoundSoundRequest {
  soundId: string;
  startTicks: number;
  /** The view's: another project opened meanwhile refuses with `projectChanged`. */
  openingIdentity: number;
}

/** How much of a sound being added is there. */
export interface SoundAdditionProgress {
  receivedBytes: number;
  totalBytes: number | null;
}

/** What a pasted link leads to: a YouTube video (`video_sounds.rs`, decision record 0161). */
export interface VideoLinkView {
  /** Names its sound, to stop its addition. */
  soundId: string;
  /** What must be downloaded first, once: the programs that read a link; `null` when they are there. */
  toolDownloadBytes: number | null;
}

/** What may be done to the programs that read a link: nothing, their download, or yt-dlp's update. */
export type VideoToolChoice = "asItIs" | "mayDownload" | "update";

/** A video whose sound goes on the timeline, as an MP3 file. */
export interface AddVideoSoundRequest {
  /** What was pasted. */
  link: string;
  startTicks: number;
  /** The view's: another project opened meanwhile refuses with `projectChanged`. */
  openingIdentity: number;
  tool: VideoToolChoice;
}

/** How far the addition of a video's sound is, in this order. */
export type VideoSoundProgress =
  | { type: "downloadingTool"; receivedBytes: number; totalBytes: number | null }
  | { type: "readingLink" }
  /** `needsCredit`: its author lets others use it, and must be credited. */
  | { type: "found"; title: string; needsCredit: boolean }
  | { type: "downloading"; receivedBytes: number; totalBytes: number | null }
  /** `fraction` goes from 0 to 1. */
  | { type: "converting"; fraction: number };

/** Work about sounds that can be stopped. */
export type SoundWork =
  | { type: "search" }
  | { type: "listening" }
  | { type: "adding"; soundId: string }
  | { type: "everything" };

/** The credits owed for the sounds a project plays. */
export interface ProjectSoundCredits {
  /** In English whatever the app's language, as the licences ask; `null` when nothing is owed. */
  text: string | null;
  soundCount: number;
}

export type ErrorCode =
  | "noProjectOpen"
  | "projectFileUnreadable"
  | "projectFileNotSaved"
  | "projectNameTaken"
  | "projectChanged"
  | "mediaUnreadable"
  | "storageFull"
  | "lutUnreadable"
  | "subtitlesUnreadable"
  | "subtitlesNotSaved"
  | "speechModelMissing"
  | "speechModelNotDownloaded"
  | "speechModelBeingDownloaded"
  | "transcriptionFailed"
  | "timelineChangedWhileTranscribing"
  | "editRefused"
  | "nothingToUndo"
  | "undoStepNotLast"
  | "nothingToRedo"
  | "previewFailed"
  | "superseded"
  | "exportFailed"
  | "exportCancelled"
  | "exportAlreadyRunning"
  | "exportFileExists"
  | "exportOtherShape"
  | "exportFormatUnavailable"
  | "exportNoSound"
  | "exportInvalidSettings"
  | "blurRegionTooSmall"
  | "blurRegionOutsidePicture"
  | "blurRegionWithoutDetail"
  | "blurClipNotShown"
  | "trackingAlreadyRunning"
  | "trackingFailed"
  | "trackingProjectClosed"
  | "trackingClipChanged"
  | "stabilizationClipUnsuitable"
  | "stabilizationAlreadyRunning"
  | "stabilizationFailed"
  | "stabilizationProjectClosed"
  | "stabilizationClipChanged"
  | "loudnessMeasureFailed"
  | "loudnessClipChanged"
  | "beatDetectionFailed"
  | "beatClipChanged"
  | "soundSearchOffline"
  | "soundSourceBusy"
  | "soundDownloadStopped"
  | "soundRefused"
  | "videoLinkRefused"
  | "videoToolMissing"
  | "videoToolRefused"
  | "videoToolOutdated"
  | "videoNotRead"
  | "videoUnavailable"
  | "videoIsLive"
  | "videoTooLong"
  | "claudeFolderUnusable"
  | "claudeSettingsNotSaved"
  | "kadrMcpMissing"
  | "claudeConfigUnreadable"
  | "claudeConfigNotSaved"
  | "titleStyleRefused"
  | "titleStyleNotFound"
  | "titleStylesUnusable"
  | "internal";

/** The size of an exported video (`export_job.rs`). */
export type ExportSize =
  | "project"
  /** The project's shape, its shorter side at 480 to 2160 pixels (`kadr_engine::export_presets::ExportResolution`). */
  | "resolution480p"
  | "resolution720p"
  | "resolution1080p"
  | "resolution1440p"
  | "resolution2160p"
  /** Fixed sizes: one of another shape switches the project's format first. */
  | "youtube1080p"
  | "youtube4k"
  | "verticalReelsShorts"
  | "square1080";

/** The file an export makes (`export_job.rs`, decision records 0100 to 0102). */
export type ExportFileFormat = "mp4" | "gif" | "m4a" | "wav" | "mp3" | "png" | "jpeg";

/** A video's compression format: H.264 (the default) or HEVC. */
export type ExportVideoCodec = "h264" | "hevc";

/** A video's quality: a named level, *draft* (encodes faster), or a bit rate. */
export type ExportQuality = "smaller" | "recommended" | "higher" | "draft" | "custom";

/** What the export dialog asks the back end for. */
export interface ExportSettings {
  filePath: string;
  format: ExportFileFormat;
  /** A video's or a picture's size. */
  size: ExportSize;
  /** A video's frames per second; `null` (or left out) for the project's. */
  frameRate?: FrameRateChoice | null;
  videoCodec: ExportVideoCodec;
  quality: ExportQuality;
  /** The video's bit rate with quality `custom`. */
  customMegabitsPerSecond: number;
  gifShorterSideInPixels: number;
  gifFramesPerSecond: number;
  /** The part of the timeline a GIF shows; `null` for all of it. */
  gifRange: TickRange | null;
  /** The moment a picture shows: the playhead. */
  pictureTimeTicks: number;
  usesHardwareEncoder: boolean;
  /** Copy the parts of the videos that nothing changes (decision record 0160). */
  copiesUnchangedParts?: boolean;
  replacesExistingFile: boolean;
}

/** The export's choices that decide what can be copied (`copy_estimate.rs`). */
export interface CopyChoices {
  size: ExportSize;
  frameRate: FrameRateChoice | null;
  /** The format chosen, which decides between two that let as much be copied. */
  videoCodec: ExportVideoCodec;
}

/** Why a part of the timeline is encoded again. */
export type EncodedReason =
  | "edited"
  | "pictureSize"
  | "frameRate"
  | "nearCut"
  | "noPlaceToStart"
  | "otherKind"
  | "video";

/** What an export would copy without encoding it again (`get_copy_estimate`). */
export interface CopyEstimate {
  /** The file's compression format, that of the videos copied; `null` when nothing can be. */
  videoCodec: ExportVideoCodec | null;
  copiedSeconds: number;
  /** About how many bytes that adds; `null` when the videos do not say. */
  copiedSizeInBytes: number | null;
  durationSeconds: number;
  /** Why most of the rest is not copied; `null` when everything is. */
  mainReason: EncodedReason | null;
}

/** What `start_export` answers at once. */
export interface ExportStarted {
  filePath: string;
  /** The pictures' size; `null` for the sound alone. */
  width: number | null;
  height: number | null;
}

/** What this computer can export (`get_export_formats`). */
export interface ExportFormats {
  videoCodecs: { codec: ExportVideoCodec; isAvailable: boolean; hasHardwareEncoder: boolean; unavailableReason: string | null }[];
  soundFormats: { format: "m4a" | "wav" | "mp3"; isAvailable: boolean; unavailableReason: string | null }[];
}

/** What a running export reports. */
export type ExportEvent =
  | {
      type: "progress";
      encodedFrameCount: number;
      totalFrameCount: number;
      elapsedSeconds: number;
      /** From the pace of what is encoded; `null` until there is one to go by. */
      secondsLeft: number | null;
    }
  | {
      type: "finished";
      filePath: string;
      fileSizeInBytes: number;
      durationSeconds: number;
      frameCount: number;
      /** How many of them were copied, not encoded again. */
      copiedFrameCount: number;
      elapsedSeconds: number;
      /** `h264_nvenc`, `libx265`, `gif`, `aac`, `png`… */
      encoderName: string;
      rendererDescription: string;
      warnings: string[];
    }
  | { type: "failed"; details: string; unreadableFileName?: string | null }
  | { type: "cancelled" };

/** What a failed command throws. */
export interface CommandError {
  code: ErrorCode;
  details: string;
  fileName: string | null;
}

export function isCommandError(value: unknown): value is CommandError {
  return (
    typeof value === "object" &&
    value !== null &&
    "code" in value &&
    "details" in value
  );
}
