// Playing the edit: moving the playhead in real time, with the sound in sync.
//
// The sound is the clock (decision record 0022). The engine mixes the timeline's
// sound a second at a time; Web Audio plays each chunk at an exact time, and the
// playhead is computed from the audio clock at every screen refresh. The preview
// asks for the next frames ahead and draws each one when the playhead reaches it,
// skipping frames when the computer cannot keep up, so pictures never drift from
// the sound (`preview/playbackFrames.ts`, decision record 0131).
//
// Playing backwards (J) has no sound: the clock is then `performance.now()`.

import { backend } from "../api/backend";
import { TICKS_PER_SECOND, frameIndexAt, ticksOfFrame } from "../time/ticks";
import { editor } from "./editor.svelte";
import { preferences } from "./preferences.svelte";

/** Sound is fetched this many seconds at a time. */
const SOUND_CHUNK_IN_SECONDS = 1;
/** Playback keeps at least this much sound scheduled ahead of the clock. */
const SOUND_LEAD_IN_SECONDS = 2;
/** Time given to the audio output to start the first chunk on time. */
const START_DELAY_IN_SECONDS = 0.06;
/** Shuttle speeds of J and L, pressed repeatedly. */
const SHUTTLE_SPEEDS = [1, 2, 4];

/** How long the preview volume takes to settle after a change (time constant). */
const PREVIEW_GAIN_GLIDE_IN_SECONDS = 0.015;

/**
 * The gain the preview plays at: its volume, 0 to 1, or silence when muted. A
 * damaged stored volume plays at full volume (an audio gain refuses NaN).
 */
export function previewGainOf(volume: number, isMuted: boolean): number {
  if (isMuted) {
    return 0;
  }
  return Number.isFinite(volume) ? Math.min(1, Math.max(0, volume)) : 1;
}

/** A stretch of the timeline played once, in ticks. */
export interface PlayedStretch {
  startTicks: number;
  endTicks: number;
  /** Where the playhead stands afterwards. */
  restTicks: number;
}

/** The sample of the timeline's sound that plays at `ticks`. */
function sampleAt(ticks: number, sampleRate: number): number {
  return Math.floor((ticks * sampleRate) / TICKS_PER_SECOND);
}

class Playback {
  isPlaying = $state(false);
  /** Positive forwards, negative backwards; 1 is normal speed. */
  speed = $state(1);
  /** True between pressing play and the first sound being ready. */
  isStarting = $state(false);
  /**
   * Counts the starts of playback, a restart after an edit or a seek included:
   * the preview's frames asked ahead belong to one start.
   */
  startCount = $state(0);

  private audioContext: AudioContext | null = null;
  /** The preview's own volume (`previewGainOf`), between the sound and the speakers. */
  private previewGain: GainNode | null = null;
  /** The clock time (seconds) at which the playhead was at `startTicks`. */
  private clockStartInSeconds = 0;
  private startTicks = 0;
  private startSample = 0;
  private isClockedBySound = false;
  private nextSoundSample = 0;
  private isFetchingSound = false;
  private scheduledSources = new Set<AudioBufferSourceNode>();
  /** What is played once, instead of the whole edit (`playStretch`). */
  private stretch: PlayedStretch | null = $state.raw(null);
  /** Where the last stretch left the playhead: at its end, or where it was stopped. */
  private stretchLeftAtTicks: number | null = $state(null);
  private animationFrameId = 0;
  /** Bumped on every start and stop: answers for an older run are dropped. */
  private run = 0;

  /** Whether the playhead is where the last stretch put it: nobody has moved it since. */
  get isShowingStretch(): boolean {
    return this.stretch !== null || editor.playheadTicks === this.stretchLeftAtTicks;
  }

  constructor() {
    editor.onViewChanged(() => {
      if (this.isPlaying) {
        void this.start(this.speed);
      }
    });
  }

  /**
   * Changes how loud the preview plays (docs/ux.md, "Sound"): heard at once,
   * remembered on this computer, never in the project or the export.
   */
  setPreviewVolume(changes: { previewVolume?: number; isPreviewMuted?: boolean }): void {
    preferences.update(changes);
    const gain = this.previewGain;
    if (gain && this.audioContext) {
      // A short glide: an instant jump clicks.
      gain.gain.setTargetAtTime(
        previewGainOf(preferences.previewVolume, preferences.isPreviewMuted),
        this.audioContext.currentTime,
        PREVIEW_GAIN_GLIDE_IN_SECONDS,
      );
    }
  }

  toggle(): void {
    if (this.isPlaying || this.isStarting) {
      this.pause();
    } else {
      void this.play(1);
    }
  }

  /** J (direction −1) and L (direction +1): play, then faster on each press. */
  shuttle(direction: 1 | -1): void {
    const isSameDirection = this.isPlaying && Math.sign(this.speed) === direction;
    const currentIndex = SHUTTLE_SPEEDS.indexOf(Math.abs(this.speed));
    const nextIndex = isSameDirection ? Math.min(currentIndex + 1, SHUTTLE_SPEEDS.length - 1) : 0;
    void this.play(direction * (SHUTTLE_SPEEDS[nextIndex] ?? 1));
  }

