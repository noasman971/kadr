<!--
  The touch timeline (decision record 0047): the main track's clips under a
  playhead fixed in the middle. One finger slides the timeline (moving the
  playhead), two pinch to zoom, a tap selects a clip, and the selected clip's
  handles trim its edges: the clip follows the finger, and letting go sends the
  trim, the rest of the track following (ripple). Each clip is tiled with
  thumbnails of its file (decision record 0049), its colour showing where one
  is not made yet.

  Above the main track, each subtitle track is a lane of cues (phase 9i): a tap
  selects a cue, a second tap opens its words, and the selected cue's handles
  move its edges, between the cues around it, without moving anything else.

  An edge a finger moves, on any lane, lands on the other clips' edges, on the
  playhead and on the beats, and holds there: a yellow line crosses the lanes
  and the phone clicks (decision record 0148, `edgeMagnet.ts`).

  Above them, each title track is a lane of titles (phase 9l, decision record
  0150): a tap selects a title, a second tap opens its words, its handles move
  its edges, and a finger on it moves it along its lane, between the clips
  around it. Between the two, each track of overlays (videos and photos laid over
  the main one, decision record 0157) is a lane of small filmstrips, moved and
  trimmed the same way, within what their files hold.

  Under it, each audio track is a lane of sounds (phase 9k, decision record
  0141): the selected sound follows a finger along its lane and its handles
  trim it, without moving anything else. A long press on a main-track clip
  turns the track into a row of blocks, one per clip, and the pressed one
  follows the finger to its new place. The speaker at the left silences the
  main track's videos, the music playing on, and goes with the first clip as
  the timeline slides.
  With no sound yet, the lane under the main track offers to add one; the plus
  over the main track's right end adds videos and photos.

  Each cut of the main track has a white mark (phase 9o, decision record
  0151), with a bow tie when the cut has a transition: a tap on it opens the
  cut's transition sheet. The selected clip's handles take the place of the
  marks at its edges.

  A long press on a clip of the main track, released without moving, opens
  its menu (phase 9n, decision record 0153): Duplicate, Freeze frame, Replace,
  Mirror.

  The selected clip, title, overlay or sound shows its keyframes as small diamonds
  (phase 9r, decision record 0144): a tap on one takes the playhead there.

  Its look (decision record 0147): the filmstrips carry no name, the selected
  clip's white frame says how long it is, and the lanes are plain blocks of
  one colour each, a sound's with its waveform. It stays here while the preview
  has the whole screen (`isHidden`), with its zoom and its pictures.
