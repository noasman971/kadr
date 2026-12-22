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

  Above them, each title track is a lane of titles (phase 9l, decision record
  0150): a tap selects a title, a second tap opens its words, its handles move
  its edges, and a finger on it moves it along its lane, between the clips
  around it.

  Under it, each audio track is a lane of sounds (phase 9k, decision record
  0141): the selected sound follows a finger along its lane and its handles
  trim it, without moving anything else. A long press on a main-track clip
  turns the track into a row of blocks, one per clip, and the pressed one
  follows the finger to its new place. The speaker at the left mutes every
  track that plays sound.

  Each cut of the main track has a mark (phase 9o, decision record 0151),
  filled when the cut has a transition: a tap on it opens the cut's
  transition sheet.

  A long press on a clip of the main track, released without moving, opens
  its menu (phase 9n, decision record 0153): Duplicate, Freeze frame, Replace,
  Mirror.

  The selected clip, title or sound shows its keyframes as small diamonds
  (phase 9r, decision record 0144): the time row's arrows jump between them.
-->
<script lang="ts">
  import { onDestroy, onMount } from "svelte";

  import type { ClipView, TrackView } from "$desktop/api/types";
  import { rangeOnClipBox, unsureRangesOfClip } from "$desktop/blur/unsureMoments";
  import { beatMarksOf } from "$desktop/sound/beatMarks";
  import { TICKS_PER_SECOND, ticksPerFrame } from "$desktop/time/ticks";

  import { getThumbnail } from "../api/editorBackend";
  import { swallowClickAfterLift } from "../gestures/ghostClick";
  import { PICTURE_VALUES, SOUND_VALUES, keyframeOffsetsOfValues } from "../state/keyframeTool.svelte";
  import { cutUnderFinger, cutsOf } from "../editing/cutMarks";
  import {
    AUDIO_LANE_STEP,
    audioStartAfterMove,
    audioTimesAfterTrim,
    audioTracksOf,
    type ClipTimes,
  } from "../editing/audioLanes";
  import { clipAt, durationAfterTrim, frameRateOf, mainTrackOf, type ClipEdge } from "../editing/mainTrack";
  import {
    LONG_PRESS_MILLISECONDS,
    clipsInNewOrder,
    placeAtX,
    placeOf,
    reorderRowFor,
    type ReorderRow,
  } from "../editing/mainTrackOrder";
  import {
    SUBTITLE_LANE_STEP,
    cueAt,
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
    titleTimesAfterTrim,
    titleTracksOf,
    titleTrimRequestOf,
  } from "../editing/titleLanes";
  import { thumbnailTilesOf, tileWidthFor } from "../editing/thumbnailTiles";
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
  const RULER_HEIGHT = 22;
  const BOTTOM_MARGIN = 10;
  const HANDLE_WIDTH = 14;
  /** A moment to check stays visible however far the timeline is zoomed out. */
  const MOMENT_TO_CHECK_MINIMUM_WIDTH = 3;
  /** The span over which the timeline's scale is measured for beat markers: one second, in ticks. */
  const BEAT_SCALE_TICKS = 705_600_000;
  /** Half a keyframe's diamond, and its centre's height over the clip's bottom, in CSS pixels. */
  const KEYFRAME_MARK_RADIUS = 5;
  const KEYFRAME_MARK_HEIGHT = 9;
  /** The mute-all speaker's size, in CSS pixels (a thumb's target). */
  const SPEAKER_SIZE = 44;

  let canvas: HTMLCanvasElement | undefined = $state();
  let pixelsPerSecond = $state(STARTING_PIXELS_PER_SECOND);
  let cssWidth = $state(0);
  let cssHeight = $state(0);
  /** The clip being trimmed and its length so far (`null`: none). */
  let trim = $state<{ clipId: number; edge: ClipEdge; durationTicks: number } | null>(null);
  /** The cue whose edge a finger moves and its times so far (`null`: none). */
  let cueTrim = $state<{ clipId: number; times: CueTimes } | null>(null);
  /** The title whose edge or place a finger moves and its times so far (`null`: none). */
  let titleChange = $state<{ clipId: number; times: ClipTimes } | null>(null);
  /** The sound a finger moves or trims and its times so far (`null`: none). */
  let audioDrag = $state<{ clipId: number; times: ClipTimes } | null>(null);
  /** The main-track clip a long press lifted, the place it would take, and the finger (`null`: none). */
  let reorder = $state<{ clipId: number; place: number; fingerX: number; row: ReorderRow } | null>(null);
  let longPressTimer: ReturnType<typeof setTimeout> | null = null;
  let resizeObserver: ResizeObserver | null = null;

  const fingers = new Map<number, TouchPoint>();
  type Gesture =
    | { kind: "none" }
    | { kind: "slide"; startX: number; startY: number; ticksAtStart: number; isTapSoFar: boolean }
    | { kind: "trim"; clip: ClipView; edge: ClipEdge; startX: number; startY: number; isTapSoFar: boolean }
    | { kind: "cueTrim"; cue: ClipView; edge: ClipEdge; startX: number; startY: number; isTapSoFar: boolean }
    | {
        kind: "title";
        title: ClipView;
        track: TrackView;
        /** The edge moved, or `null` when the whole title moves. */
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

  const view = $derived(editorSession.view);
  const subtitleTracks = $derived(view ? subtitleTracksOf(view) : []);
  const titleTracks = $derived(view ? titleTracksOf(view) : []);
  const audioTracks = $derived(view ? audioTracksOf(view) : []);
  /** Whether a track plays sound: the speaker that mutes them all is shown then. */
  const hasSoundTracks = $derived(view?.tracks.some((track) => track.hasSound) ?? false);
  const speakerTop = $derived.by(() => {
    const layout = lanes();
    return layout.mainTop + Math.max(0, (layout.mainHeight - SPEAKER_SIZE) / 2);
  });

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
  });

  $effect(() => {
    void thumbnailArrivals;
    draw(editorSession.playheadTicks, pixelsPerSecond, cssWidth, cssHeight, editorSession.selectedClipId, {
      trimmed: trim,
      cueTrimmed: cueTrim,
      titleChanged: titleChange,
      audioDragged: audioDrag,
      reordered: reorder,
    });
  });

  function place(): TimelinePlace {
    return { centerX: cssWidth / 2, playheadTicks: editorSession.playheadTicks, pixelsPerSecond };
  }

  function lanes(): TimelineLanes {
    return timelineLanesOf(subtitleTracks.length, cssHeight, rulerAndTitlesHeight(), BOTTOM_MARGIN, audioTracks.length);
  }

  /** The title lanes, under the ruler. */
  function titleLanes(): Array<{ top: number; height: number }> {
    return titleLanesOf(titleTracks.length, RULER_HEIGHT);
  }

  /** What the subtitle lanes and the main track sit under: the ruler and the title lanes. */
  function rulerAndTitlesHeight(): number {
    return RULER_HEIGHT + titleTracks.length * TITLE_LANE_STEP;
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
  }

  function draw(
    playheadTicks: number,
    zoom: number,
    width: number,
    height: number,
    selectedClipId: number | null,
    { trimmed, cueTrimmed, titleChanged, audioDragged, reordered }: Changing,
  ): void {
    const context = canvas?.getContext("2d");
    if (!canvas || !context || width === 0 || height === 0) {
      return;
    }
    const ratio = window.devicePixelRatio;
    canvas.width = Math.round(width * ratio);
    canvas.height = Math.round(height * ratio);
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    const styles = getComputedStyle(canvas);
    const color = (name: string) => styles.getPropertyValue(name).trim();
    context.clearRect(0, 0, width, height);
    const where: TimelinePlace = { centerX: width / 2, playheadTicks, pixelsPerSecond: zoom };
    const track = view ? mainTrackOf(view) : null;
    const layout = timelineLanesOf(subtitleTracks.length, height, rulerAndTitlesHeight(), BOTTOM_MARGIN, audioTracks.length);
    const clipTop = layout.mainTop;
    const clipHeight = layout.mainHeight;
    const opening = view?.openingIdentity ?? null;
    if (opening !== openingOfThumbnails) {
      thumbnails.clear();
      openingOfThumbnails = opening;
    }

    context.font = `12px ${color("--font-ui") || "sans-serif"}`;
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
      context.strokeStyle = isSelected ? color("--color-accent") : color(isPhoto ? "--color-clip-image-edge" : "--color-clip-video-edge");
      context.lineWidth = isSelected ? 3 : 1;
      context.beginPath();
      context.roundRect(left + 1, clipTop, Math.max(2, right - left - 2), clipHeight, 6);
      context.fill();
      drawThumbnails(context, clip, { left, right, top: clipTop, height: clipHeight }, width, zoom, trimmed);
      drawMomentsToCheck(context, clip, { left, right, bottom: clipTop + clipHeight }, where, color);
      drawBeats(context, clip, { left, right, top: clipTop, height: clipHeight }, where, color);
      context.beginPath();
      context.roundRect(left + 1, clipTop, Math.max(2, right - left - 2), clipHeight, 6);
      context.stroke();
      context.save();
      context.beginPath();
      context.rect(left + 4, clipTop, Math.max(0, right - left - 8), clipHeight);
      context.clip();
      // The name starts right of the speaker, which lies over the track's left.
      drawClipName(context, clip.name, Math.max(left, hasSoundTracks ? SPEAKER_SIZE + 12 : 0) + 6, clipTop + 6, color);
      context.restore();
      if (isSelected) {
        context.fillStyle = color("--color-accent");
        for (const x of [left, right]) {
          context.beginPath();
          context.roundRect(x - HANDLE_WIDTH / 2, clipTop - 2, HANDLE_WIDTH, clipHeight + 4, 4);
          context.fill();
        }
        if (trimmed?.clipId !== clip.id) {
          drawKeyframes(context, clip, clipTop + clipHeight, where, color);
        }
      }
    }

    if (track && !trimmed) {
      drawCutMarks(context, track, { top: clipTop, height: clipHeight }, where, width, color);
    }

    drawRuler(context, where, width, color);

    context.strokeStyle = color("--color-playhead");
    context.lineWidth = 2;
    context.beginPath();
    context.moveTo(where.centerX, 0);
    context.lineTo(where.centerX, height);
    context.stroke();
  }

  /**
   * A mark on each cut of the main track, in the lane's middle: a small
   * rounded square, filled with the accent when the cut has a transition,
   * hollow otherwise, so that a cut is found (and tapped) on a phone.
   */
  function drawCutMarks(
    context: CanvasRenderingContext2D,
    track: TrackView,
    lane: { top: number; height: number },
    where: TimelinePlace,
    width: number,
    color: (name: string) => string,
  ): void {
    const size = 16;
    const middle = lane.top + lane.height / 2;
    for (const cut of cutsOf(track)) {
      const x = xOf(cut.ticks, where);
      if (x < -size || x > width + size) {
        continue;
      }
      context.beginPath();
      context.roundRect(x - size / 2, middle - size / 2, size, size, 4);
      context.fillStyle = cut.transition ? color("--color-accent") : color("--color-bg-panel");
      context.fill();
      context.strokeStyle = cut.transition ? color("--color-on-accent") : color("--color-text");
      context.lineWidth = 1.5;
      context.stroke();
      // A bow tie: two triangles meeting at the cut.
      context.beginPath();
      context.moveTo(x - 4, middle - 4);
      context.lineTo(x, middle);
      context.lineTo(x - 4, middle + 4);
      context.moveTo(x + 4, middle - 4);
      context.lineTo(x, middle);
      context.lineTo(x + 4, middle + 4);
      context.stroke();
    }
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
        context.font = `12px ${color("--font-ui") || "sans-serif"}`;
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

  /** The moments of `clip` with a keyframe, its picture's and its volume's, as diamonds near its bottom edge. */
  function drawKeyframes(
    context: CanvasRenderingContext2D,
    clip: ClipView,
    bottom: number,
    where: TimelinePlace,
    color: (name: string) => string,
  ): void {
    const middle = bottom - KEYFRAME_MARK_HEIGHT;
    context.save();
    context.fillStyle = color("--color-over-video");
    context.strokeStyle = color("--color-accent");
    context.lineWidth = 1.5;
    for (const offset of keyframeOffsetsOfValues(clip, [...PICTURE_VALUES, ...SOUND_VALUES])) {
      const x = xOf(clip.startTicks + offset, where);
      context.beginPath();
      context.moveTo(x, middle - KEYFRAME_MARK_RADIUS);
      context.lineTo(x + KEYFRAME_MARK_RADIUS, middle);
      context.lineTo(x, middle + KEYFRAME_MARK_RADIUS);
      context.lineTo(x - KEYFRAME_MARK_RADIUS, middle);
      context.closePath();
      context.fill();
      context.stroke();
    }
    context.restore();
  }

  /**
   * A sound lane's clips: blocks with their names, the selected one outlined
   * with its handles, the one a finger moves or trims at its new times; a muted
   * track's paler.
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
      context.fillStyle = color("--color-clip-audio");
      context.strokeStyle = isSelected ? color("--color-accent") : color("--color-clip-audio-edge");
      context.lineWidth = isSelected ? 3 : 1;
      context.beginPath();
      context.roundRect(left + 1, lane.top, Math.max(2, right - left - 2), lane.height, 5);
      context.fill();
      context.stroke();
      if (!(audioDragged && audioDragged.clipId === sound.id)) {
        drawBeats(context, sound, { left, right, top: lane.top, height: lane.height }, where, color);
      }
      context.save();
      context.beginPath();
      context.rect(left + 4, lane.top, Math.max(0, right - left - 8), lane.height);
      context.clip();
      context.fillStyle = "#ffffff";
      context.fillText(sound.name, Math.max(left, 0) + 7, lane.top + lane.height / 2);
      context.restore();
      if (isSelected) {
        context.fillStyle = color("--color-accent");
        for (const x of [left, right]) {
          context.beginPath();
          context.roundRect(x - HANDLE_WIDTH / 2, lane.top - 2, HANDLE_WIDTH, lane.height + 4, 4);
          context.fill();
        }
        if (audioDragged?.clipId !== sound.id) {
          drawKeyframes(context, sound, lane.top + lane.height, where, color);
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
        context.strokeStyle = color("--color-accent");
        context.lineWidth = 2;
        context.setLineDash([4, 3]);
        context.beginPath();
        context.roundRect(left, top, size, size, 6);
        context.stroke();
        context.setLineDash([]);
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
    context.strokeStyle = isLifted ? color("--color-accent") : color("--color-clip-video-edge");
    context.lineWidth = isLifted ? 3 : 1;
    context.beginPath();
    context.roundRect(left, top, size, size, 6);
    context.stroke();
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
    for (const cue of cues) {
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
      context.fillStyle = color("--color-clip-subtitle");
      context.strokeStyle = isSelected ? color("--color-accent") : color("--color-clip-subtitle-edge");
      context.lineWidth = isSelected ? 3 : 1;
      context.beginPath();
      context.roundRect(left + 1, lane.top, Math.max(2, right - left - 2), lane.height, 5);
      context.fill();
      context.stroke();
      context.save();
      context.beginPath();
      context.rect(left + 4, lane.top, Math.max(0, right - left - 8), lane.height);
      context.clip();
      context.fillStyle = "#ffffff";
      context.fillText(cueLine(cue), Math.max(left, 0) + 7, lane.top + lane.height / 2);
      context.restore();
      if (isSelected) {
        context.fillStyle = color("--color-accent");
        for (const x of [left, right]) {
          context.beginPath();
          context.roundRect(x - HANDLE_WIDTH / 2, lane.top - 2, HANDLE_WIDTH, lane.height + 4, 4);
          context.fill();
        }
      }
    }
  }

  /**
   * A title lane's clips: titles with their words, the selected one outlined
   * with its handles, the one a finger moves at its new times. Another kind of
   * clip on a title track (a video placed over the main one on the computer)
   * is drawn in its own colour, and cannot be selected here.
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
      const isTitle = clip.kind === "text";
      const isSelected = clip.id === selectedClipId;
      context.fillStyle = color(isTitle ? "--color-clip-text" : "--color-clip-video");
      context.strokeStyle = isSelected ? color("--color-accent") : color(isTitle ? "--color-clip-text-edge" : "--color-clip-video-edge");
      context.lineWidth = isSelected ? 3 : 1;
      context.beginPath();
      context.roundRect(left + 1, lane.top, Math.max(2, right - left - 2), lane.height, 5);
      context.fill();
      context.stroke();
      context.save();
      context.beginPath();
      context.rect(left + 4, lane.top, Math.max(0, right - left - 8), lane.height);
      context.clip();
      context.fillStyle = "#ffffff";
      context.fillText(titleLine(clip), Math.max(left, 0) + 7, lane.top + lane.height / 2);
      context.restore();
      if (isSelected) {
        context.fillStyle = color("--color-accent");
        for (const x of [left, right]) {
          context.beginPath();
          context.roundRect(x - HANDLE_WIDTH / 2, lane.top - 2, HANDLE_WIDTH, lane.height + 4, 4);
          context.fill();
        }
        if (titleChanged?.clipId !== clip.id) {
          drawKeyframes(context, clip, lane.top + lane.height, where, color);
        }
      }
    }
  }

  /** A title's words on one line (another clip's name). */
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
    context.roundRect(box.left + 1, box.top, Math.max(2, box.right - box.left - 2), box.height, 6);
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

  /** The clip's name at its top left, on a plate so it reads over the thumbnails. */
  function drawClipName(
    context: CanvasRenderingContext2D,
    name: string,
    x: number,
    y: number,
    color: (name: string) => string,
  ): void {
    const plateHeight = 18;
    context.globalAlpha = 0.8;
    context.fillStyle = color("--color-bg-panel");
    context.beginPath();
    context.roundRect(x, y, context.measureText(name).width + 10, plateHeight, 5);
    context.fill();
    context.globalAlpha = 1;
    context.fillStyle = color("--color-text");
    context.fillText(name, x + 5, y + plateHeight / 2);
  }

  function xOf(ticks: number, where: TimelinePlace): number {
    return xOfTicks(ticks, where);
  }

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
    context.strokeStyle = color("--color-border-strong");
    context.lineWidth = 1;
    context.textBaseline = "top";
    context.font = `11px ${color("--font-ui") || "sans-serif"}`;
    for (let second = firstSecond; second <= lastSecond + 1e-9; second += step) {
      const x = xOf(second * TICKS_PER_SECOND, where);
      context.beginPath();
      context.moveTo(x, 14);
      context.lineTo(x, RULER_HEIGHT);
      context.stroke();
      context.fillText(rulerLabel(second, step), x + 3, 2);
    }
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
        gesture = { kind: "pinch", distanceAtStart: distanceBetween(first, second), zoomAtStart: pixelsPerSecond };
      }
      return;
    }
    editorSession.pause();
    const selectedTitle = editorSession.selectedTitle;
    const titleLane = titleLaneUnderFinger(localY(event), titleLanes());
    if (selectedTitle && titleLane !== null && titleTracks[titleLane]?.id === selectedTitle.track.id) {
      const { title, track } = selectedTitle;
      const edge = edgeUnderFinger(localX(event), title, place());
      const ticks = ticksAtX(localX(event), place());
      const isOnTitle = ticks >= title.startTicks && ticks < title.startTicks + title.durationTicks;
      if (edge || isOnTitle) {
        gesture = { kind: "title", title, track, edge, startX: event.clientX, startY: event.clientY, isTapSoFar: true };
        return;
      }
    }
    const selectedCue = editorSession.selectedCue;
    const cueEdge =
      selectedCue && isOnLaneOf(event, selectedCue.track.id) ? edgeUnderFinger(localX(event), selectedCue.cue, place()) : null;
    if (selectedCue && cueEdge) {
      const { cue } = selectedCue;
      gesture = { kind: "cueTrim", cue, edge: cueEdge, startX: event.clientX, startY: event.clientY, isTapSoFar: true };
      cueTrim = { clipId: cue.id, times: { startTicks: cue.startTicks, endTicks: cue.startTicks + cue.durationTicks } };
      return;
    }
    if (pressSelectedSound(event)) {
      return;
    }
    const selected = editorSession.selectedClip;
    const isOnMainLane = laneUnderFinger(localY(event), lanes())?.kind === "main";
    const edge = selected && isOnMainLane ? edgeUnderFinger(localX(event), selected, place()) : null;
    if (selected && edge) {
      gesture = { kind: "trim", clip: selected, edge, startX: event.clientX, startY: event.clientY, isTapSoFar: true };
      trim = { clipId: selected.id, edge, durationTicks: selected.durationTicks };
      return;
    }
    gesture = {
      kind: "slide",
      startX: event.clientX,
      startY: event.clientY,
      ticksAtStart: editorSession.playheadTicks,
      isTapSoFar: true,
    };
    const track = mainTrackOf(view);
    const pressed = isOnMainLane && track ? clipAt(track, ticksAtX(localX(event), place())) : null;
    if (pressed) {
      startLongPress(pressed.id);
    }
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
      gesture = { kind: "audioTrim", clip, edge, startX: event.clientX };
      audioDrag = { clipId: clip.id, times };
      return true;
    }
    const ticks = ticksAtX(localX(event), place());
    if (ticks < times.startTicks || ticks >= times.endTicks) {
      return false;
    }
    gesture = { kind: "audioMove", clip, startX: event.clientX, startY: event.clientY, isTapSoFar: true };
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
      gesture = { kind: "reorder", startX: gesture.startX, startY: gesture.startY, isTapSoFar: true };
      reorder = { clipId, place: pressedPlace, fingerX, row: reorderRowFor(track.clips.length, cssWidth, pressedPlace, fingerX) };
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
      editorSession.seek(
        ticksAfterStripDrag(gesture.ticksAtStart, event.clientX - gesture.startX, pixelsPerSecond, view.durationTicks, TICKS_PER_SECOND),
      );
    } else if (gesture.kind === "trim") {
      // A finger that stays within a tap's reach of a handle taps (the cut's mark under it).
      if (gesture.isTapSoFar && isTap(gesture.startX, gesture.startY, event.clientX, event.clientY)) {
        return;
      }
      gesture.isTapSoFar = false;
      const moved = ticksOfMove(event.clientX - gesture.startX, pixelsPerSecond);
      const durationTicks = durationAfterTrim(gesture.clip, gesture.edge, moved, frameRateOf(view));
      trim = { clipId: gesture.clip.id, edge: gesture.edge, durationTicks };
      showEdgeFrame(gesture.clip, gesture.edge, durationTicks);
    } else if (gesture.kind === "cueTrim") {
      // A finger that has not left the tap's reach may still be a tap (a second
      // tap on a short cue lands within reach of its handles).
      if (gesture.isTapSoFar && isTap(gesture.startX, gesture.startY, event.clientX, event.clientY)) {
        return;
      }
      gesture.isTapSoFar = false;
      const { cue, edge, startX } = gesture;
      const track = subtitleTracks.find((candidate) => candidate.id === cue.trackId);
      if (track) {
        const moved = ticksOfMove(event.clientX - startX, pixelsPerSecond);
        const times = cueTimesAfterTrim(track, cue, edge, moved, frameRateOf(view), view.durationTicks);
        cueTrim = { clipId: cue.id, times };
      }
    } else if (gesture.kind === "title") {
      if (gesture.isTapSoFar && isTap(gesture.startX, gesture.startY, event.clientX, event.clientY)) {
        return;
      }
      gesture.isTapSoFar = false;
      const { title, track, edge, startX } = gesture;
      const moved = ticksOfMove(event.clientX - startX, pixelsPerSecond);
      if (edge) {
        titleChange = { clipId: title.id, times: titleTimesAfterTrim(track, title, edge, moved, frameRateOf(view)) };
      } else {
        const startTicks = titleStartAfterMove(track, title, moved, frameRateOf(view));
        titleChange = { clipId: title.id, times: { startTicks, endTicks: startTicks + title.durationTicks } };
      }
    } else if (gesture.kind === "reorder" && reorder) {
      if (gesture.isTapSoFar && isTap(gesture.startX, gesture.startY, event.clientX, event.clientY)) {
        return;
      }
      gesture.isTapSoFar = false;
      const track = mainTrackOf(view);
      const fingerX = localX(event);
      reorder = { ...reorder, fingerX, place: placeAtX(fingerX, reorder.row, track?.clips.length ?? 0) };
    } else if (gesture.kind === "audioMove") {
      if (gesture.isTapSoFar && isTap(gesture.startX, gesture.startY, event.clientX, event.clientY)) {
        return;
      }
      gesture.isTapSoFar = false;
      const { clip, startX } = gesture;
      const track = audioTracks.find((candidate) => candidate.id === clip.trackId);
      if (track) {
        const startTicks = audioStartAfterMove(track, clip, ticksOfMove(event.clientX - startX, pixelsPerSecond), frameRateOf(view));
        audioDrag = { clipId: clip.id, times: { startTicks, endTicks: startTicks + clip.durationTicks } };
      }
    } else if (gesture.kind === "audioTrim") {
      const { clip, edge, startX } = gesture;
      const track = audioTracks.find((candidate) => candidate.id === clip.trackId);
      if (track) {
        const moved = ticksOfMove(event.clientX - startX, pixelsPerSecond);
        audioDrag = { clipId: clip.id, times: audioTimesAfterTrim(track, clip, edge, moved, frameRateOf(view)) };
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
    gesture = { kind: "none" };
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
      const { clipId, place: newPlace } = reorder;
      void editorSession.reorderClip(clipId, newPlace).finally(() => {
        reorder = null;
      });
      return;
    }
    if (finished.kind === "audioMove" || finished.kind === "audioTrim") {
      const dragged = audioDrag;
      if (finished.kind === "audioMove" && finished.isTapSoFar) {
        audioDrag = null;
        tapAt(event);
      } else if (dragged && finished.kind === "audioMove") {
        void editorSession.moveSelectedAudioClip(dragged.times.startTicks).finally(() => {
          audioDrag = null;
        });
      } else if (dragged && finished.kind === "audioTrim") {
        void editorSession.trimSelectedAudioClip(finished.edge, dragged.times).finally(() => {
          audioDrag = null;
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
      const { times } = titleChange;
      const request =
        finished.edge === null ? titleMoveRequestOf(finished.title, times.startTicks) : titleTrimRequestOf(finished.title, times);
      const sent = request ? editorSession.edit(request, view.openingIdentity) : Promise.resolve([]);
      void sent.finally(() => {
        titleChange = null;
      });
    } else if (finished.kind === "trim" && trim) {
      const { edge, durationTicks } = trim;
      void editorSession.trimSelected(edge, durationTicks).finally(() => {
        trim = null;
      });
    } else if (finished.kind === "cueTrim" && cueTrim) {
      const { times } = cueTrim;
      void editorSession.retimeSelectedCue(times).finally(() => {
        cueTrim = null;
      });
    }
  }

  /**
   * A tap selects what is under it: a title on a title lane or a cue on a
   * subtitle lane (tapping the selected one again opens its words), a sound
   * on a sound lane, a cut's mark (its transition opens) or a clip on the
   * main track, or nothing.
   */
  function tapAt(event: PointerEvent): void {
    if (!view) {
      return;
    }
    const ticks = ticksAtX(localX(event), place());
    const titleLane = titleLaneUnderFinger(localY(event), titleLanes());
    if (titleLane !== null) {
      const titleTrack = titleTracks[titleLane];
      const tapped = titleTrack ? laneClipAt(titleTrack, ticks) : null;
      const title = tapped?.kind === "text" ? tapped : null;
      if (title && title.id === editorSession.selectedClipId) {
        editorSession.title.open("words");
      } else {
        editorSession.select(title?.id ?? null);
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
    if (lane?.kind === "audio") {
      const soundTrack = audioTracks[lane.laneIndex];
      editorSession.select((soundTrack ? clipAt(soundTrack, ticks) : null)?.id ?? null);
      return;
    }
    const track = lane?.kind === "main" ? mainTrackOf(view) : null;
    const cut = track ? cutUnderFinger(localX(event), cutsOf(track), (cutTicks) => xOf(cutTicks, place())) : null;
    if (cut) {
      editorSession.transition.openAtCut(cut.before.id);
      return;
    }
    const tapped = track ? clipAt(track, ticks) : null;
    editorSession.select(tapped?.id ?? null);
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

<div class="timeline-area">
  <canvas
    class="timeline"
    style:--subtitle-lanes-height={`${subtitleTracks.length * SUBTITLE_LANE_STEP}px`}
    style:--title-lanes-height={`${titleTracks.length * TITLE_LANE_STEP}px`}
    style:--audio-lanes-height={`${audioTracks.length * AUDIO_LANE_STEP}px`}
    bind:this={canvas}
    aria-label={translate("editor.timeline")}
    onpointerdown={pressFinger}
    onpointermove={moveFinger}
    onpointerup={liftFinger}
    onpointercancel={liftFinger}
  ></canvas>
  {#if hasSoundTracks && !reorder}
    <button
      class="speaker"
      type="button"
      style:top={`${speakerTop}px`}
      aria-pressed={editorSession.isAllMuted}
      aria-label={translate(editorSession.isAllMuted ? "editor.soundOn" : "editor.muteAll")}
      onclick={() => editorSession.setAllMuted(!editorSession.isAllMuted)}
    >
      <Icon name={editorSession.isAllMuted ? "volumeOff" : "volume"} size={22} />
    </button>
  {/if}
</div>

<style>
  .timeline-area {
    position: relative;
  }

  .timeline {
    display: block;
    width: 100%;
    height: calc(
      var(--timeline-height) + var(--subtitle-lanes-height, 0px) + var(--title-lanes-height, 0px) +
        var(--audio-lanes-height, 0px)
    );
    touch-action: none;
    background: var(--color-bg-panel);
    border-top: 1px solid var(--color-border);
    border-bottom: 1px solid var(--color-border);
  }

  /* Fixed at the left, over the main track, which slides under it. */
  .speaker {
    position: absolute;
    left: 6px;
    width: 44px;
    height: 44px;
    display: grid;
    place-items: center;
    border: 1px solid var(--color-border-strong);
    border-radius: 12px;
    background: color-mix(in srgb, var(--color-bg-panel) 85%, transparent);
    color: var(--color-text);
  }

  .speaker[aria-pressed="true"] {
    color: var(--color-accent);
  }
</style>