  async play(speed: number): Promise<void> {
    this.stretch = null;
    this.stretchLeftAtTicks = null;
    await this.start(speed);
  }

  /**
   * Plays `stretch` once (a transition just chosen), then stands at its
   * `restTicks`. A pause, a seek or another start of playback ends it.
   */
  async playStretch(stretch: PlayedStretch): Promise<void> {
    this.pause();
    editor.seek(stretch.startTicks);
    this.stretch = stretch;
    await this.start(1);
  }

  /** Plays on from the playhead at `speed`: again after an edit, with what was playing. */
  private async start(speed: number): Promise<void> {
    const view = editor.view;
    if (!view || view.durationTicks === 0) {
      return;
    }
    this.stopEverything();
    if (speed > 0 && editor.playheadTicks >= view.durationTicks) {
      editor.seek(0);
    }
    if (speed < 0 && editor.playheadTicks <= 0) {
      return;
    }
    const run = this.run;
    this.speed = speed;
    this.startCount += 1;
    this.startTicks = editor.playheadTicks;
    this.isClockedBySound = speed > 0;
    if (this.isClockedBySound) {
      this.isStarting = true;
      const isReady = await this.prepareSound(view.settings.audioSampleRate, run);
      if (!isReady || run !== this.run) {
        return;
      }
      this.isStarting = false;
    } else {
      this.clockStartInSeconds = performance.now() / 1000;
    }
    this.isPlaying = true;
    this.animationFrameId = requestAnimationFrame(() => this.advance(run));
  }

  pause(): void {
    this.stopEverything();
    this.isPlaying = false;
    this.isStarting = false;
    this.speed = 1;
    editor.seek(editor.playheadTicks);
    if (this.stretch) {
      this.stretchLeftAtTicks = editor.playheadTicks;
      this.stretch = null;
    }
  }

  /** Moves the playhead by whole frames (stops playback). */
  stepFrames(frameCount: number): void {
    this.pause();
    const frameIndex = frameIndexAt(editor.playheadTicks, editor.frameRate) + frameCount;
    editor.seek(ticksOfFrame(Math.max(0, frameIndex), editor.frameRate));
  }

  /** Moves the playhead by `seconds` (stops playback). */
  stepSeconds(seconds: number): void {
    this.pause();
    editor.seek(editor.playheadTicks + seconds * TICKS_PER_SECOND);
  }

  /** Jumps to `ticks`; playback continues from there if the edit was playing. */
  seek(ticks: number): void {
    // Nobody pressed Play for a stretch: it ends there.
    const wasPlaying = this.isPlaying && !this.stretch;
    const speed = this.speed;
    this.pause();
    editor.seek(ticks);
    if (wasPlaying) {
      void this.play(speed);
    }
  }

  /**
   * Has the back end decode the first sound Play would need, which it keeps: called
   * when the playhead has rested a moment (decision record 0077). Nothing waits for
   * it: the back end drops what the playhead has left, and leaves out what is too
   * long to make for a Play that may never come.
   */
  async prepareSoundAtPlayhead(): Promise<void> {
    const view = editor.view;
    if (!view || view.durationTicks === 0 || this.isPlaying || this.isStarting) {
      return;
    }
    // At the end, Play starts from the beginning.
    const fromTicks = editor.playheadTicks >= view.durationTicks ? 0 : editor.playheadTicks;
    const sampleRate = view.settings.audioSampleRate;
    const sampleCount = Math.round(SOUND_CHUNK_IN_SECONDS * sampleRate);
    try {
      await backend.prepareTimelineSound(sampleAt(fromTicks, sampleRate), sampleCount);
    } catch {
      // Play asks again, and says what is wrong.
    }
  }

  /** Creates the audio output while the first chunk is fetched, and starts the clock. */
  private async prepareSound(sampleRate: number, run: number): Promise<boolean> {
    this.startSample = sampleAt(this.startTicks, sampleRate);
    this.nextSoundSample = this.startSample;
    const [context, firstChunk] = await Promise.all([this.audioContextAt(sampleRate), this.fetchNextChunk(sampleRate, run)]);
    if (run !== this.run) {
      return false;
    }
    this.clockStartInSeconds = context.currentTime + START_DELAY_IN_SECONDS;
    if (firstChunk) {
      this.scheduleChunk(firstChunk.samples, firstChunk.firstSample);
    }
    return true;
  }

  private async audioContextAt(sampleRate: number): Promise<AudioContext> {
    if (this.audioContext && this.audioContext.sampleRate !== sampleRate) {
      await this.audioContext.close();
      this.audioContext = null;
    }
    if (!this.audioContext) {
      this.audioContext = new AudioContext({ sampleRate, latencyHint: "interactive" });
      this.previewGain = this.audioContext.createGain();
      this.previewGain.gain.value = previewGainOf(preferences.previewVolume, preferences.isPreviewMuted);
      this.previewGain.connect(this.audioContext.destination);
    }
    await this.audioContext.resume();
    return this.audioContext;
  }