-->
<script lang="ts">
  import { onDestroy, onMount } from "svelte";

  import type { ClipView, TrackView } from "$desktop/api/types";
  import { rangeOnClipBox, unsureRangesOfClip } from "$desktop/blur/unsureMoments";
  import { beatMarksOf } from "$desktop/sound/beatMarks";
  import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";
  import { cutsOf } from "$desktop/transitions/cuts";

  import { getThumbnail, getWaveform } from "../api/editorBackend";
  import { swallowClickAfterLift } from "../gestures/ghostClick";
  import { EdgeMagnet, type MovedEdges } from "../gestures/edgeMagnet";
  import { hapticGrab, hapticTick } from "../gestures/haptics";
  import { PICTURE_VALUES, SOUND_VALUES, keyframeOffsetsOfValues } from "../state/keyframeTool.svelte";
  import { cutUnderFinger, markedCutsOf, passesCut } from "../editing/cutMarks";
  import {
    AUDIO_LANE_STEP,
    audioStartAfterMove,
    audioTimesAfterTrim,
    audioTracksOf,
    type ClipTimes,
  } from "../editing/audioLanes";
  import { clipAt, clipOf, durationAfterTrim, frameRateOf, mainTrackOf, type ClipEdge } from "../editing/mainTrack";
  import {
    LONG_PRESS_MILLISECONDS,
    clipsInNewOrder,
    placeAtX,
    placeOf,
    reorderRowFor,
    type ReorderRow,
  } from "../editing/mainTrackOrder";
  import {
    overlayLaneUnderFinger,
    overlayLanesHeightOf,
    overlayLanesOf,
    overlayTimesAfterTrim,
    overlayTracksOf,
  } from "../editing/overlayLanes";
  import {
    SUBTITLE_LANE_STEP,
    cueAt,
    cueOf,
    cueTimesAfterTrim,
    laneUnderFinger,
    subtitleTracksOf,
    timelineLanesOf,
    type CueTimes,
    type TimelineLanes,
  } from "../editing/subtitleLanes";
  import { ThumbnailCache } from "../editing/thumbnailCache";
  import {
    TITLE_LANE_STEP,
    laneClipAt,
    titleLaneUnderFinger,
    titleLanesOf,
    titleMoveRequestOf,
    titleStartAfterMove,
    titleTracksOf,
    titleTrimRequestOf,
  } from "../editing/titleLanes";
  import { thumbnailTilesOf, tileWidthFor } from "../editing/thumbnailTiles";
  import { waveformBarsOf } from "../editing/waveformBars";
  import { visibleClipsOf } from "../editing/visibleClips";
  import { WaveformCache } from "../editing/waveformCache";
  import {
    edgeUnderFinger,
    isTap,
    ticksAtX,
    ticksOfMove,
    xOfTicks,
    type TimelinePlace,
  } from "../editing/touchTimeline";
  import {
    distanceBetween,
    rulerStepSeconds,
    ticksAfterStripDrag,
    zoomAfterPinch,
    type TouchPoint,
  } from "../gestures/timelineGestures";
  import { translate } from "../i18n/translate";
  import { editorSession } from "../state/editorSession.svelte";
  import Icon from "./Icon.svelte";

  /** Zoom when a project opens: about seven seconds across a phone. */
  const STARTING_PIXELS_PER_SECOND = 60;
  const RULER_HEIGHT = 24;
  const BOTTOM_MARGIN = 10;
  /** The corners of clips and lanes. */
  const CLIP_RADIUS = 5;
  const HANDLE_WIDTH = 16;
  const HANDLE_LINE_HEIGHT = 14;
  /** The side of the mark on a cut. */
  const CUT_MARK_SIZE = 20;
  /** How far from a keyframe's diamond a tap still reaches it, in CSS pixels. */
  const KEYFRAME_REACH = 14;
  /** A moment to check stays visible however far the timeline is zoomed out. */
  const MOMENT_TO_CHECK_MINIMUM_WIDTH = 3;
  /** The span over which the timeline's scale is measured for beat markers: one second, in ticks. */
  const BEAT_SCALE_TICKS = 705_600_000;
  /** Half a keyframe's diamond, in CSS pixels. */
  const KEYFRAME_MARK_RADIUS = 6;
  /** The size of the videos' speaker, in CSS pixels (a thumb's target). */
  const SPEAKER_SIZE = 44;

  interface Props {
    isHidden?: boolean;
  }

  let { isHidden = false }: Props = $props();

  let canvas: HTMLCanvasElement | undefined = $state();
  let pixelsPerSecond = $state(STARTING_PIXELS_PER_SECOND);
  let cssWidth = $state(0);
  let cssHeight = $state(0);
  /** The clip being trimmed and its length so far (`null`: none). */
  let trim = $state<{ clipId: number; edge: ClipEdge; durationTicks: number } | null>(null);
  /** The cue whose edge a finger moves, how far and its times so far (`null`: none). */
  let cueTrim = $state<{ clipId: number; movedTicks: number; times: CueTimes } | null>(null);
  /** The title or the overlay whose edge or place a finger moves and its times so far (`null`: none). */
  let titleChange = $state<{ clipId: number; times: ClipTimes } | null>(null);
  /** The sound a finger moves or trims and its times so far (`null`: none). */
  let audioDrag = $state<{ clipId: number; times: ClipTimes } | null>(null);
  /** The main-track clip a long press lifted, the place it would take, and the finger (`null`: none). */
  let reorder = $state<{ clipId: number; place: number; fingerX: number; row: ReorderRow } | null>(null);
  /** The moment an edge under the finger is held on, shown by a line (`null`: none). */
  let landedAt = $state<number | null>(null);
  let magnet = new EdgeMagnet();
  let longPressTimer: ReturnType<typeof setTimeout> | null = null;
  let resizeObserver: ResizeObserver | null = null;

  const fingers = new Map<number, TouchPoint>();
  type Gesture =
    | { kind: "none" }
    | { kind: "slide"; startX: number; startY: number; ticksAtStart: number; isTapSoFar: boolean }
    | { kind: "trim"; clip: ClipView; edge: ClipEdge; startX: number; startY: number; isTapSoFar: boolean }
    | { kind: "cueTrim"; cue: ClipView; edge: ClipEdge; startX: number; startY: number; isTapSoFar: boolean }
    | {
        /** A title or an overlay: what is above the main track moves freely along its lane. */
        kind: "title";
        title: ClipView;
        track: TrackView;
        /** The edge moved, or `null` when the whole clip moves. */
        edge: ClipEdge | null;
        startX: number;
        startY: number;
        isTapSoFar: boolean;
      }
    | { kind: "audioMove"; clip: ClipView; startX: number; startY: number; isTapSoFar: boolean }
    | { kind: "audioTrim"; clip: ClipView; edge: ClipEdge; startX: number }
    | {
        kind: "reorder";
        startX: number;
        startY: number;
        /** Whether the finger is still where it pressed: lifted so, the clip's menu opens (phase 9n). */
        isTapSoFar: boolean;
      }
    | { kind: "pinch"; distanceAtStart: number; zoomAtStart: number };
  let gesture: Gesture = { kind: "none" };

  /** The fingers do `next` from now on, holding `heldClipId` when it changes a clip: the session leaves it selected. */
  function startGesture(next: Gesture, heldClipId: number | null = null): void {
    gesture = next;
    editorSession.heldClipId = heldClipId;
    magnet = new EdgeMagnet();
    landedAt = null;
  }

  /** Where the edges `moved` go when the finger moved by `movedTicks`: on a moment close enough to hold them, if any. */
  function pullEdges<T extends ClipTimes>(
    moved: MovedEdges,
    movedTicks: number,
    timesAfter: (movedTicks: number, isExact: boolean) => T,
  ): T {
    if (!view) {
      return timesAfter(movedTicks, false);
    }
    const times = magnet.pull(moved, { view, playheadTicks: editorSession.playheadTicks, pixelsPerSecond }, movedTicks, timesAfter);
    landedAt = magnet.landedAt;
    return times;
  }

  const view = $derived(editorSession.view);
  const subtitleTracks = $derived(view ? subtitleTracksOf(view) : []);
  const titleTracks = $derived(view ? titleTracksOf(view) : []);
  const overlayTracks = $derived(view ? overlayTracksOf(view) : []);
  const audioTracks = $derived(view ? audioTracksOf(view) : []);
  /** What the videos' speaker shows; without a sound of theirs there is no speaker. */
  const videosSound = $derived(editorSession.videosSound);
  /** Whether the lane under the main track offers a sound: none was added yet. */
  const offersSound = $derived(audioTracks.length === 0 && (view?.durationTicks ?? 0) > 0);
  /** The sound lanes, the one that offers a sound included. */
  const audioLaneCount = $derived(offersSound ? 1 : audioTracks.length);
  const middleOfMainLane = $derived.by(() => {
    const layout = lanes();
    return layout.mainTop + layout.mainHeight / 2;
  });
  /** Where the speaker is: just before the first clip, going with it. */
  const speakerLeft = $derived(xOf(0, place()) - SPEAKER_SIZE - HANDLE_WIDTH - 6);

  /** The project opening the thumbnails belong to: another one clears them (its media numbers name other files). */
  let openingOfThumbnails: number | null = null;
  /** Counts the thumbnails arrived, at most one redraw a frame: reading it makes the timeline draw again. */
  let thumbnailArrivals = $state(0);
  let isRedrawAsked = false;
  const thumbnails = new ThumbnailCache<ImageBitmap>({
    fetchThumbnail: (request) =>
      getThumbnail(openingOfThumbnails, request.mediaId, request.sourceTimeTicks, request.maxWidth, request.maxHeight),
    onArrived: () => {
      if (!isRedrawAsked) {
        isRedrawAsked = true;
        requestAnimationFrame(() => {
          isRedrawAsked = false;
          thumbnailArrivals += 1;
        });
      }
    },
    onForgotten: (picture) => picture.close(),
  });

  const waveforms = new WaveformCache({
    fetchWaveform: (mediaId) => getWaveform(openingOfThumbnails, mediaId),
    onArrived: () => (thumbnailArrivals += 1),
  });

  onMount(() => {
    if (!canvas) {
      return;
    }
    resizeObserver = new ResizeObserver(([entry]) => {
      if (entry) {
        cssWidth = entry.contentRect.width;
        cssHeight = entry.contentRect.height;
      }
    });
    resizeObserver.observe(canvas);
  });

  onDestroy(() => {
    resizeObserver?.disconnect();
    stopLongPress();
    startGesture({ kind: "none" });
    thumbnails.clear();
  });

  $effect(() => {
    void thumbnailArrivals;
    draw(editorSession.playheadTicks, pixelsPerSecond, cssWidth, cssHeight, editorSession.selectedClipId, {
      trimmed: trim,
      cueTrimmed: cueTrim,
      titleChanged: titleChange,
      audioDragged: audioDrag,
      reordered: reorder,
      landed: landedAt,
    });
  });

  function place(): TimelinePlace {
    return { centerX: cssWidth / 2, playheadTicks: editorSession.playheadTicks, pixelsPerSecond };
  }

  function lanes(): TimelineLanes {
    return timelineLanesOf(subtitleTracks.length, cssHeight, heightAboveSubtitles(), BOTTOM_MARGIN, audioLaneCount);
  }

  /** The title lanes, under the ruler. */
  function titleLanes(): Array<{ top: number; height: number }> {
    return titleLanesOf(titleTracks.length, RULER_HEIGHT);
  }

  /** The overlay lanes, under the title lanes. */
  function overlayLanes(): Array<{ top: number; height: number }> {
    return overlayLanesOf(overlayTracks.length, RULER_HEIGHT + titleTracks.length * TITLE_LANE_STEP);
  }

  /** What the subtitle lanes and the main track sit under: the ruler, the title lanes and the overlay lanes. */
  function heightAboveSubtitles(): number {
    return RULER_HEIGHT + titleTracks.length * TITLE_LANE_STEP + overlayLanesHeightOf(overlayTracks.length);
  }

  /** The track of the title lane or the overlay lane at the height `y`; `null` when neither is there. */
  function freeTrackAt(y: number): TrackView | null {
    const titleLane = titleLaneUnderFinger(y, titleLanes());
    if (titleLane !== null) {
      return titleTracks[titleLane] ?? null;
    }
    const overlayLane = overlayLaneUnderFinger(y, overlayLanes());
    return overlayLane === null ? null : (overlayTracks[overlayLane] ?? null);
  }

  /** The clips as drawn: a clip being trimmed has its new length, and later clips follow an end trim. */
  function drawnClips(clips: ClipView[], trimmed: typeof trim): Array<{ clip: ClipView; start: number; end: number }> {
    let shift = 0;
    return clips.map((clip) => {
      const start = clip.startTicks + shift;
      let end = start + clip.durationTicks;
      if (trimmed && trimmed.clipId === clip.id) {
        if (trimmed.edge === "end") {
          end = start + trimmed.durationTicks;
          shift = trimmed.durationTicks - clip.durationTicks;
        } else {
          // The start follows the finger; the clip closes up when the trim is sent.
          return { clip, start: end - trimmed.durationTicks, end };
        }
      }
      return { clip, start, end };
    });
  }

  /** What fingers are changing, drawn before it is sent. */
  interface Changing {
    trimmed: typeof trim;
    cueTrimmed: typeof cueTrim;
    titleChanged: typeof titleChange;
    audioDragged: typeof audioDrag;
    reordered: typeof reorder;
    landed: number | null;
  }

  /** The theme's values read so far: it never changes (decision record 0145), and asking the page takes longer than drawing a clip. */
  const themeValues = new Map<string, string>();

  /** The theme's value `name`, for example a colour. */
  function themeValue(name: string): string {
    const known = themeValues.get(name);
    if (known !== undefined || !canvas) {
      return known ?? "";
    }
    const value = getComputedStyle(canvas).getPropertyValue(name).trim();
    if (value !== "") {
      themeValues.set(name, value);
    }
    return value;
  }

  /** Draws the timeline, on a canvas as large as its place on the screen. */
  function draw(
    playheadTicks: number,
    zoom: number,
    width: number,
    height: number,
    selectedClipId: number | null,
    changing: Changing,
  ): void {
    const context = canvas?.getContext("2d");
    if (!canvas || !context || width === 0 || height === 0) {
      return;
    }
    const ratio = window.devicePixelRatio;
    const [pixelWidth, pixelHeight] = [Math.round(width * ratio), Math.round(height * ratio)];
    // Only when its size changed: a canvas given a size gets new memory, at each frame of a slide otherwise.
    if (canvas.width !== pixelWidth || canvas.height !== pixelHeight) {
      canvas.width = pixelWidth;
      canvas.height = pixelHeight;
    }
    // What a drawing leaves behind (its font, its line ends) is not for the next one.
    context.save();
    context.clearRect(0, 0, pixelWidth, pixelHeight);
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    try {
      drawTimeline(context, playheadTicks, zoom, width, height, selectedClipId, changing);
    } finally {
      context.restore();
    }
  }

  /** Draws the timeline on an empty `context`, in CSS pixels. */
  function drawTimeline(
    context: CanvasRenderingContext2D,
    playheadTicks: number,
    zoom: number,
    width: number,
    height: number,
    selectedClipId: number | null,
    { trimmed, cueTrimmed, titleChanged, audioDragged, reordered, landed }: Changing,
  ): void {
    const color = themeValue;
    const where: TimelinePlace = { centerX: width / 2, playheadTicks, pixelsPerSecond: zoom };
    const track = view ? mainTrackOf(view) : null;
    const layout = timelineLanesOf(subtitleTracks.length, height, heightAboveSubtitles(), BOTTOM_MARGIN, audioLaneCount);
    const clipTop = layout.mainTop;
    const clipHeight = layout.mainHeight;
    const opening = view?.openingIdentity ?? null;
    if (opening !== openingOfThumbnails) {
      thumbnails.clear();
      waveforms.clear();
      openingOfThumbnails = opening;
    }

    context.font = laneFont(color);
    context.textBaseline = "middle";
    // While the main track is reordered, the other lanes step back.
    context.globalAlpha = reordered ? 0.35 : 1;
    const lanesOfTitles = titleLanes();
    titleTracks.forEach((titleTrack, index) => {
      const lane = lanesOfTitles[index];
      if (lane) {
        drawTitles(context, titleTrack.clips, lane, where, width, selectedClipId, titleChanged, color);
      }
    });
    const lanesOfOverlays = overlayLanes();
    overlayTracks.forEach((overlayTrack, index) => {
      const lane = lanesOfOverlays[index];
      if (lane) {
        drawOverlays(context, overlayTrack.clips, lane, where, width, selectedClipId, titleChanged, color);
      }
    });
    subtitleTracks.forEach((subtitleTrack, index) => {
      const lane = layout.subtitleLanes[index];
      if (lane) {
        drawCues(context, subtitleTrack.clips, lane, where, width, selectedClipId, cueTrimmed, color);
      }
    });
    audioTracks.forEach((soundTrack, index) => {
      const lane = layout.audioLanes[index];
      if (lane) {
        drawSounds(context, soundTrack.clips, lane, where, width, selectedClipId, audioDragged, soundTrack.isMuted, color);
      }
    });
    const offeredLane = offersSound ? layout.audioLanes[0] : undefined;
    if (offeredLane && !reordered) {
      drawOfferedSound(context, offeredLane, where, width, color);
    }
    context.globalAlpha = 1;
    if (reordered && track) {
      drawReorderRow(context, track, reordered, { top: clipTop, height: clipHeight }, color);
      drawRuler(context, where, width, color);
      return;
    }
    for (const { clip, start, end } of drawnClips(track?.clips ?? [], trimmed)) {
      const left = xOf(start, where);
      const right = xOf(end, where);
      if (right < 0 || left > width) {
        continue;
      }
      const isSelected = clip.id === selectedClipId;
      const isPhoto = clip.kind === "image";
      context.fillStyle = color(isPhoto ? "--color-clip-image" : "--color-clip-video");
      context.beginPath();
      context.roundRect(left + 1, clipTop, Math.max(2, right - left - 2), clipHeight, CLIP_RADIUS);
      context.fill();
      drawThumbnails(context, clip, { left, right, top: clipTop, height: clipHeight }, width, zoom, trimmed);
      drawMomentsToCheck(context, clip, { left, right, bottom: clipTop + clipHeight }, where, color);
      drawBeats(context, clip, { left, right, top: clipTop, height: clipHeight }, where, color);
    }

    if (track && !trimmed) {
      drawCutMarks(context, track, { top: clipTop, height: clipHeight }, where, width, color);
    }

    // Last, so that neither the clips beside it nor the cut marks lie over its handles.
    const selected = drawnClips(track?.clips ?? [], trimmed).find(({ clip }) => clip.id === selectedClipId);
    if (selected) {
      const left = xOf(selected.start, where);
      const right = xOf(selected.end, where);
      drawHandles(context, left, right, clipTop, clipHeight, color);
      drawLength(context, selected.end - selected.start, left, right, clipTop, color);
      if (trimmed?.clipId !== selected.clip.id) {
        drawKeyframes(context, selected.clip, { top: clipTop, height: clipHeight }, where, color);
      }
    }

    drawRuler(context, where, width, color);

    context.strokeStyle = color("--color-playhead");
    context.lineWidth = 2;
    context.lineCap = "round";
    context.beginPath();
    context.moveTo(where.centerX, RULER_HEIGHT - 2);
    context.lineTo(where.centerX, height - 2);
    context.stroke();
    context.lineCap = "butt";

    // Over the playhead: an edge may be held on it.
    if (landed !== null) {
      const x = xOf(landed, where);
      context.strokeStyle = color("--color-guide");
      context.beginPath();
      context.moveTo(x, RULER_HEIGHT - 2);
      context.lineTo(x, height - 2);
      context.stroke();
    }
  }

  /** The words on the lanes. */
  function laneFont(color: (name: string) => string): string {
    return `500 12px ${color("--font-ui") || "sans-serif"}`;
  }

  /**
   * A mark on each cut of the main track, in the lane's middle: a small white
   * square, with a bow tie when the cut has a transition and a line otherwise,
   * so that a cut is found (and tapped) on a phone.
   */
  function drawCutMarks(
    context: CanvasRenderingContext2D,
    track: TrackView,
    lane: { top: number; height: number },
    where: TimelinePlace,
    width: number,
    color: (name: string) => string,
  ): void {
    const size = CUT_MARK_SIZE;
    const middle = lane.top + lane.height / 2;
    context.save();
    context.lineCap = "round";
    context.lineJoin = "round";
    for (const cut of markedCutsOf(track, editorSession.selectedClipId)) {
      const x = xOf(cut.ticks, where);
      if (x < -size || x > width + size) {
        continue;
      }
      context.beginPath();
      context.roundRect(x - size / 2, middle - size / 2, size, size, 5);
      context.fillStyle = color("--color-chosen");
      context.fill();
      context.fillStyle = color("--color-on-chosen");
      context.strokeStyle = color("--color-on-chosen");
      context.beginPath();
      if (cut.transition) {
        // A bow tie: two triangles meeting at the cut.
        context.lineWidth = 1;
        context.moveTo(x - 5, middle - 4);
        context.lineTo(x, middle);
        context.lineTo(x - 5, middle + 4);
        context.closePath();
        context.moveTo(x + 5, middle - 4);
        context.lineTo(x, middle);
        context.lineTo(x + 5, middle + 4);
        context.closePath();
        context.fill();
      } else {
        context.lineWidth = 2;
        context.moveTo(x, middle - 4);
        context.lineTo(x, middle + 4);
      }
      context.stroke();
    }
    context.restore();
  }

  /**
   * The moments a clip's blurs should be checked at (phase 9j): hatched bands
   * along the clip's bottom, amber where the tracker was unsure, red and
   * taller where it lost the face, with a "!" where there is room, so that
   * they do not rely on colour alone.
   */
  function drawMomentsToCheck(
    context: CanvasRenderingContext2D,
    clip: ClipView,
    box: { left: number; right: number; bottom: number },
    where: TimelinePlace,
    color: (name: string) => string,
  ): void {
    for (const { range } of unsureRangesOfClip(clip)) {
      const onBox = rangeOnClipBox(clip, range);
      const bandLeft = Math.max(xOf(onBox.startTicks, where), box.left + 1);
      const bandRight = Math.min(Math.max(xOf(onBox.endTicks, where), bandLeft + MOMENT_TO_CHECK_MINIMUM_WIDTH), box.right - 1);
      if (bandRight <= bandLeft) {
        continue;
      }
      const isLost = range.confidence === "lost";
      const height = isLost ? 10 : 7;
      const top = box.bottom - height;
      context.save();
      context.beginPath();
      context.rect(bandLeft, top, bandRight - bandLeft, height);
      context.clip();
      context.fillStyle = color(isLost ? "--color-danger" : "--color-warning");
      context.fillRect(bandLeft, top, bandRight - bandLeft, height);
      context.strokeStyle = color("--color-bg-inset");
      context.lineWidth = 2;
      context.beginPath();
      for (let x = bandLeft - height; x < bandRight; x += 6) {
        context.moveTo(x, box.bottom);
        context.lineTo(x + height, top);
      }
      context.stroke();
      context.restore();
      if (bandRight - bandLeft >= 14) {
        context.fillStyle = color("--color-over-video");
        context.font = `bold ${height + 2}px ${color("--font-ui") || "sans-serif"}`;
        context.textAlign = "center";
        context.fillText("!", (bandLeft + bandRight) / 2, top - 5);
        context.textAlign = "start";
        context.font = laneFont(color);
      }
    }
  }

  /**
   * A clip's beat markers (phase 9q, decision record 0112): thin lines rising
   * from its bottom, taller for the more marked beats, as on the computer
   * (`$desktop/sound/beatMarks.ts` leaves out the ones too close together).
   */
  function drawBeats(
    context: CanvasRenderingContext2D,
    clip: ClipView,
    box: { left: number; right: number; top: number; height: number },
    where: TimelinePlace,
    color: (name: string) => string,
  ): void {
    if (!clip.beats) {
      return;
    }
    const clipLeft = xOf(clip.startTicks, where);
    const pixelsPerTick = (xOf(clip.startTicks + BEAT_SCALE_TICKS, where) - clipLeft) / BEAT_SCALE_TICKS;
    const marks = beatMarksOf(clip, pixelsPerTick, box.left - clipLeft, box.right - clipLeft);
    context.save();
    context.globalAlpha *= 0.75;
    context.fillStyle = color("--color-over-video");
    for (const mark of marks) {
      const markHeight = box.height * (0.35 + mark.strength * 0.4);
      context.fillRect(Math.round(clipLeft + mark.left), box.top + box.height - markHeight, 1.5, markHeight);
    }
    context.restore();
  }

  /**
   * The white frame of what is selected and its two handles, outside it so that
   * its first and last pictures stay in sight, each with a dark line showing
   * where to hold it.
   */
  function drawHandles(
    context: CanvasRenderingContext2D,
    left: number,
    right: number,
    top: number,
    height: number,
    color: (name: string) => string,
  ): void {
    const middle = top + height / 2;
    context.strokeStyle = color("--color-chosen");
    context.lineWidth = 2;
    context.strokeRect(left, top - 1, Math.max(0, right - left), height + 2);
    const lineHeight = Math.min(HANDLE_LINE_HEIGHT, height / 2);
    for (const side of ["left", "right"] as const) {
      const handleLeft = side === "left" ? left - HANDLE_WIDTH : right;
      context.fillStyle = color("--color-chosen");
      context.beginPath();
      context.roundRect(handleLeft, top - 2, HANDLE_WIDTH, height + 4, side === "left" ? [6, 0, 0, 6] : [0, 6, 6, 0]);
      context.fill();
      context.fillStyle = color("--color-on-chosen");
      context.beginPath();
      context.roundRect(handleLeft + HANDLE_WIDTH / 2 - 1, middle - lineHeight / 2, 2, lineHeight, 1);
      context.fill();
    }
  }

  /** How long the selected clip is, in its top right corner, where there is room. */
  function drawLength(
    context: CanvasRenderingContext2D,
    durationTicks: number,
    left: number,
    right: number,
    top: number,
    color: (name: string) => string,
  ): void {
    const words = translate("editor.seconds", { seconds: (durationTicks / TICKS_PER_SECOND).toFixed(1) });
    const plateWidth = context.measureText(words).width + 10;
    if (right - left < plateWidth + 12) {
      return;
    }
    context.fillStyle = "rgba(0, 0, 0, 0.6)";
    context.beginPath();
    context.roundRect(right - plateWidth - 5, top + 5, plateWidth, 18, 4);
    context.fill();
    context.fillStyle = color("--color-over-video");
    context.fillText(words, right - plateWidth, top + 14.5);
  }

  /** The moments of `clip` with a keyframe, its picture's and its volume's, as diamonds along its middle. */
  function drawKeyframes(
    context: CanvasRenderingContext2D,
    clip: ClipView,
    lane: { top: number; height: number },
    where: TimelinePlace,
    color: (name: string) => string,
  ): void {
    const middle = lane.top + lane.height / 2;
    context.save();
    context.fillStyle = color("--color-chosen");
    context.strokeStyle = color("--color-on-chosen");
    context.lineWidth = 2;
    for (const offset of keyframeOffsetsOfValues(clip, [...PICTURE_VALUES, ...SOUND_VALUES])) {
      const x = xOf(clip.startTicks + offset, where);
      context.beginPath();
      context.moveTo(x, middle - KEYFRAME_MARK_RADIUS);
      context.lineTo(x + KEYFRAME_MARK_RADIUS, middle);
      context.lineTo(x, middle + KEYFRAME_MARK_RADIUS);
      context.lineTo(x - KEYFRAME_MARK_RADIUS, middle);
      context.closePath();
      context.stroke();
      context.fill();
    }
    context.restore();
  }

  /** The lane under the main track while the project has no sound of its own: a tap on it adds one. */
  function drawOfferedSound(
    context: CanvasRenderingContext2D,
    lane: { top: number; height: number },
    where: TimelinePlace,
    width: number,
    color: (name: string) => string,
  ): void {
    const left = xOf(0, where);
    const right = xOf(view?.durationTicks ?? 0, where);
    if (right < 0 || left > width) {
      return;
    }
    context.fillStyle = color("--color-bg-raised");
    context.beginPath();
    context.roundRect(left + 1, lane.top, Math.max(2, right - left - 2), lane.height, CLIP_RADIUS);
    context.fill();
    context.save();
    context.clip();
    context.fillStyle = color("--color-text-secondary");
    context.fillText(`+  ${translate("editor.addSound")}`, Math.max(left, 0) + 12, lane.top + lane.height / 2);
    context.restore();
  }

  /**
   * A lane's block, without an outline: its colour says what it is. Answers
   * whether any of it is on the screen, its box then the clip for what goes in it.
   */
  function drawLaneBlock(
    context: CanvasRenderingContext2D,
    lane: { top: number; height: number },
    left: number,
    right: number,
    fill: string,
  ): void {
    context.fillStyle = fill;
    context.beginPath();
    context.roundRect(left + 1, lane.top, Math.max(2, right - left - 2), lane.height, CLIP_RADIUS);
    context.fill();
  }

  /** Words on a lane's block, kept in sight while the block slides under the screen's left. */
  function drawLaneWords(
    context: CanvasRenderingContext2D,
    words: string,
    lane: { top: number; height: number },
    left: number,
    right: number,
    color: (name: string) => string,
  ): void {
    context.save();
    context.beginPath();
    context.rect(left + 2, lane.top, Math.max(0, right - left - 8), lane.height);
    context.clip();
    context.fillStyle = color("--color-over-video");
    context.fillText(words, Math.max(left, 0) + 9, lane.top + lane.height / 2 + 0.5);
    context.restore();
  }

  /** A sound's waveform, rising from its block's bottom under its name; nothing until it is made. */
  function drawWaveform(
    context: CanvasRenderingContext2D,
    sound: ClipView,
    lane: { top: number; height: number },
    where: TimelinePlace,
    width: number,
    color: (name: string) => string,
  ): void {
    const media = sound.mediaId === null ? undefined : view?.media.find((item) => item.id === sound.mediaId);
    const waveform = media ? waveforms.waveformFor(media.id, media.filePath) : null;
    if (!waveform) {
      return;
    }
    const left = xOf(sound.startTicks, where);
    const bars = waveformBarsOf(sound, waveform, {
      pixelsPerSecond: where.pixelsPerSecond,
      fromPixel: Math.max(0, -left),
      toPixel: Math.min(xOf(sound.startTicks + sound.durationTicks, where), width) - left,
    });
    context.fillStyle = color("--color-clip-audio-edge");
    context.beginPath();
    for (const bar of bars) {
      const barHeight = Math.max(1, bar.level * (lane.height - 4));
      context.rect(left + bar.left, lane.top + lane.height - barHeight - 1, bar.width, barHeight);
    }
    context.save();
    context.globalAlpha *= 0.75;
    context.fill();
    context.restore();
  }

  /**
   * A sound lane's clips: blocks with their waveforms and names, the selected
   * one framed with its handles, the one a finger moves or trims at its new
   * times; a muted track's paler.
   */
  function drawSounds(
    context: CanvasRenderingContext2D,
    sounds: ClipView[],
    lane: { top: number; height: number },
    where: TimelinePlace,
    width: number,
    selectedClipId: number | null,
    audioDragged: typeof audioDrag,
    isMuted: boolean,
    color: (name: string) => string,
  ): void {
    const alphaBefore = context.globalAlpha;
    for (const sound of sounds) {
      const times =
        audioDragged && audioDragged.clipId === sound.id
          ? audioDragged.times
          : { startTicks: sound.startTicks, endTicks: sound.startTicks + sound.durationTicks };
      const left = xOf(times.startTicks, where);
      const right = xOf(times.endTicks, where);
      if (right < 0 || left > width) {
        continue;
      }
      const isSelected = sound.id === selectedClipId;
      context.globalAlpha = alphaBefore * (isMuted ? 0.5 : 1);
      drawLaneBlock(context, lane, left, right, color("--color-clip-audio"));
      if (!(audioDragged && audioDragged.clipId === sound.id)) {
        drawWaveform(context, sound, lane, where, width, color);
        drawBeats(context, sound, { left, right, top: lane.top, height: lane.height }, where, color);
      }
      drawLaneWords(context, sound.name, lane, left, right, color);
      if (isSelected) {
        drawHandles(context, left, right, lane.top, lane.height, color);
        if (audioDragged?.clipId !== sound.id) {
          drawKeyframes(context, sound, lane, where, color);
        }
      }
    }
    context.globalAlpha = alphaBefore;
  }

  /**
   * The main track while a clip is reordered: one block per clip in the new
   * order, the lifted one under the finger and its slot left empty.
   */
  function drawReorderRow(
    context: CanvasRenderingContext2D,
    track: TrackView,
    reordered: NonNullable<typeof reorder>,
    lane: { top: number; height: number },
    color: (name: string) => string,
  ): void {
    const { row, place, fingerX, clipId } = reordered;
    const size = Math.min(row.blockSize, lane.height);
    const top = lane.top + (lane.height - size) / 2;
    const ordered = clipsInNewOrder(track, clipId, place);
    ordered.forEach((clip, index) => {
      const left = row.left + index * row.step;
      if (clip.id === clipId) {
        context.fillStyle = color("--color-bg-active");
        context.beginPath();
        context.roundRect(left, top, size, size, 6);
        context.fill();
      } else {
        drawBlock(context, clip, left, top, size, false, color);
      }
    });
    const lifted = track.clips.find((clip) => clip.id === clipId);
    if (lifted) {
      const liftedSize = size + 8;
      drawBlock(context, lifted, fingerX - liftedSize / 2, top - 8, liftedSize, true, color);
    }
  }

  /** One clip as a square block with its first thumbnail. */
  function drawBlock(
    context: CanvasRenderingContext2D,
    clip: ClipView,
    left: number,
    top: number,
    size: number,
    isLifted: boolean,
    color: (name: string) => string,
  ): void {
    context.fillStyle = color(clip.kind === "image" ? "--color-clip-image" : "--color-clip-video");
    context.beginPath();
    context.roundRect(left, top, size, size, 6);
    context.fill();
    const media = clip.mediaId === null ? undefined : view?.media.find((item) => item.id === clip.mediaId);
    if (media && clip.mediaId !== null) {
      const ratio = window.devicePixelRatio;
      const picture = thumbnails.thumbnailFor({
        mediaId: clip.mediaId,
        filePath: media.filePath,
        sourceTimeTicks: clip.sourceStartTicks ?? 0,
        maxWidth: Math.ceil(size * ratio),
        maxHeight: Math.ceil(size * ratio),
      });
      if (picture) {
        context.save();
        context.beginPath();
        context.roundRect(left, top, size, size, 6);
        context.clip();
        drawCovering(context, picture, left, top, size, size);
        context.restore();
      }
    }
    if (isLifted) {
      context.strokeStyle = color("--color-chosen");
      context.lineWidth = 3;
      context.beginPath();
      context.roundRect(left, top, size, size, 6);
      context.stroke();
    }
  }

  /**
   * A subtitle lane's cues: blocks with their words, the selected one outlined
   * with its handles, the one whose edge a finger moves at its new times.
   */
  function drawCues(
    context: CanvasRenderingContext2D,
    cues: ClipView[],
    lane: { top: number; height: number },
    where: TimelinePlace,
    width: number,
    selectedClipId: number | null,
    cueTrimmed: typeof cueTrim,
    color: (name: string) => string,
  ): void {
    // A cue under a finger may be seen where it was not: then none is left out.
    for (const cue of cueTrimmed ? cues : visibleClipsOf(cues, where, width)) {
      const times =
        cueTrimmed && cueTrimmed.clipId === cue.id
          ? cueTrimmed.times
          : { startTicks: cue.startTicks, endTicks: cue.startTicks + cue.durationTicks };
      const left = xOf(times.startTicks, where);
      const right = xOf(times.endTicks, where);
      if (right < 0 || left > width) {
        continue;
      }
      const isSelected = cue.id === selectedClipId;
      drawLaneBlock(context, lane, left, right, color("--color-clip-subtitle"));
      drawLaneWords(context, cueLine(cue), lane, left, right, color);
      if (isSelected) {
        drawHandles(context, left, right, lane.top, lane.height, color);
      }
    }
  }

  /**
   * The titles of a lane, with their words, the selected one outlined with its
   * handles, the one a finger moves at its new times.
   */
  function drawTitles(
    context: CanvasRenderingContext2D,
    clips: ClipView[],
    lane: { top: number; height: number },
    where: TimelinePlace,
    width: number,
    selectedClipId: number | null,
    titleChanged: typeof titleChange,
    color: (name: string) => string,
  ): void {
    for (const clip of clips) {
      const times =
        titleChanged && titleChanged.clipId === clip.id
          ? titleChanged.times
          : { startTicks: clip.startTicks, endTicks: clip.startTicks + clip.durationTicks };
      const left = xOf(times.startTicks, where);
      const right = xOf(times.endTicks, where);
      if (right < 0 || left > width) {
        continue;
      }
      const isSelected = clip.id === selectedClipId;
      drawLaneBlock(context, lane, left, right, color("--color-clip-text"));
      drawLaneWords(context, titleLine(clip), lane, left, right, color);
      if (isSelected) {
        drawHandles(context, left, right, lane.top, lane.height, color);
        if (titleChanged?.clipId !== clip.id) {
          drawKeyframes(context, clip, lane, where, color);
        }
      }
    }
  }

  /**
   * An overlay lane's clips: small filmstrips with a thin outline, the selected
   * one framed with its handles, the one a finger moves at its new times. A title
   * the computer put on the lane is drawn as on its own lanes.
   */
  function drawOverlays(
    context: CanvasRenderingContext2D,
    clips: ClipView[],
    lane: { top: number; height: number },
    where: TimelinePlace,
    width: number,
    selectedClipId: number | null,
    changed: typeof titleChange,
    color: (name: string) => string,
  ): void {
    drawTitles(context, clips.filter((clip) => clip.kind === "text"), lane, where, width, selectedClipId, changed, color);
    const pictures = clips.filter((clip) => clip.kind !== "text");
    // The selected one last: its handles stand over the clips it touches.
    const selectedLast = [
      ...pictures.filter((clip) => clip.id !== selectedClipId),
      ...pictures.filter((clip) => clip.id === selectedClipId),
    ];
    for (const clip of selectedLast) {
      const times =
        changed && changed.clipId === clip.id
          ? changed.times
          : { startTicks: clip.startTicks, endTicks: clip.startTicks + clip.durationTicks };
      const left = xOf(times.startTicks, where);
      const right = xOf(times.endTicks, where);
      if (right < 0 || left > width) {
        continue;
      }
      drawLaneBlock(context, lane, left, right, color(clip.kind === "image" ? "--color-clip-image" : "--color-clip-video"));
      const box = { left, right, top: lane.top, height: lane.height };
      drawThumbnails(context, clip, box, width, where.pixelsPerSecond, startTrimOf(clip, times));
      if (clip.id === selectedClipId) {
        drawHandles(context, left, right, lane.top, lane.height, color);
        if (changed?.clipId !== clip.id) {
          drawKeyframes(context, clip, lane, where, color);
        }
      } else {
        context.strokeStyle = color("--color-border-strong");
        context.lineWidth = 1;
        context.beginPath();
        context.roundRect(left + 1.5, lane.top + 0.5, Math.max(1, right - left - 3), lane.height - 1, CLIP_RADIUS);
        context.stroke();
      }
    }
  }

  /** The trim that gave `clip` the times `times`, when only its start moved: its pictures then start later or earlier. */
  function startTrimOf(clip: ClipView, times: ClipTimes): typeof trim {
    const hasSameEnd = times.endTicks === clip.startTicks + clip.durationTicks;
    return hasSameEnd ? { clipId: clip.id, edge: "start", durationTicks: times.endTicks - times.startTicks } : null;
  }

  /** A title's words on one line. */
  function titleLine(clip: ClipView): string {
    return (clip.text?.text ?? clip.name).replace(/\s+/g, " ").trim();
  }

  /** A cue's words on one line, without their italic and bold marks. */
  function cueLine(cue: ClipView): string {
    return (cue.cueText ?? cue.name).replace(/<\/?[ib]>/gi, "").replace(/\s+/g, " ").trim();
  }

  /**
   * Tiles the clip with thumbnails of the moments of its file it shows
   * (`thumbnailTiles.ts`); the clip's colour stays where one is not made yet.
   */
  function drawThumbnails(
    context: CanvasRenderingContext2D,
    clip: ClipView,
    box: { left: number; right: number; top: number; height: number },
    width: number,
    zoom: number,
    trimmed: typeof trim,
  ): void {
    const mediaId = clip.mediaId;
    const media = mediaId === null ? undefined : view?.media.find((item) => item.id === mediaId);
    if (mediaId === null || !media) {
      return;
    }
    const proportions = media.width && media.height ? media.width / media.height : 16 / 9;
    const tileWidth = tileWidthFor(box.height, proportions);
    const tiles = thumbnailTilesOf(clip, {
      clipWidthInPixels: box.right - box.left,
      visibleStartInPixels: Math.max(0, -box.left),
      visibleWidthInPixels: Math.min(box.right, width) - Math.max(box.left, 0),
      pixelsPerSecond: zoom,
      tileWidthInPixels: tileWidth,
      // A start being trimmed: the clip as drawn starts that much later (earlier while it grows).
      firstTicksInClip:
        trimmed && trimmed.clipId === clip.id && trimmed.edge === "start" ? clip.durationTicks - trimmed.durationTicks : 0,
    });
    const ratio = window.devicePixelRatio;
    context.save();
    context.beginPath();
    context.roundRect(box.left + 1, box.top, Math.max(2, box.right - box.left - 2), box.height, CLIP_RADIUS);
    context.clip();
    for (const tile of tiles) {
      const picture = thumbnails.thumbnailFor({
        mediaId,
        filePath: media.filePath,
        sourceTimeTicks: tile.sourceTimeTicks,
        maxWidth: Math.ceil(tileWidth * ratio),
        maxHeight: Math.ceil(box.height * ratio),
      });
      if (picture) {
        drawCovering(context, picture, box.left + tile.offsetInPixels, box.top, tileWidth, box.height);
      }
    }
    context.restore();
  }

  /** Draws `picture` filling the box, cropped around its middle when their proportions differ. */
  function drawCovering(
    context: CanvasRenderingContext2D,
    picture: ImageBitmap,
    x: number,
    y: number,
    boxWidth: number,
    boxHeight: number,
  ): void {
    const scale = Math.max(boxWidth / picture.width, boxHeight / picture.height);
    const sourceWidth = boxWidth / scale;
    const sourceHeight = boxHeight / scale;
    context.drawImage(
      picture,
      (picture.width - sourceWidth) / 2,
      (picture.height - sourceHeight) / 2,
      sourceWidth,
      sourceHeight,
      x,
      y,
      boxWidth,
      boxHeight,
    );
  }

  function xOf(ticks: number, where: TimelinePlace): number {
    return xOfTicks(ticks, where);
  }

  /** The times along the top, each centred on its moment, with a dot halfway to the next. */
  function drawRuler(
    context: CanvasRenderingContext2D,
    where: TimelinePlace,
    width: number,
    color: (name: string) => string,
  ): void {
    const durationSeconds = (view?.durationTicks ?? 0) / TICKS_PER_SECOND;
    const step = rulerStepSeconds(where.pixelsPerSecond);
    const firstSecond = Math.max(0, Math.floor(ticksAtX(0, where) / TICKS_PER_SECOND / step) * step);
    const lastSecond = Math.min(durationSeconds, ticksAtX(width, where) / TICKS_PER_SECOND);
    context.fillStyle = color("--color-text-muted");
    context.textBaseline = "middle";
    context.textAlign = "center";
    context.font = `11px ${color("--font-ui") || "sans-serif"}`;
    for (let second = firstSecond; second <= lastSecond + 1e-9; second += step) {
      const x = xOf(second * TICKS_PER_SECOND, where);
      context.fillText(rulerLabel(second, step), x, RULER_HEIGHT / 2);
      const halfway = x + (step * where.pixelsPerSecond) / 2;
      if (second + step / 2 <= durationSeconds) {
        context.beginPath();
        context.arc(halfway, RULER_HEIGHT / 2, 1.2, 0, 2 * Math.PI);
        context.fill();
      }
    }
    context.textAlign = "start";
  }

  function rulerLabel(second: number, step: number): string {
    const minutes = Math.floor(second / 60);
    const seconds = second - minutes * 60;
    const decimals = step < 1 ? (step < 0.5 ? 2 : 1) : 0;
    return `${minutes}:${seconds.toFixed(decimals).padStart(decimals > 0 ? 3 + decimals : 2, "0")}`;
  }

  function pointOf(event: PointerEvent): TouchPoint {
    return { x: event.clientX, y: event.clientY };
  }

  /** The finger's place in the timeline, in CSS pixels from its left. */
  function localX(event: PointerEvent): number {
    return event.clientX - (canvas?.getBoundingClientRect().left ?? 0);
  }

  /** The finger's height in the timeline, in CSS pixels from its top. */
  function localY(event: PointerEvent): number {
    return event.clientY - (canvas?.getBoundingClientRect().top ?? 0);
  }

  /** Whether the finger is on the lane of `trackId`'s cues. */
  function isOnLaneOf(event: PointerEvent, trackId: number): boolean {
    const lane = laneUnderFinger(localY(event), lanes());
    return lane?.kind === "subtitle" && subtitleTracks[lane.laneIndex]?.id === trackId;
  }

  function pressFinger(event: PointerEvent): void {
    if (!view) {
      return;
    }
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    fingers.set(event.pointerId, pointOf(event));
    if (fingers.size >= 2) {
      stopLongPress();
      cancelTrim();
      const [first, second] = [...fingers.values()];
      if (first && second) {
        startGesture({ kind: "pinch", distanceAtStart: distanceBetween(first, second), zoomAtStart: pixelsPerSecond });
      }
      return;
    }
    editorSession.pause();
    if (pressSelectedAboveMain(event)) {
      return;
    }
    const selectedCue = editorSession.selectedCue;
    const cueEdge =
      selectedCue && isOnLaneOf(event, selectedCue.track.id) ? edgeUnderFinger(localX(event), selectedCue.cue, place()) : null;
    if (selectedCue && cueEdge) {
      const { cue } = selectedCue;
      startGesture({ kind: "cueTrim", cue, edge: cueEdge, startX: event.clientX, startY: event.clientY, isTapSoFar: true }, cue.id);
      const times = { startTicks: cue.startTicks, endTicks: cue.startTicks + cue.durationTicks };
      cueTrim = { clipId: cue.id, movedTicks: 0, times };
      return;
    }
    if (pressSelectedSound(event)) {
      return;
    }
    const selected = editorSession.selectedClip;
    const isOnMainLane = laneUnderFinger(localY(event), lanes())?.kind === "main";
    const edge = selected && isOnMainLane ? edgeUnderFinger(localX(event), selected, place()) : null;
    if (selected && edge) {
      startGesture({ kind: "trim", clip: selected, edge, startX: event.clientX, startY: event.clientY, isTapSoFar: true }, selected.id);
      trim = { clipId: selected.id, edge, durationTicks: selected.durationTicks };
      return;
    }
    startGesture({
      kind: "slide",
      startX: event.clientX,
      startY: event.clientY,
      ticksAtStart: editorSession.playheadTicks,
      isTapSoFar: true,
    });
    const track = mainTrackOf(view);
    const pressed = isOnMainLane && track ? clipAt(track, ticksAtX(localX(event), place())) : null;
    if (pressed) {
      startLongPress(pressed.id);
    }
  }

  /**
   * A finger on the selected title or overlay: on a handle it trims that edge,
   * on its body it moves it along its lane (or taps it). Answers whether it
   * started either.
   */
  function pressSelectedAboveMain(event: PointerEvent): boolean {
    const { selectedTitle, selectedOverlay } = editorSession;
    const track = (selectedTitle ?? selectedOverlay)?.track;
    const clip = selectedTitle?.title ?? selectedOverlay?.clip;
    if (!clip || !track || freeTrackAt(localY(event))?.id !== track.id) {
      return false;
    }
    const edge = edgeUnderFinger(localX(event), clip, place());
    const ticks = ticksAtX(localX(event), place());
    if (!edge && (ticks < clip.startTicks || ticks >= clip.startTicks + clip.durationTicks)) {
      return false;
    }
    startGesture({ kind: "title", title: clip, track, edge, startX: event.clientX, startY: event.clientY, isTapSoFar: true }, clip.id);
    return true;
  }

  /**
   * A finger on the selected sound: on a handle it trims that edge, on its
   * body it moves the sound along its lane (or taps it). Answers whether it
   * started either.
   */
  function pressSelectedSound(event: PointerEvent): boolean {
    const selected = editorSession.selectedAudioClip;
    const lane = laneUnderFinger(localY(event), lanes());
    if (!selected || lane?.kind !== "audio" || audioTracks[lane.laneIndex]?.id !== selected.track.id) {
      return false;
    }
    const { clip } = selected;
    const times = { startTicks: clip.startTicks, endTicks: clip.startTicks + clip.durationTicks };
    const edge = edgeUnderFinger(localX(event), clip, place());
    if (edge) {
      startGesture({ kind: "audioTrim", clip, edge, startX: event.clientX }, clip.id);
      audioDrag = { clipId: clip.id, times };
      return true;
    }
    const ticks = ticksAtX(localX(event), place());
    if (ticks < times.startTicks || ticks >= times.endTicks) {
      return false;
    }
    startGesture({ kind: "audioMove", clip, startX: event.clientX, startY: event.clientY, isTapSoFar: true }, clip.id);
    return true;
  }

  /**
   * Lifts `clipId` for reordering once the finger has stayed still long
   * enough; a slide or a second finger before then stops it. Lifted without
   * moving, the press opens the clip's menu instead (phase 9n).
   */
  function startLongPress(clipId: number): void {
    stopLongPress();
    longPressTimer = setTimeout(() => {
      longPressTimer = null;
      const track = view ? mainTrackOf(view) : null;
      const [finger] = [...fingers.values()];
      if (gesture.kind !== "slide" || !gesture.isTapSoFar || fingers.size !== 1 || !finger || !track) {
        return;
      }
      const fingerX = finger.x - (canvas?.getBoundingClientRect().left ?? 0);
      const pressedPlace = placeOf(track, clipId);
      startGesture({ kind: "reorder", startX: gesture.startX, startY: gesture.startY, isTapSoFar: true }, clipId);
      reorder = { clipId, place: pressedPlace, fingerX, row: reorderRowFor(track.clips.length, cssWidth, pressedPlace, fingerX) };
      hapticGrab();
      editorSession.select(clipId);
    }, LONG_PRESS_MILLISECONDS);
  }

  function stopLongPress(): void {
    if (longPressTimer !== null) {
      clearTimeout(longPressTimer);
      longPressTimer = null;
    }
  }

  function moveFinger(event: PointerEvent): void {
    if (!fingers.has(event.pointerId) || !view) {
      return;
    }
    fingers.set(event.pointerId, pointOf(event));
    if (gesture.kind === "slide") {
      if (gesture.isTapSoFar && isTap(gesture.startX, gesture.startY, event.clientX, event.clientY)) {
        return;
      }
      gesture.isTapSoFar = false;
      stopLongPress();
      const from = editorSession.playheadTicks;
      const to = ticksAfterStripDrag(gesture.ticksAtStart, event.clientX - gesture.startX, pixelsPerSecond, view.durationTicks, TICKS_PER_SECOND);
      const track = mainTrackOf(view);
      if (track && passesCut(cutsOf(track), from, to)) {
        hapticTick();
      }
      editorSession.seek(to);
    } else if (gesture.kind === "trim") {
      // A finger that stays within a tap's reach of a handle taps (the clip under it).
      if (gesture.isTapSoFar && isTap(gesture.startX, gesture.startY, event.clientX, event.clientY)) {
        return;
      }
      gesture.isTapSoFar = false;
      const track = mainTrackOf(view);
      // Where it is now: files added before it meanwhile moved it.
      const clip = (track && clipOf(track, gesture.clip.id)) ?? gesture.clip;
      const { edge } = gesture;
      const frameRate = frameRateOf(view);
      const endTicks = clip.startTicks + clip.durationTicks;
      const times = pullEdges({ clip, edges: [edge] }, ticksOfMove(event.clientX - gesture.startX, pixelsPerSecond), (moved, isExact) => {
        const lasting = durationAfterTrim(clip, edge, moved, frameRate, isExact);
        return edge === "start"
          ? { startTicks: endTicks - lasting, endTicks }
          : { startTicks: clip.startTicks, endTicks: clip.startTicks + lasting };
      });
      const durationTicks = times.endTicks - times.startTicks;
      trim = { clipId: clip.id, edge, durationTicks };
      showEdgeFrame(clip, gesture.edge, durationTicks);
    } else if (gesture.kind === "cueTrim") {
      // A finger that has not left the tap's reach may still be a tap (a second
      // tap on a short cue lands within reach of its handles).
      if (gesture.isTapSoFar && isTap(gesture.startX, gesture.startY, event.clientX, event.clientY)) {
        return;
      }
      gesture.isTapSoFar = false;
      const { edge, startX } = gesture;
      const found = cueOf(view, gesture.cue.id);
      if (found) {
        const { track, cue } = found;
        const { durationTicks } = view;
        const frameRate = frameRateOf(view);
        const times = pullEdges({ clip: cue, edges: [edge] }, ticksOfMove(event.clientX - startX, pixelsPerSecond), (moved, isExact) =>
          cueTimesAfterTrim(track, cue, edge, moved, frameRate, durationTicks, isExact),
        );
        const movedTicks =
          edge === "start" ? times.startTicks - cue.startTicks : times.endTicks - (cue.startTicks + cue.durationTicks);
        cueTrim = { clipId: cue.id, movedTicks, times };
      }
    } else if (gesture.kind === "title") {
      if (gesture.isTapSoFar && isTap(gesture.startX, gesture.startY, event.clientX, event.clientY)) {
        return;
      }
      gesture.isTapSoFar = false;
      const { title, track, edge, startX } = gesture;
      const moved = ticksOfMove(event.clientX - startX, pixelsPerSecond);
      const frameRate = frameRateOf(view);
      const times = pullEdges({ clip: title, edges: edge ? [edge] : ["start", "end"] }, moved, (movedTicks, isExact) => {
        if (edge) {
          return overlayTimesAfterTrim(track, title, edge, movedTicks, frameRate, isExact);
        }
        const startTicks = titleStartAfterMove(track, title, movedTicks, frameRate, isExact);
        return { startTicks, endTicks: startTicks + title.durationTicks };
      });
      titleChange = { clipId: title.id, times };
      if (edge && title.kind !== "text") {
        showEdgeFrame(title, edge, times.endTicks - times.startTicks);
      }
    } else if (gesture.kind === "reorder" && reorder) {
      if (gesture.isTapSoFar && isTap(gesture.startX, gesture.startY, event.clientX, event.clientY)) {
        return;
      }
      gesture.isTapSoFar = false;
      const track = mainTrackOf(view);
      const fingerX = localX(event);
      const newPlace = placeAtX(fingerX, reorder.row, track?.clips.length ?? 0);
      if (newPlace !== reorder.place) {
        hapticTick();
      }
      reorder = { ...reorder, fingerX, place: newPlace };
    } else if (gesture.kind === "audioMove") {
      if (gesture.isTapSoFar && isTap(gesture.startX, gesture.startY, event.clientX, event.clientY)) {
        return;
      }
      gesture.isTapSoFar = false;
      const { clip, startX } = gesture;
      const track = audioTracks.find((candidate) => candidate.id === clip.trackId);
      if (track) {
        const frameRate = frameRateOf(view);
        const moved = ticksOfMove(event.clientX - startX, pixelsPerSecond);
        const times = pullEdges({ clip, edges: ["start", "end"] }, moved, (movedTicks, isExact) => {
          const startTicks = audioStartAfterMove(track, clip, movedTicks, frameRate, isExact);
          return { startTicks, endTicks: startTicks + clip.durationTicks };
        });
        audioDrag = { clipId: clip.id, times };
      }
    } else if (gesture.kind === "audioTrim") {
      const { clip, edge, startX } = gesture;
      const track = audioTracks.find((candidate) => candidate.id === clip.trackId);
      if (track) {
        const moved = ticksOfMove(event.clientX - startX, pixelsPerSecond);
        const frameRate = frameRateOf(view);
        const times = pullEdges({ clip, edges: [edge] }, moved, (movedTicks, isExact) =>
          audioTimesAfterTrim(track, clip, edge, movedTicks, frameRate, isExact),
        );
        audioDrag = { clipId: clip.id, times };
      }
    } else if (gesture.kind === "pinch") {
      const [first, second] = [...fingers.values()];
      if (first && second) {
        pixelsPerSecond = zoomAfterPinch(gesture.zoomAtStart, gesture.distanceAtStart, distanceBetween(first, second));
      }
    }
  }

  function liftFinger(event: PointerEvent): void {
    if (!fingers.delete(event.pointerId)) {
      return;
    }
    const finished = gesture;
    startGesture({ kind: "none" });
    stopLongPress();
    if (event.type === "pointercancel") {
      cancelTrim();
      return;
    }
    if (finished.kind === "reorder" && reorder && finished.isTapSoFar) {
      // A long press lifted where it pressed: the clip's menu, under the finger.
      const { clipId } = reorder;
      reorder = null;
      swallowClickAfterLift(window, { x: event.clientX, y: event.clientY });
      editorSession.clipMenu.open(clipId);
      return;
    }
    if (finished.kind === "reorder" && reorder) {
      const sent = reorder;
      void editorSession.reorderClip(sent.clipId, sent.place).finally(() => {
        // Another finger's gesture may have started meanwhile: only what was sent is over.
        reorder = reorder === sent ? null : reorder;
      });
      return;
    }
    if (finished.kind === "audioMove" || finished.kind === "audioTrim") {
      const dragged = audioDrag;
      if (finished.kind === "audioMove" && finished.isTapSoFar) {
        audioDrag = null;
        tapAt(event);
      } else if (dragged && finished.kind === "audioMove") {
        void editorSession.moveAudioClip(dragged.clipId, dragged.times.startTicks).finally(() => {
          audioDrag = audioDrag === dragged ? null : audioDrag;
        });
      } else if (dragged && finished.kind === "audioTrim") {
        void editorSession.trimAudioClip(dragged.clipId, finished.edge, dragged.times).finally(() => {
          audioDrag = audioDrag === dragged ? null : audioDrag;
        });
      }
      return;
    }
    if (
      (finished.kind === "slide" || finished.kind === "trim" || finished.kind === "cueTrim" || finished.kind === "title") &&
      finished.isTapSoFar &&
      view
    ) {
      trim = null;
      cueTrim = null;
      titleChange = null;
      // A tap may open a sheet under the finger, which the click after it would press.
      swallowClickAfterLift(window, { x: event.clientX, y: event.clientY });
      tapAt(event);
    } else if (finished.kind === "title" && titleChange && view) {
      const changed = titleChange;
      const { times } = changed;
      const request =
        finished.edge === null ? titleMoveRequestOf(finished.title, times.startTicks) : titleTrimRequestOf(finished.title, times);
      const sent = request ? editorSession.edit(request, view.openingIdentity) : Promise.resolve([]);
      void sent.finally(() => {
        titleChange = titleChange === changed ? null : titleChange;
      });
    } else if (finished.kind === "trim" && trim) {
      const sent = trim;
      void editorSession.trimClip(sent.clipId, sent.edge, sent.durationTicks).finally(() => {
        trim = trim === sent ? null : trim;
      });
    } else if (finished.kind === "cueTrim" && cueTrim) {
      const sent = cueTrim;
      void editorSession.retimeCue(sent.clipId, finished.edge, sent.movedTicks).finally(() => {
        cueTrim = cueTrim === sent ? null : cueTrim;
      });
    }
  }

  /**
   * A tap selects what is under it: a title or an overlay above the main track
   * or a cue on a subtitle lane (tapping a selected title or cue again opens its
   * words), a sound on a sound lane, a cut's mark (its transition opens) or a
   * clip on the main track, or nothing.
   */
  function tapAt(event: PointerEvent): void {
    if (!view) {
      return;
    }
    const ticks = ticksAtX(localX(event), place());
    const keyframe = keyframeUnderFinger(event);
    if (keyframe !== null) {
      editorSession.seek(keyframe);
      hapticTick();
      return;
    }
    const freeTrack = freeTrackAt(localY(event));
    if (freeTrack) {
      const tapped = laneClipAt(freeTrack, ticks);
      if (tapped?.kind === "text" && tapped.id === editorSession.selectedClipId) {
        editorSession.title.open();
      } else {
        editorSession.select(tapped?.id ?? null);
      }
      return;
    }
    const lane = laneUnderFinger(localY(event), lanes());
    if (lane?.kind === "subtitle") {
      const subtitleTrack = subtitleTracks[lane.laneIndex];
      const tapped = subtitleTrack ? cueAt(subtitleTrack, ticks) : null;
      if (tapped && tapped.id === editorSession.selectedClipId) {
        editorSession.openCueWords();
      } else {
        editorSession.select(tapped?.id ?? null);
      }
      return;
    }
    if (lane?.kind === "audio" && offersSound) {
      if (ticks >= 0 && ticks < view.durationTicks) {
        editorSession.soundFinder.open();
      } else {
        editorSession.select(null);
      }
      return;
    }
    if (lane?.kind === "audio") {
      const soundTrack = audioTracks[lane.laneIndex];
      editorSession.select((soundTrack ? clipAt(soundTrack, ticks) : null)?.id ?? null);
      return;
    }
    const track = lane?.kind === "main" ? mainTrackOf(view) : null;
    const cuts = track ? markedCutsOf(track, editorSession.selectedClipId) : [];
    const cut = cutUnderFinger(localX(event), cuts, (cutTicks) => xOf(cutTicks, place()));
    if (cut) {
      editorSession.transition.openAtCut(cut.before.id);
      return;
    }
    const tapped = track ? clipAt(track, ticks) : null;
    editorSession.select(tapped?.id ?? null);
  }

  /** The moment of the selected clip's keyframe under the finger, on the clip's own lane; `null` when there is none. */
  function keyframeUnderFinger(event: PointerEvent): number | null {
    const target = editorSession.keyframes.selection;
    const box = target ? laneOfClip(target.clip.trackId) : null;
    const y = localY(event);
    if (!target || !box || y < box.top || y > box.top + box.height) {
      return null;
    }
    const x = localX(event);
    let nearest: number | null = null;
    let nearestDistance = KEYFRAME_REACH;
    for (const offset of keyframeOffsetsOfValues(target.clip, [...PICTURE_VALUES, ...SOUND_VALUES])) {
      const ticks = target.clip.startTicks + offset;
      const distance = Math.abs(xOf(ticks, place()) - x);
      if (distance <= nearestDistance) {
        nearest = ticks;
        nearestDistance = distance;
      }
    }
    return nearest;
  }

  /** The lane of track `trackId` on the screen; `null` when it has none. */
  function laneOfClip(trackId: number): { top: number; height: number } | null {
    const titleLane = titleTracks.findIndex((track) => track.id === trackId);
    if (titleLane >= 0) {
      return titleLanes()[titleLane] ?? null;
    }
    const overlayLane = overlayTracks.findIndex((track) => track.id === trackId);
    if (overlayLane >= 0) {
      return overlayLanes()[overlayLane] ?? null;
    }
    const layout = lanes();
    const audioLane = audioTracks.findIndex((track) => track.id === trackId);
    if (audioLane >= 0) {
      return layout.audioLanes[audioLane] ?? null;
    }
    const main = view ? mainTrackOf(view) : null;
    return main?.id === trackId ? { top: layout.mainTop, height: layout.mainHeight } : null;
  }

  function cancelTrim(): void {
    trim = null;
    cueTrim = null;
    titleChange = null;
    audioDrag = null;
    reorder = null;
  }

  /**
   * While a clip gets shorter, the preview shows the frame at its new edge:
   * the first frame it will start on, or the last it will end on. The playhead
   * stays, or the timeline would slide under the finger.
   */
  function showEdgeFrame(clip: ClipView, edge: ClipEdge, durationTicks: number): void {
    if (!view || durationTicks >= clip.durationTicks) {
      return;
    }
    const oneFrame = ticksPerFrame(frameRateOf(view));
    const ticks =
      edge === "start"
        ? clip.startTicks + clip.durationTicks - durationTicks
        : clip.startTicks + durationTicks - oneFrame;
    editorSession.peek(ticks);
  }
