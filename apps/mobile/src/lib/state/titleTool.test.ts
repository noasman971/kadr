// The mobile title tool (decision records 0150 and 0155), with a stand-in
// editor and the back end mocked: what each change sends, and for which
// title and project.

import { beforeEach, describe, expect, it, vi } from "vitest";

import type {
  ClipView,
  EditRequest,
  EditResponse,
  ProjectView,
  SavedTitleStyleResponse,
  TextLibraryView,
  TitleOverlay,
  TitleStylesView,
} from "$desktop/api/types";
import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";

const backend = vi.hoisted(() => ({
  getTitleOverlay: vi.fn<(clipId: number, timeTicks: number) => Promise<TitleOverlay | null>>(),
}));
const textBackend = vi.hoisted(() => ({
  getTextLibrary: vi.fn<() => Promise<TextLibraryView>>(),
  applyTitleStyle: vi.fn<(clipId: number, name: string, openingIdentity: number | null) => Promise<EditResponse>>(),
  saveTitleStyle: vi.fn<(clipId: number, name: string, openingIdentity: number | null) => Promise<SavedTitleStyleResponse>>(),
  deleteTitleStyle: vi.fn<(name: string) => Promise<TitleStylesView>>(),
}));

vi.mock("../api/editorBackend", () => backend);
vi.mock("../api/textBackend", () => textBackend);

const { TitleTool } = await import("./titleTool.svelte");
const { translate } = await import("../i18n/translate");

const SECOND = TICKS_PER_SECOND;
const FRAME = ticksPerFrame({ numerator: 30, denominator: 1 });

/** A title "Hello" from 1 s to 4 s on track 2. */
function titleClip(id = 5): ClipView {
  return {
    id,
    trackId: 2,
    kind: "text",
    name: "Hello",
    startTicks: SECOND,
    durationTicks: 3 * SECOND,
    text: { text: "Hello", color: "#ffffffff", fontSize: 96, isBold: false, outline: null, shadow: null, glow: null, background: null },
    textAnimations: { entry: null, loop: null, exit: null },
    positionX: { constantValue: 0, keyframes: [] },
    positionY: { constantValue: 0, keyframes: [] },
    scale: { constantValue: 1, keyframes: [] },
    rotation: { constantValue: 0, keyframes: [] },
  } as unknown as ClipView;
}

/** The title, over a main track's video. */
function projectView(openingIdentity = 7, withTitle = true): ProjectView {
  return {
    openingIdentity,
    revision: 1,
    settings: { canvasWidth: 1080, canvasHeight: 1920, frameRateNumerator: 30, frameRateDenominator: 1 },
    durationTicks: 10 * SECOND,
    media: [],
    tracks: [
      { id: 2, kind: "video", name: "Titles", clips: withTitle ? [titleClip()] : [] },
      { id: 1, kind: "video", name: "Video", clips: [{ id: 3, trackId: 1, kind: "video", startTicks: 0, durationTicks: 10 * SECOND }] },
    ],
  } as unknown as ProjectView;
}

/** Lets everything already asked be answered. */
const settled = (): Promise<void> => new Promise((resolve) => setTimeout(resolve));

/** What a title nobody typed yet says, in the language of the computer the tests run on. */
const WORDS_HERE = translate("title.placeholder");

/**
 * The editor the tool works for: its view, playhead and selection, the edits it
 * was asked for and those tried out. Adding a title answers title 9; new words
 * are in the view once `answered`, unless edits are refused.
 */