  private currentClockInSeconds(): number {
    if (this.isClockedBySound && this.audioContext) {
      return this.audioContext.currentTime;
    }
    return performance.now() / 1000;
  }

  private advance(run: number): void {
    if (run !== this.run) {
      return;
    }
    const durationTicks = editor.view?.durationTicks ?? 0;
    const elapsedInSeconds = Math.max(0, this.currentClockInSeconds() - this.clockStartInSeconds);
    const position = this.startTicks + elapsedInSeconds * this.speed * TICKS_PER_SECOND;
    const endTicks = Math.min(this.stretch?.endTicks ?? durationTicks, durationTicks);
    if (this.speed > 0 && position >= endTicks) {
      const stretch = this.stretch;
      this.pause();
      editor.seek(stretch?.restTicks ?? durationTicks);
      if (stretch) {
        this.stretchLeftAtTicks = editor.playheadTicks;
      }
      return;
    }
    if (this.speed < 0 && position <= 0) {
      this.pause();
      editor.seek(0);
      return;
    }
    editor.playheadTicks = position;
    if (this.isClockedBySound) {
      void this.keepSoundAhead(run);
    }
    this.animationFrameId = requestAnimationFrame(() => this.advance(run));
  }

  private async keepSoundAhead(run: number): Promise<void> {
    const context = this.audioContext;
    const view = editor.view;
    if (!context || !view || this.isFetchingSound) {
      return;
    }
    const sampleRate = context.sampleRate;
    const endSample = Math.ceil((view.durationTicks * sampleRate) / TICKS_PER_SECOND);
    const scheduledUntil = this.clockTimeOfSample(this.nextSoundSample, sampleRate);
    if (this.nextSoundSample >= endSample || scheduledUntil - context.currentTime > SOUND_LEAD_IN_SECONDS) {
      return;
    }
    const chunk = await this.fetchNextChunk(sampleRate, run);
    if (chunk && run === this.run) {
      this.scheduleChunk(chunk.samples, chunk.firstSample);
    }
  }

  private async fetchNextChunk(
    sampleRate: number,
    run: number,
  ): Promise<{ samples: Float32Array; firstSample: number } | null> {
    const firstSample = this.nextSoundSample;
    const sampleCount = Math.round(SOUND_CHUNK_IN_SECONDS * sampleRate);
    this.isFetchingSound = true;
    try {
      const samples = await backend.getTimelineSound(firstSample, sampleCount);
      if (run !== this.run) {
        return null;
      }
      this.nextSoundSample = firstSample + sampleCount;
      return { samples, firstSample };
    } catch (error) {
      if (run === this.run) {
        editor.showError(error);
        this.pause();
      }
      return null;
    } finally {
      if (run === this.run) {
        this.isFetchingSound = false;
      }
    }
  }

  /** The audio clock time at which timeline sample `sample` plays. */
  private clockTimeOfSample(sample: number, sampleRate: number): number {
    return this.clockStartInSeconds + (sample - this.startSample) / sampleRate / this.speed;
  }

  private scheduleChunk(interleavedSamples: Float32Array, firstSample: number): void {
    const context = this.audioContext;
    if (!context || interleavedSamples.length < 2) {
      return;
    }
    const frameCount = interleavedSamples.length / 2;
    const buffer = context.createBuffer(2, frameCount, context.sampleRate);
    const left = new Float32Array(frameCount);
    const right = new Float32Array(frameCount);
    for (let frame = 0; frame < frameCount; frame += 1) {
      left[frame] = interleavedSamples[frame * 2] ?? 0;
      right[frame] = interleavedSamples[frame * 2 + 1] ?? 0;
    }
    buffer.copyToChannel(left, 0);
    buffer.copyToChannel(right, 1);
    const source = context.createBufferSource();
    source.buffer = buffer;
    source.playbackRate.value = this.speed;
    source.connect(this.previewGain ?? context.destination);
    // A chunk that arrives late starts part-way through, so it stays in sync.
    const startTime = this.clockTimeOfSample(firstSample, context.sampleRate);
    const lateness = Math.max(0, context.currentTime - startTime);
    source.start(Math.max(startTime, context.currentTime), lateness * this.speed);
    source.addEventListener("ended", () => this.scheduledSources.delete(source));
    this.scheduledSources.add(source);
  }

  private stopEverything(): void {
    this.run += 1;
    cancelAnimationFrame(this.animationFrameId);
    for (const source of this.scheduledSources) {
      try {
        source.stop();
      } catch {
        // Already stopped.
      }
    }
    this.scheduledSources.clear();
    this.isFetchingSound = false;
  }
}

export const playback = new Playback();
