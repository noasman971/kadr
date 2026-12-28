// The sound of YouTube videos, added from their links (decision records 0161 and
// 0162): what the link in a field leads to, and the additions running. No
// component, no store, no package here: the phone shares this folder, and each app
// says what it shows and where a sound lands.

import {
  isCommandError,
  type AddVideoSoundRequest,
  type CommandError,
  type EditResponse,
  type VideoLinkView,
  type VideoSoundProgress,
  type VideoToolChoice,
} from "../api/types";
import { holdsWebAddress } from "./videoLink";

/** A link being typed, and what it leads to. */
export interface TypedLink {
  text: string;
  /** `undefined` until it is known, `null` when it is not a YouTube video's. */
  video: VideoLinkView | null | undefined;
}

/** A video's sound being added, or that could not be. */
export interface VideoSoundAddition {
  soundId: string;
  link: string;
  /** None until the link is read. */
  title: string | null;
  /** Where it goes: the playhead when it was asked for. */
  startTicks: number;
  progress: VideoSoundProgress;
  /** Why it stopped by itself; `null` while it runs. */
  failure: CommandError | null;
}

/** The additions by the id of their sound. */
export type VideoSoundAdditions = Readonly<Record<string, VideoSoundAddition>>;

/** What an addition came to. */
export type VideoSoundOutcome =
  | { type: "added"; response: EditResponse; title: string; needsCredit: boolean }
  /** Its row says so too, unless there is none left (`VideoSoundAdder.add`). */
  | { type: "failed"; failure: CommandError }
  /** Stopped, or its project left. With `response`, the sound was there already. */
  | { type: "givenUp"; response: EditResponse | null };

/** Follows what is in a field, and asks what each link in it leads to. */
export class TypedLinkReader {
  private typed: TypedLink | null = null;

  constructor(
    private readonly ask: (text: string) => Promise<VideoLinkView | null>,
    private readonly show: (typed: TypedLink | null) => void,
    private readonly explain: (error: unknown) => void,
  ) {}

  /** Reads what is in the field. Returns whether it is a link, which is no search. */
  read(text: string): boolean {
    if (!holdsWebAddress(text)) {
      this.set(null);
      return false;
    }
    if (this.typed?.text !== text) {
      this.set({ text, video: undefined });
      void this.look(text);
    }
    return true;
  }

  /** Asks again about the link there: what it needs may have changed. */
  async lookAgain(): Promise<void> {
    if (this.typed) {
      await this.look(this.typed.text);
    }
  }

  /** Asks what the link in the field leads to; a later one takes its place. */
  private async look(text: string): Promise<void> {
    try {
      const video = await this.ask(text);
      if (this.typed?.text === text) {
        this.set({ text, video });
      }
    } catch (error) {
      this.explain(error);
    }
  }

  private set(typed: TypedLink | null): void {
    this.typed = typed;
    this.show(typed);
  }
}

/** Adds the sounds of videos, several at once, and follows each. */
export class VideoSoundAdder {
  private additions: VideoSoundAdditions = {};
  /** The last addition of each video: what an earlier one still sends is dropped. */
  private readonly numbers = new Map<string, number>();
  private lastNumber = 0;
  /**
   * The last call made for each video. The back end refuses a video that it is
   * still adding, even stopped: the next call waits for the end of this one.
   */
  private readonly calls = new Map<string, Promise<unknown>>();

  constructor(
    private readonly call: (
      request: AddVideoSoundRequest,
      onProgress: (progress: VideoSoundProgress) => void,
    ) => Promise<EditResponse>,
    private readonly stop: (soundId: string) => Promise<unknown>,
    private readonly show: (additions: VideoSoundAdditions) => void,
  ) {}

  /**
   * Adds the sound named `soundId`. One that fails keeps its row, which says why,
   * except when the programs that read a link are missing: the card asks for them.
   */
  async add(soundId: string, request: AddVideoSoundRequest): Promise<VideoSoundOutcome> {
    this.lastNumber += 1;
    const number = this.lastNumber;
    this.numbers.set(soundId, number);
    // Stopped, or the project left: what comes after is about nothing shown.
    const isCurrent = () => this.numbers.get(soundId) === number;
    let shown: VideoSoundAddition = {
      soundId,
      link: request.link,
      title: this.additions[soundId]?.title ?? null,
      startTicks: request.startTicks,
      progress: { type: "readingLink" },
      failure: null,
    };
    let needsCredit = false;
    this.set(soundId, shown);
    const follow = (progress: VideoSoundProgress) => {
      if (!isCurrent()) {
        return;
      }
      if (progress.type === "found") {
        needsCredit = progress.needsCredit;
        shown = { ...shown, title: progress.title };
      }
      shown = { ...shown, progress };
      this.set(soundId, shown);
    };
    try {
      await this.calls.get(soundId);
      if (!isCurrent()) {
        return { type: "givenUp", response: null };
      }
      const call = this.call(request, follow);
      this.remember(soundId, call);
      const response = await call;
      if (!isCurrent()) {
        return { type: "givenUp", response };
      }
      this.end(soundId, null);
      return { type: "added", response, title: shown.title ?? "", needsCredit };
    } catch (error) {
      return isCurrent() ? this.fail(shown, error) : { type: "givenUp", response: null };
    }
  }

  /** Stops an addition, or forgets that it failed. Returns whether it was running. */
  giveUp(soundId: string): boolean {
    const isRunning = this.additions[soundId]?.failure === null;
    this.end(soundId, null);
    if (isRunning) {
      void this.stop(soundId).catch(() => undefined);
    }
    return isRunning;
  }

  /** The project was left: the back end stops the additions itself. */
  forget(): void {
    this.numbers.clear();
    this.additions = {};
    this.show(this.additions);
  }

  private fail(addition: VideoSoundAddition, error: unknown): VideoSoundOutcome {
    const failure = isCommandError(error)
      ? error
      : { code: "internal" as const, details: String(error), fileName: null };
    if (failure.code === "superseded") {
      this.end(addition.soundId, null);
      return { type: "givenUp", response: null };
    }
    this.end(addition.soundId, failure.code === "videoToolMissing" ? null : { ...addition, failure });
    return { type: "failed", failure };
  }

  private remember(soundId: string, call: Promise<unknown>): void {
    const settled = call
      .catch(() => undefined)
      .then(() => {
        if (this.calls.get(soundId) === settled) {
          this.calls.delete(soundId);
        }
      });
    this.calls.set(soundId, settled);
  }

  /** Nothing the call still sends counts: its last progress may come after its answer. */
  private end(soundId: string, left: VideoSoundAddition | null): void {
    this.numbers.delete(soundId);
    this.set(soundId, left);
  }

  private set(soundId: string, addition: VideoSoundAddition | null): void {
    const { [soundId]: _, ...others } = this.additions;
    this.additions = addition === null ? others : { ...others, [soundId]: addition };
    this.show(this.additions);
  }
}

/**
 * What may be done to the programs that read a link, for the addition of `video`:
 * their download when they are not there, yt-dlp's latest version when the one
 * there may be too old. The user pressed a button that says so.
 */
export function videoToolChoice(video: VideoLinkView | null, failed: VideoSoundAddition | undefined): VideoToolChoice {
  if (video !== null && video.toolDownloadBytes !== null) {
    return "mayDownload";
  }
  return failed?.failure?.code === "videoToolOutdated" ? "update" : "asItIs";
}