function standInEditor() {
  let isTryingOut = false;
  let lastChange: Promise<unknown> = Promise.resolve();
  /** Runs `change` once the ones asked before it are answered, as the session does. */
  const inOrder = <Result>(change: () => Promise<Result>): Promise<Result> => {
    const result = lastChange.then(change);
    lastChange = result;
    return result;
  };
  const editor = {
    view: projectView() as ProjectView | null,
    playheadTicks: 2 * SECOND,
    selectedClipId: null as number | null,
    isPlaying: false,
    failure: null as string | null,
    answered: Promise.resolve() as Promise<unknown>,
    isRefusing: false,
    sent: [] as Array<{ request: EditRequest; openingIdentity: number | null }>,
    tried: [] as EditRequest[],
    get requests() {
      return editor.sent.map((sent) => sent.request);
    },
    select(clipId: number | null) {
      editor.selectedClipId = clipId;
    },
    seek(ticks: number) {
      editor.playheadTicks = ticks;
    },
    async play() {
      editor.isPlaying = true;
    },
    pause() {
      editor.isPlaying = false;
    },
    async edit(request: EditRequest, openingIdentity: number | null) {
      if (isTryingOut) {
        editor.tried.push(request);
        return [];
      }
      return inOrder(() => editor.make(request, openingIdentity));
    },
    async make(request: EditRequest, openingIdentity: number | null): Promise<number[]> {
      editor.sent.push({ request, openingIdentity });
      await editor.answered;
      if (editor.isRefusing) {
        return [];
      }
      if (request.type === "setClipText" && request.changes.text != null) {
        const text = editor.view?.tracks[0]?.clips.find((clip) => clip.id === request.clipId)?.text;
        if (text) {
          text.text = request.changes.text;
        }
      }
      if ((request.type === "addTitle" || request.type === "addTextTemplate" || request.type === "addTextEffect") && editor.view) {
        const added = { ...titleClip(9), text: { ...titleClip(9).text, text: request.text } } as ClipView;
        // A new view, as the back end answers: one shown is never changed in place.
        const [titles, ...others] = editor.view.tracks;
        const tracks = titles ? [{ ...titles, clips: [...titles.clips, added] }, ...others] : [];
        editor.view = { ...editor.view, tracks };
        return [9];
      }
      return [];
    },
    async editInTurn(
      requestFor: (view: ProjectView) => EditRequest | null | Promise<EditRequest | null>,
      openingIdentity: number | null,
    ) {
      return inOrder(async () => {
        const request = editor.view && (await requestFor(editor.view));
        return request ? editor.make(request, openingIdentity) : [];
      });
    },
    tryOut(change: () => unknown) {
      isTryingOut = true;
      change();
      isTryingOut = false;
    },
    tryWords(request: EditRequest | null) {
      if (request) {
        editor.tried.push(request);
      }
    },
    dropTrial: vi.fn(),
    async sendChange(change: () => Promise<EditResponse>) {
      await change();
      return [];
    },
  };
  return editor;
}

const library = { titleStyles: { styles: [], unreadableCount: 0, problem: null } } as unknown as TextLibraryView;

/** The tool with its sheet open on title 5, *Hello*. */
function openedOnHello(tab?: "style" | "animations") {
  const editor = standInEditor();
  editor.selectedClipId = 5;
  const tool = new TitleTool(editor);
  tool.open(tab);
  return { editor, tool };
}

beforeEach(() => {
  backend.getTitleOverlay.mockReset();
  textBackend.getTextLibrary.mockReset().mockResolvedValue(library);
  textBackend.applyTitleStyle.mockReset().mockResolvedValue({} as EditResponse);
  textBackend.saveTitleStyle.mockReset();
  textBackend.deleteTitleStyle.mockReset();
});