</script>

<div class="timeline-area" hidden={isHidden}>
  <canvas
    class="timeline"
    style:--subtitle-lanes-height={`${subtitleTracks.length * SUBTITLE_LANE_STEP}px`}
    style:--title-lanes-height={`${titleTracks.length * TITLE_LANE_STEP}px`}
    style:--overlay-lanes-height={`${overlayLanesHeightOf(overlayTracks.length)}px`}
    style:--audio-lanes-height={`${audioLaneCount * AUDIO_LANE_STEP}px`}
    bind:this={canvas}
    aria-label={translate("editor.timeline")}
    onpointerdown={pressFinger}
    onpointermove={moveFinger}
    onpointerup={liftFinger}
    onpointercancel={liftFinger}
  ></canvas>
  {#if videosSound !== null && !reorder && speakerLeft > -SPEAKER_SIZE}
    <button
      class="speaker"
      type="button"
      style:top={`${middleOfMainLane}px`}
      style:left={`${speakerLeft}px`}
      class:silenced={videosSound === "silenced"}
      aria-label={translate(videosSound === "silenced" ? "editor.turnSoundBackOn" : "editor.silenceVideos")}
      onclick={() => void editorSession.toggleVideosSound()}
    >
      <Icon name={videosSound === "silenced" ? "volumeOff" : "volume"} size={20} />
    </button>
  {/if}
  {#if view && !reorder && !editorSession.isPlaying}
    <button
      class="add"
      type="button"
      style:top={`${middleOfMainLane}px`}
      disabled={editorSession.isBusy}
      aria-label={translate("editor.addMedia")}
      onclick={() => editorSession.addMedia()}
    >
      <span><Icon name="plus" size={22} /></span>
    </button>
  {/if}
</div>

<style>
  .timeline-area {
    flex: 0 0 auto;
    overflow: hidden;
    position: relative;
  }

  .timeline {
    display: block;
    width: 100%;
    height: calc(
      var(--timeline-height) + var(--subtitle-lanes-height, 0px) + var(--title-lanes-height, 0px) +
        var(--overlay-lanes-height, 0px) + var(--audio-lanes-height, 0px)
    );
    touch-action: none;
  }

  .speaker,
  .add {
    position: absolute;
    transform: translateY(-50%);
    display: grid;
    place-items: center;
    border: none;
  }

  /* Before the first clip, going with it as the timeline slides. */
  .speaker {
    width: 44px;
    height: 44px;
    border-radius: var(--control-radius);
    background: var(--color-bg-raised);
    color: var(--color-text);
  }

  .speaker.silenced {
    background: var(--color-chosen);
    color: var(--color-on-chosen);
  }

  /* Over the main track's right end; the finger's target is larger than what is drawn. */
  .add {
    right: 0;
    width: 56px;
    height: 56px;
    padding: 0;
    background: none;
  }

  .add span {
    display: grid;
    place-items: center;
    width: 38px;
    height: 38px;
    border-radius: var(--control-radius);
    background: var(--color-chosen);
    color: var(--color-on-chosen);
    box-shadow: 0 0 0 4px color-mix(in srgb, var(--color-bg-app) 55%, transparent);
    transition: transform var(--duration-fast) var(--easing-standard);
  }

  .add:active span {
    transform: scale(0.92);
  }

  .add:disabled {
    opacity: 0.5;
  }
</style>