describe("a new title", () => {
  it("shows its words as they are typed, and is added once, when the field is left", async () => {
    const editor = standInEditor();
    editor.playheadTicks = 2 * SECOND + FRAME / 3;
    const tool = new TitleTool(editor);
    tool.openNewTitle();
    tool.type("Hi");
    tool.type("Hi there");
    expect(editor.tried.map((request) => "text" in request && request.text)).toEqual([WORDS_HERE, "Hi", "Hi there"]);
    expect(editor.sent).toEqual([]);

    await tool.commitWords();
    await tool.commitWords();

    expect(editor.sent).toEqual([
      { request: { type: "addTitle", startTicks: 2 * SECOND, text: "Hi there", style: "title" }, openingIdentity: 7 },
    ]);
    expect(editor.selectedClipId).toBe(9);
    expect(tool.title?.id).toBe(9);
  });

  it("is not added by a sheet opened and closed", async () => {
    const editor = standInEditor();
    const tool = new TitleTool(editor);
    tool.openNewTitle();
    tool.close();
    tool.openNewTitle();
    tool.type("a");
    tool.type(" ");
    tool.close();
    await settled();
    expect(editor.sent).toEqual([]);
    expect(editor.dropTrial).toHaveBeenCalledTimes(2);
  });

  it("starts with the template or the lettering chosen, with the words typed, in one step", async () => {
    const editor = standInEditor();
    const tool = new TitleTool(editor);
    tool.openNewTitle();
    tool.type("Hi");
    await tool.chooseTemplate("big_headline");
    expect(editor.requests).toEqual([
      { type: "addTextTemplate", startTicks: 2 * SECOND, text: "Hi", templateId: "big_headline" },
    ]);

    const other = standInEditor();
    const otherTool = new TitleTool(other);
    otherTool.openNewTitle();
    await otherTool.chooseEffect("neon");
    expect(other.requests).toEqual([{ type: "addTextEffect", startTicks: 2 * SECOND, text: WORDS_HERE, effectId: "neon" }]);
  });

  it("is added only once by choices faster than the answer", async () => {
    const editor = standInEditor();
    const tool = new TitleTool(editor);
    tool.openNewTitle();
    await Promise.all([tool.chooseTemplate("big_headline"), tool.chooseTemplate("museum"), tool.change({ bold: true })]);
    expect(editor.requests).toEqual([
      { type: "addTextTemplate", startTicks: 2 * SECOND, text: WORDS_HERE, templateId: "big_headline" },
      { type: "applyTextTemplate", clipId: 9, templateId: "museum" },
      { type: "setClipText", clipId: 9, changes: { bold: true } },
    ]);
  });

  it("is added at the first move of a slider, which then has something to show", async () => {
    const editor = standInEditor();
    const tool = new TitleTool(editor);
    tool.openNewTitle();
    tool.sliderMoved(100);
    tool.sliderMoved(110);
    expect(tool.title).toBeNull();
    await settled();
    expect(tool.title?.id).toBe(9);
    editor.tryOut(() => tool.change({ fontSize: 120 }));
    tool.sliderMoved(null);
    await tool.change({ fontSize: 120 });
    expect(editor.requests).toEqual([
      { type: "addTitle", startTicks: 2 * SECOND, text: WORDS_HERE, style: "title" },
      { type: "setClipText", clipId: 9, changes: { fontSize: 120 } },
    ]);
    expect(editor.tried.at(-1)).toEqual({ type: "setClipText", clipId: 9, changes: { fontSize: 120 } });
  });

  it("gets the words typed while it is being added, shown once it is there", async () => {
    const editor = standInEditor();
    const tool = new TitleTool(editor);
    tool.openNewTitle();
    tool.type("Hi");
    const added = tool.commitWords();
    tool.type("Hi there");
    // Not over the title being added.
    expect(editor.tried).toHaveLength(2);
    await added;
    expect(tool.words).toBe("Hi there");
    expect(editor.tried.at(-1)).toEqual({ type: "setClipText", clipId: 9, changes: { text: "Hi there" } });
    await tool.commitWords();
    expect(editor.requests.map((request) => request.type)).toEqual(["addTitle", "setClipText"]);
    expect(tool.title?.text?.text).toBe("Hi there");
  });

  it("keeps its last words when another sheet opens before it is added", async () => {
    const editor = standInEditor();
    const tool = new TitleTool(editor);
    tool.openNewTitle();
    tool.type("Hi");
    void tool.commitWords();
    tool.type("Hi there");
    tool.close();
    editor.selectedClipId = 5;
    tool.open("style");
    await settled();
    expect(editor.requests.slice(1)).toEqual([{ type: "setClipText", clipId: 9, changes: { text: "Hi there" } }]);
    expect(tool.title?.id).toBe(5);
    expect(tool.words).toBe("Hello");
  });

  it("still shows where its words go when they are erased, or something else changes", () => {
    const editor = standInEditor();
    const tool = new TitleTool(editor);
    tool.openNewTitle();
    tool.viewChanged();
    tool.type("");
    expect(editor.tried.map((request) => "text" in request && request.text)).toEqual([WORDS_HERE, WORDS_HERE, WORDS_HERE]);
  });

  it("is not added to a project opened while its words were typed", async () => {
    const editor = standInEditor();
    const tool = new TitleTool(editor);
    tool.openNewTitle();
    tool.type("Hi");
    editor.view = projectView(8);
    tool.viewChanged();
    await tool.commitWords();
    expect(tool.isOpen).toBe(false);
    expect(editor.sent).toEqual([]);
  });
});

describe("the selected title", () => {
  it("comes onto the preview when selected elsewhere", () => {
    const editor = standInEditor();
    editor.playheadTicks = 6 * SECOND;
    editor.selectedClipId = 5;
    new TitleTool(editor).showSelected();
    expect(editor.playheadTicks).toBe(SECOND);
  });

  it("gets its new words before any other change, and nothing for the same or empty ones", async () => {
    const { editor, tool } = openedOnHello();
    expect(tool.words).toBe("Hello");
    tool.type("");
    await tool.commitWords();
    expect(tool.words).toBe("Hello");
    tool.type("Hello");
    await tool.commitWords();
    expect(editor.sent).toEqual([]);

    tool.type("Bonjour");
    await tool.chooseTemplate("museum");
    expect(editor.sent).toEqual([
      { request: { type: "setClipText", clipId: 5, changes: { text: "Bonjour" } }, openingIdentity: 7 },
      { request: { type: "applyTextTemplate", clipId: 5, templateId: "museum" }, openingIdentity: 7 },
    ]);
  });

  it("sends its last words as the sheet closes", async () => {
    const { editor, tool } = openedOnHello();
    tool.type("Bye");
    tool.close();
    await settled();
    expect(editor.requests).toEqual([{ type: "setClipText", clipId: 5, changes: { text: "Bye" } }]);
  });

  it("gets its words before a slider tries anything out, those typed during the slide too", async () => {
    const { editor, tool } = openedOnHello("style");
    tool.type("Bonjour");
    tool.sliderMoved(110);
    editor.tryOut(() => tool.change({ fontSize: 110 }));
    await settled();
    expect(editor.requests).toEqual([{ type: "setClipText", clipId: 5, changes: { text: "Bonjour" } }]);
    tool.type("Bonjour !");
    tool.sliderMoved(111);
    await settled();
    expect(editor.requests.at(-1)).toEqual({ type: "setClipText", clipId: 5, changes: { text: "Bonjour !" } });
    expect(tool.words).toBe("Bonjour !");
  });

  it("keeps in its field the words sent, while the project still says the old ones", async () => {
    const { editor, tool } = openedOnHello();
    let answer: () => void = () => undefined;
    editor.answered = new Promise<void>((resolve) => (answer = resolve));
    tool.type("Bonjour");
    const sending = tool.commitWords();
    // Something else changes the project meanwhile.
    tool.viewChanged();
    expect(tool.words).toBe("Bonjour");
    answer();
    await sending;
    expect(tool.words).toBe("Bonjour");
  });

  it("keeps typed the words refused, and sends them again with the next change", async () => {
    const { editor, tool } = openedOnHello();
    editor.isRefusing = true;
    tool.type("Bonjour");
    await tool.commitWords();
    expect(tool.words).toBe("Bonjour");
    expect(editor.tried).toHaveLength(2);
    editor.isRefusing = false;
    await tool.commitWords();
    await tool.commitWords();
    expect(editor.sent).toHaveLength(2);
    expect(tool.title?.text?.text).toBe("Bonjour");
  });

  it("shows its typed words again when something else was shown in their place", () => {
    const { editor, tool } = openedOnHello();
    tool.showTypedWords();
    expect(editor.tried).toEqual([]);
    tool.type("Bonjour");
    tool.viewChanged();
    expect(tool.words).toBe("Bonjour");
    expect(editor.tried).toHaveLength(2);
    expect(editor.tried[1]).toEqual({ type: "setClipText", clipId: 5, changes: { text: "Bonjour" } });
  });

  it("opens with an empty field while it only says where the words go", () => {
    const editor = standInEditor();
    const text = editor.view?.tracks[0]?.clips[0]?.text;
    if (text) {
      text.text = WORDS_HERE;
    }
    editor.selectedClipId = 5;
    const tool = new TitleTool(editor);
    tool.open();
    expect(tool.words).toBe("");
  });

  it("changes its style only when it changes, at once so that a finger can try it", async () => {
    const { editor, tool } = openedOnHello("style");
    await tool.change({ color: "#FFFFFF" });
    await tool.change({ bold: false, shadow: { enabled: false } });
    await tool.change({ bold: true });
    editor.tryOut(() => tool.change({ fontSize: 120 }));
    expect(editor.requests).toEqual([{ type: "setClipText", clipId: 5, changes: { bold: true } }]);
    expect(editor.tried).toEqual([{ type: "setClipText", clipId: 5, changes: { fontSize: 120 } }]);
  });

  it("takes a saved look in order with the edits, for the project the sheet was opened on", async () => {
    const { tool } = openedOnHello();
    await tool.applySavedLook("My look");
    expect(textBackend.applyTitleStyle).toHaveBeenCalledWith(5, "My look", 7);
    expect(tool.chosen).toEqual({ tab: "presets", id: "My look" });
  });

  it("saves its look under the first free name, and shows the looks left after one is deleted", async () => {
    const { tool } = openedOnHello();
    await settled();
    const saved = (names: string[]): TitleStylesView => ({
      styles: names.map((name) => ({ name, isBuiltIn: false })),
      unreadableCount: 0,
      problem: null,
    });
    textBackend.saveTitleStyle.mockImplementation(async (_clipId, name) => ({
      styles: saved([...(tool.library?.titleStyles.styles.map((style) => style.name) ?? []), name]),
      replaced: false,
    }));
    await tool.saveLook();
    await tool.saveLook();
    expect(textBackend.saveTitleStyle.mock.calls).toEqual([
      [5, "Style 1", 7],
      [5, "Style 2", 7],
    ]);

    textBackend.deleteTitleStyle.mockResolvedValue(saved(["Style 2"]));
    await tool.deleteSavedLook("Style 1");
    expect(tool.library?.titleStyles.styles.map((style) => style.name)).toEqual(["Style 2"]);
    textBackend.deleteTitleStyle.mockRejectedValue(new Error("no space left"));
    const { editor, tool: other } = openedOnHello();
    await other.deleteSavedLook("Style 2");
    expect(editor.failure).toBe("no space left");
  });

  it("gets its animations through the computer's edits, and plays the one chosen once", async () => {
    const { editor, tool } = openedOnHello("animations");
    const title = editor.view?.tracks[0]?.clips[0];
    if (title?.textAnimations) {
      title.textAnimations.entry = { kind: "pop", direction: null, durationTicks: SECOND };
    }
    await tool.chooseAnimation("start", "pop");
    expect(editor.requests).toEqual([{ type: "setTextAnimation", clipId: 5, edge: "start", changes: { kind: "pop" } }]);
    expect(editor.isPlaying).toBe(true);
    expect(editor.playheadTicks).toBe(SECOND);

    // Half a second after the entry, it stands where the words all show.
    editor.playheadTicks = 2.4 * SECOND;
    tool.followMotion();
    expect(editor.isPlaying).toBe(true);
    editor.playheadTicks = 2.5 * SECOND;
    tool.followMotion();
    expect(editor.isPlaying).toBe(false);
    expect(editor.playheadTicks).toBe(2.5 * SECOND);
  });

  it("is placed by fingers in one edit, at the playhead, naming only what changed", async () => {
    const editor = standInEditor();
    const tool = new TitleTool(editor);
    const before = { positionX: 0, positionY: 0, scale: 1, rotation: 0 };

    await tool.place(5, before, { ...before, positionX: 120.04, positionY: -80 });
    await tool.place(5, before, before);

    expect(editor.sent).toEqual([
      {
        request: {
          type: "setClipValues",
          clipId: 5,
          changes: [
            { value: "positionX", amount: 120 },
            { value: "positionY", amount: -80 },
          ],
          timeTicks: 2 * SECOND,
        },
        openingIdentity: 7,
      },
    ]);
  });

  it("keeps the box of the last moment asked, not of an older answer", async () => {
    const editor = standInEditor();
    editor.selectedClipId = 5;
    const tool = new TitleTool(editor);
    let answerFirst: (overlay: TitleOverlay | null) => void = () => undefined;
    const box = (x: number): TitleOverlay => ({
      clipId: 5,
      pictureWidth: 100,
      pictureHeight: 50,
      pictureToCanvas: [1, 0, 0, 1, x, 0],
      restingBounds: [x, 0, x + 100, 50],
    });
    backend.getTitleOverlay
      .mockReturnValueOnce(new Promise((resolve) => (answerFirst = resolve)))
      .mockResolvedValueOnce(box(2));

    const first = tool.refreshOverlay();
    await tool.refreshOverlay();
    answerFirst(box(1));
    await first;

    expect(tool.overlay?.pictureToCanvas[4]).toBe(2);
  });

  it("closes its sheet once it is gone", () => {
    const { editor, tool } = openedOnHello("style");
    editor.view = projectView(7, false);
    tool.viewChanged();
    expect(tool.isOpen).toBe(false);
  });
});
