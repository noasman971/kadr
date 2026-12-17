<!--
  One clip on the timeline: its kind's colour and icon, its name, badges for a
  changed speed or volume, thumbnails along pictures, a waveform along sound, its
  keyframes as diamonds along the bottom (click: go there; drag: move every
  keyframe at that moment), its transitions as ramps over its edges (a "+" at a
  cut adds one), its sound fades as ramps over its waveform, its beat markers
  as thin lines (decision record 0112), and trim handles on its edges when it
  is selected.
  Never colour alone: every clip has an icon and a name (docs/ux.md).
-->
<script lang="ts">
  import type { ClipValueName, ClipView, MediaView, TransitionKind } from "../../api/types";
  import { rangeOnClipBox, unsureRangeDescriptionKey, unsureRangesOfClip } from "../../blur/unsureMoments";
  import { t, translations } from "../../i18n/i18n.svelte";
  import type { MessageKey } from "../../i18n/messages.en";
  import { transitionMarksOf } from "../../transitions/transitions";
  import { keyframeOffsetsOf } from "../../keyframes/keyframes";
  import { beatMarksOf } from "../../sound/beatMarks";
  import { soundFadeMarksOf } from "../../sound/soundFades";
  import { pixelsToTicks, ticksToPixels } from "../../timeline/timelineGeometry";
  import { pointerOffsetX } from "../../ui/pointer";
  import Icon from "../../ui/Icon.svelte";
  import type { IconName } from "../../ui/icons";
  import { claudeActivity } from "../../state/claude.svelte";
  import { editor } from "../../state/editor.svelte";
  import { playback } from "../../state/playback.svelte";
  import { fastestSpeedOf } from "../../time/clipSourceTime";
  import { TICKS_PER_SECOND, formatTimecode, snapToFrame, ticksPerFrame } from "../../time/ticks";
  import ClipFilmstrip from "./ClipFilmstrip.svelte";
  import ClipWaveform from "./ClipWaveform.svelte";

  interface Props {
    clip: ClipView;
    media: MediaView | undefined;
    pixelsPerSecond: number;
    heightInPixels: number;
    isSelected: boolean;
    isGhost?: boolean;
    /** Visible horizontal range of the timeline content, in pixels. */
    visibleStartInPixels: number;
    visibleWidthInPixels: number;
    onBodyPointerDown?: (event: PointerEvent, clip: ClipView) => void;
    onEdgePointerDown?: (event: PointerEvent, clip: ClipView, edge: "start" | "end") => void;
    onContextMenu?: (event: MouseEvent, clip: ClipView) => void;
    /** A library file dropped now (Ctrl held) would replace this clip's media. */
    isReplaceTarget?: boolean;
  }

  let {
    clip,
    media,
    pixelsPerSecond,
    heightInPixels,
    isSelected,
    isGhost = false,
    visibleStartInPixels,
    visibleWidthInPixels,
    onBodyPointerDown,
    onEdgePointerDown,
    onContextMenu,
    isReplaceTarget = false,
  }: Props = $props();

  const ICONS: Record<ClipView["kind"], IconName> = {
    video: "film",
    audio: "music",
    image: "image",
    freezeFrame: "snowflake",
    text: "type",
    subtitle: "captions",
  };
  const TRANSITION_NAMES: Record<TransitionKind, MessageKey> = {
    fade: "transitions.kind.fade",
    slide: "transitions.kind.slide",
    zoom: "transitions.kind.zoom",
  };
  /** Height of the label row and of the waveform under pictures. */
  const LABEL_HEIGHT_IN_PIXELS = 18;
  const WAVEFORM_UNDER_PICTURE_HEIGHT_IN_PIXELS = 14;

  const left = $derived(ticksToPixels(clip.startTicks, pixelsPerSecond));
  const width = $derived(Math.max(2, ticksToPixels(clip.durationTicks, pixelsPerSecond)));
  // The part of the clip on screen, in pixels from its left edge.
  const visibleStart = $derived(Math.max(0, visibleStartInPixels - left));
  const visibleEnd = $derived(Math.min(width, visibleStartInPixels + visibleWidthInPixels - left));
  const isOnScreen = $derived(visibleEnd > visibleStart);
  const innerHeight = $derived(heightInPixels - 6);
  const showsPictures = $derived(
    !isGhost && media !== undefined && !media.isMissing && media.hasPicture &&
      (clip.kind === "video" || clip.kind === "image" || clip.kind === "freezeFrame"),
  );
  const showsWaveform = $derived(!isGhost && media !== undefined && !media.isMissing && clip.hasSound);
  const waveformHeight = $derived(
    clip.kind === "audio" ? innerHeight - LABEL_HEIGHT_IN_PIXELS : WAVEFORM_UNDER_PICTURE_HEIGHT_IN_PIXELS,
  );
  const filmstripHeight = $derived(
    innerHeight - LABEL_HEIGHT_IN_PIXELS - (showsWaveform ? WAVEFORM_UNDER_PICTURE_HEIGHT_IN_PIXELS : 0),
  );
  /**
   * The stretches where a blur's tracker was unsure, in pixels from the clip's
   * left edge. One in the clip's handles (under a neighbour's transition) is
   * drawn at the clip's edge; a click still goes to the stretch itself.
   */
  const unsureBands = $derived.by(() => {
    const clipWidth = ticksToPixels(clip.durationTicks, pixelsPerSecond);
    return unsureRangesOfClip(clip).map(({ key, range }) => {
      const onBox = rangeOnClipBox(clip, range);
      const width = Math.min(clipWidth, Math.max(3, ticksToPixels(onBox.endTicks - onBox.startTicks, pixelsPerSecond)));
      const left = ticksToPixels(onBox.startTicks - clip.startTicks, pixelsPerSecond);
      return { key, range, width, left: Math.max(0, Math.min(left, clipWidth - width)) };
    });
  });

  /**
   * Each blur's boxes placed by hand (dots) and stretches without blur (a
   * grey line), in pixels from the clip's left edge (decision record 0130).
   */
  const blurBoxMarks = $derived(
    clip.trackedBlurs.flatMap((blur) =>
      blur.handPlacedBoxes
        .map((box, index) => ({ key: `${blur.effectId}-${index}`, timeTicks: box.timeTicks }))
        .filter((mark) => mark.timeTicks >= clip.startTicks && mark.timeTicks < clip.startTicks + clip.durationTicks)
        .map((mark) => ({ ...mark, left: ticksToPixels(mark.timeTicks - clip.startTicks, pixelsPerSecond) })),
    ),
  );
  const blurOffBands = $derived.by(() => {
    const clipEnd = clip.startTicks + clip.durationTicks;
    return clip.trackedBlurs.flatMap((blur) =>
      blur.offRanges
        .map((range, index) => ({
          key: `${blur.effectId}-${index}`,
          startTicks: Math.min(Math.max(range.startTicks, clip.startTicks), clipEnd),
          endTicks: Math.min(range.endTicks, clipEnd),
        }))
        .filter((range) => range.endTicks > range.startTicks)
        .map((range) => ({
          key: range.key,
          left: ticksToPixels(range.startTicks - clip.startTicks, pixelsPerSecond),
          width: Math.max(2, ticksToPixels(range.endTicks - range.startTicks, pixelsPerSecond)),
        })),
    );
  });

  /** A click on a box placed by hand puts the playhead on its frame. */
  function lookAtBlurBox(event: PointerEvent, timeTicks: number): void {
    event.stopPropagation();
    editor.selectedClipIds = [clip.id];
    playback.seek(timeTicks);
  }

  /** A click on a band puts the playhead in its middle, to look at it and correct it. */
  function lookAtRange(event: PointerEvent, range: { startTicks: number; endTicks: number }): void {
    event.stopPropagation();
    editor.selectedClipIds = [clip.id];
    playback.seek(Math.floor((range.startTicks + range.endTicks) / 2));
  }

  /** The animated values, in the inspector's order, with the names it shows. */
  const ANIMATED_VALUES: Array<{ value: ClipValueName; label: "inspector.positionX" | "inspector.positionY" | "inspector.scale" | "inspector.rotation" | "inspector.opacity" | "inspector.volume" }> = [
    { value: "positionX", label: "inspector.positionX" },
    { value: "positionY", label: "inspector.positionY" },
    { value: "scale", label: "inspector.scale" },
    { value: "rotation", label: "inspector.rotation" },
    { value: "opacity", label: "inspector.opacity" },
    { value: "volume", label: "inspector.volume" },
  ];
  /** Below this many pixels of movement, a press on a mark is a click. */
  const DRAG_THRESHOLD_IN_PIXELS = 3;
  /** A mark is drawn only when it has this much room from the previous one. */
  const MINIMUM_MARK_SPACING_IN_PIXELS = 4;
  /** How far a mark stays from the clip's edges: clear of the trim handles, not cut. */
  const MARK_EDGE_MARGIN_IN_PIXELS = 13;

  let clipElement: HTMLDivElement | undefined = $state();
  /** The keyframe mark being dragged, and where it would land (from the clip's start). */
  let draggedMark = $state<{ fromOffsetTicks: number; toOffsetTicks: number; isRefused: boolean } | null>(null);

  const keyframeOffsets = $derived(keyframeOffsetsOf(ANIMATED_VALUES.map(({ value }) => clip[value])));
  /** Keyframe marks on screen, with the names of the values keyed there. */
  const keyframeMarks = $derived.by(() => {
    const marks: Array<{ offsetTicks: number; left: number; names: string[] }> = [];
    for (const offsetTicks of keyframeOffsets) {
      const markLeft = markPosition(offsetTicks);
      const previous = marks.at(-1);
      const isCrowded = previous !== undefined && markLeft - previous.left < MINIMUM_MARK_SPACING_IN_PIXELS;
      if (markLeft < visibleStart - 8 || markLeft > visibleEnd + 8 || isCrowded) {
        continue;
      }
      const names = ANIMATED_VALUES.filter(({ value }) => clip[value].keyframes.some((keyframe) => keyframe.offsetTicks === offsetTicks)).map(
        ({ label }) => t(label),
      );
      marks.push({ offsetTicks, left: markLeft, names });
    }
    return marks;
  });

  /** Where a mark is drawn, kept whole inside the clip's edges. */
  function markPosition(offsetTicks: number): number {
    const position = ticksToPixels(Math.min(offsetTicks, clip.durationTicks), pixelsPerSecond);
    return Math.min(Math.max(position, MARK_EDGE_MARGIN_IN_PIXELS), width - MARK_EDGE_MARGIN_IN_PIXELS);
  }

  /** The moment under a pointer, from the clip's start, on a frame of the timeline. */
  function markOffsetAtPointer(clientX: number): number {
    if (!clipElement) {
      return 0;
    }
    const offset = pixelsToTicks(pointerOffsetX(clientX, clipElement), pixelsPerSecond);
    const snapped = snapToFrame(clip.startTicks + Math.max(0, offset), editor.frameRate) - clip.startTicks;
    return Math.min(Math.max(0, clip.durationTicks - ticksPerFrame(editor.frameRate)), Math.max(0, snapped));
  }

  /** A click goes to the keyframes' moment; a drag moves them all (one undo step). */
  function startMarkDrag(event: PointerEvent, fromOffsetTicks: number): void {
    if (event.button !== 0 || isGhost) {
      return;
    }
    event.stopPropagation();
    const target = event.currentTarget as HTMLElement;
    target.setPointerCapture(event.pointerId);
    const clipId = clip.id;
    // The drag's project: Claude may open another before the pointer is released.
    const openingIdentity = editor.shownOpeningIdentity();
    const startX = event.clientX;
    let hasMoved = false;
    const move = (moveEvent: PointerEvent) => {
      hasMoved ||= Math.abs(moveEvent.clientX - startX) >= DRAG_THRESHOLD_IN_PIXELS;
      if (hasMoved) {
        const toOffsetTicks = markOffsetAtPointer(moveEvent.clientX);
        const isRefused = keyframeOffsets.some((offset) => offset === toOffsetTicks && offset !== fromOffsetTicks);
        draggedMark = { fromOffsetTicks, toOffsetTicks, isRefused };
      }
    };
    const end = () => {
      target.removeEventListener("pointermove", move);
      const landing = draggedMark;
      draggedMark = null;
      editor.selectedClipIds = [clipId];
      if (!hasMoved) {
        playback.seek(clip.startTicks + fromOffsetTicks);
      } else if (landing && !landing.isRefused && landing.toOffsetTicks !== fromOffsetTicks) {
        const toOffsetTicks = landing.toOffsetTicks;
        void editor
          .edit({ type: "moveKeyframe", clipId, values: [], fromOffsetTicks, toOffsetTicks }, openingIdentity)
          .then(() => playback.seek(clip.startTicks + toOffsetTicks));
      }
    };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", end, { once: true });
    target.addEventListener(
      "pointercancel",
      () => {
        target.removeEventListener("pointermove", move);
        draggedMark = null;
      },
      { once: true },
    );
  }

  const transitionMarks = $derived(isGhost ? [] : transitionMarksOf(clip, pixelsPerSecond / TICKS_PER_SECOND));
  const soundFadeMarks = $derived(isGhost ? [] : soundFadeMarksOf(clip, pixelsPerSecond / TICKS_PER_SECOND));
  const beatMarks = $derived(
    isGhost || !isOnScreen ? [] : beatMarksOf(clip, pixelsPerSecond / TICKS_PER_SECOND, visibleStart, visibleEnd),
  );
  const tempoBadge = $derived(
    clip.beats?.tempoBpm != null ? t("beats.tempoBadge", { tempo: Math.round(clip.beats.tempoBpm) }) : null,
  );
  /** Narrower clips keep their few pixels for selecting and trimming. */
  const SMALLEST_WIDTH_FOR_CUT_BUTTON = 36;
  /** A cut without a transition yet, at this clip's start. */
  const offersTransitionAtCut = $derived(
    !isGhost &&
      clip.transitions.canHaveTransitions &&
      clip.transitions.previousClipId !== null &&
      clip.transitions.entry === null,
  );

  /** Adds a half-second fade at the cut before this clip, and selects it to adjust it. */
  function addTransitionAtCut(event: MouseEvent): void {
    event.stopPropagation();
    const clipId = clip.id;
    editor.selectedClipIds = [clipId];
    void editor.edit({ type: "setEdgeTransition", clipId, edge: "start", changes: {} });
  }

  const speedBadge = $derived(
    clip.speedCurve
      ? `${translations.formatNumber(clip.speedCurve.slowest, 1)}–${translations.formatNumber(clip.speedCurve.fastest, 1)}×`
      : clip.speed !== 1
        ? `${translations.formatNumber(clip.speed, 2)}×`
        : null,
  );
  const volumeBadge = $derived(
    clip.hasSound && clip.volume.keyframes.length === 0 && Math.abs(clip.volume.value - 1) > 0.005
      ? `${Math.round(clip.volume.value * 100)} %`
      : null,
  );
</script>

<div
  class="clip {clip.kind}"
  class:selected={isSelected}
  class:ghost={isGhost}
  class:changed-by-claude={claudeActivity.highlightedClipIds.includes(clip.id)}
  class:replace-target={isReplaceTarget}
  bind:this={clipElement}
  data-clip-id={clip.id}
  style:left="{left}px"
  style:width="{width}px"
  role="button"
  tabindex="-1"
  aria-pressed={isSelected}
  aria-label={clip.name}
  onpointerdown={(event) => onBodyPointerDown?.(event, clip)}
  oncontextmenu={(event) => onContextMenu?.(event, clip)}
>
  <div class="label" style:padding-left="{Math.max(6, visibleStart + 6)}px">
    <Icon name={ICONS[clip.kind]} size={12} />
    <span class="name">{clip.name}</span>
    {#if clip.direction !== "forward"}
      <span class="badge" title={t("timeline.reversedBadge")} aria-label={t("timeline.reversedBadge")}><Icon name="rewind" size={11} /></span>
    {/if}
    {#if speedBadge}<span class="badge" title={clip.speedCurve ? t("timeline.speedCurveBadge") : undefined}>{speedBadge}</span>{/if}
    {#if volumeBadge}<span class="badge">{volumeBadge}</span>{/if}
    {#if tempoBadge}<span class="badge" title={t("beats.timelineHint")}>{tempoBadge}</span>{/if}
    {#if clip.trackedBlurs.length > 0}
      <span class="badge blurred" title={t("blur.clipBadge")} aria-label={t("blur.clipBadge")}><Icon name="scanFace" size={11} /></span>
    {/if}
  </div>
  {#if isOnScreen && showsPictures && media}
    <div class="pictures" style:height="{filmstripHeight}px">
      <ClipFilmstrip
        mediaId={media.id}
        filePath={media.filePath}
        isStill={clip.kind === "image" || clip.kind === "freezeFrame"}
        sourceStartTicks={clip.sourceStartTicks ?? 0}
        sourceEndTicks={clip.sourceEndTicks ?? 0}
        speed={clip.speed}
        fastestSpeed={fastestSpeedOf(clip)}
        sourceTimeMap={clip.sourceTimeMap}
        {pixelsPerSecond}
        aspectRatio={(media.width ?? 16) / (media.height ?? 9)}
        heightInPixels={filmstripHeight}
        visibleStartInPixels={visibleStart}
        visibleWidthInPixels={visibleEnd - visibleStart}
      />
    </div>
  {/if}
  {#if isOnScreen && showsWaveform && media}
    <div class="sound" style:height="{waveformHeight}px">
      <ClipWaveform
        mediaId={media.id}
        filePath={media.filePath}
        sourceStartTicks={clip.sourceStartTicks ?? 0}
        speed={clip.speed}
        sourceTimeMap={clip.sourceTimeMap}
        {pixelsPerSecond}
        visibleStartInPixels={visibleStart}
        visibleWidthInPixels={visibleEnd - visibleStart}
        heightInPixels={waveformHeight}
      />
      {#each soundFadeMarks as mark (mark.edge)}
        <svg
          class="sound-fade"
          style:left="{mark.left}px"
          style:width="{mark.width}px"
          viewBox="0 0 1 1"
          preserveAspectRatio="none"
          aria-hidden="true"
        >
          <polygon points={mark.edge === "start" ? "0,0 1,0 0,1" : "0,0 1,0 1,1"} />
          <line x1="0" y1={mark.edge === "start" ? 1 : 0} x2="1" y2={mark.edge === "start" ? 0 : 1} vector-effect="non-scaling-stroke" />
        </svg>
      {/each}
    </div>
  {/if}
  {#if beatMarks.length > 0}
    <div class="beats" aria-hidden="true">
      {#each beatMarks as mark (mark.ticks)}
        <span class="beat" style:left="{mark.left}px" style:height="{35 + mark.strength * 65}%"></span>
      {/each}
    </div>
  {/if}
  {#each unsureBands as band (band.key)}
    {@const description = t(unsureRangeDescriptionKey(band.range), {
      start: formatTimecode(band.range.startTicks, editor.frameRate),
      end: formatTimecode(band.range.endTicks, editor.frameRate),
    })}
    <button
      type="button"
      class="unsure-band {band.range.confidence}"
      style:left="{band.left}px"
      style:width="{band.width}px"
      title={description}
      aria-label={description}
      onpointerdown={(event) => lookAtRange(event, band.range)}
    >
      {#if band.width >= 16}<Icon name="alert" size={10} />{/if}
    </button>
  {/each}
  {#each blurOffBands as band (band.key)}
    <span class="blur-off-band" style:left="{band.left}px" style:width="{band.width}px" aria-hidden="true"></span>
  {/each}
  {#if !isGhost}
    {#each blurBoxMarks as mark (mark.key)}
      {@const description = t("blur.boxMark", { time: formatTimecode(mark.timeTicks, editor.frameRate) })}
      <button
        type="button"
        class="blur-box-mark"
        class:current={mark.timeTicks === editor.playheadTicks}
        style:left="{mark.left}px"
        title={description}
        aria-label={description}
        tabindex="-1"
        onpointerdown={(event) => lookAtBlurBox(event, mark.timeTicks)}
      ></button>
    {/each}
  {/if}
  {#each transitionMarks as mark (mark.edge)}
    <span
      class="transition-mark {mark.edge}"
      style:left="{mark.left}px"
      style:width="{mark.width}px"
      data-transition={t("transitions.timelineMark", {
        kind: t(TRANSITION_NAMES[mark.transition.kind]),
        seconds: translations.formatNumber(mark.transition.durationTicks / TICKS_PER_SECOND, 2),
      })}
      aria-hidden="true"
    ></span>
  {/each}
  {#if offersTransitionAtCut && isOnScreen && width >= SMALLEST_WIDTH_FOR_CUT_BUTTON}
    <button
      type="button"
      class="cut-button"
      title={t("transitions.addAtCut")}
      aria-label={t("transitions.addAtCut")}
      tabindex="-1"
      onpointerdown={(event) => event.stopPropagation()}
      onclick={addTransitionAtCut}
    >
      <Icon name="plus" size={10} />
    </button>
  {/if}
  {#if !isGhost}
    {#each keyframeMarks as mark (mark.offsetTicks)}
      {@const isDragged = draggedMark?.fromOffsetTicks === mark.offsetTicks}
      {@const description = t("keyframes.timelineMark", {
        time: formatTimecode(clip.startTicks + mark.offsetTicks, editor.frameRate),
        names: mark.names.join(", "),
      })}
      <button
        type="button"
        class="keyframe-mark"
        class:dragged={isDragged}
        class:refused={isDragged && draggedMark?.isRefused}
        class:current={clip.startTicks + mark.offsetTicks === editor.playheadTicks}
        style:left="{isDragged && draggedMark ? markPosition(draggedMark.toOffsetTicks) : mark.left}px"
        title={isDragged && draggedMark?.isRefused ? t("keyframes.cannotLandOnAnother") : description}
        aria-label={description}
        tabindex="-1"
        onpointerdown={(event) => startMarkDrag(event, mark.offsetTicks)}
      ></button>
    {/each}
  {/if}
  {#if isSelected && !isGhost}
    <span
      class="handle start"
      role="presentation"
      onpointerdown={(event) => {
        event.stopPropagation();
        onEdgePointerDown?.(event, clip, "start");
      }}
    ></span>
    <span
      class="handle end"
      role="presentation"
      onpointerdown={(event) => {
        event.stopPropagation();
        onEdgePointerDown?.(event, clip, "end");
      }}
    ></span>
  {/if}
</div>

<style>
  .clip {
    position: absolute;
    top: 3px;
    bottom: 3px;
    display: flex;
    flex-direction: column;
    border: 1px solid;
    border-radius: var(--radius-md);
    overflow: hidden;
    color: #ffffff;
    cursor: grab;
    touch-action: none;
  }
  .clip.video {
    background: var(--color-clip-video);
    border-color: var(--color-clip-video-edge);
  }
  .clip.audio {
    background: var(--color-clip-audio);
    border-color: var(--color-clip-audio-edge);
  }
  .clip.text {
    background: var(--color-clip-text);
    border-color: var(--color-clip-text-edge);
  }
  .clip.image {
    background: var(--color-clip-image);
    border-color: var(--color-clip-image-edge);
  }
  .clip.subtitle {
    background: var(--color-clip-subtitle);
    border-color: var(--color-clip-subtitle-edge);
  }
  /* A held picture of a video: the video's colours, a dashed edge and its own icon. */
  .clip.freezeFrame {
    background: var(--color-clip-video);
    border-color: var(--color-clip-video-edge);
    border-style: dashed;
  }
  /* The clip whose media a library file dropped now would replace. */
  .clip.replace-target {
    outline: 2px dashed var(--color-accent);
    outline-offset: 1px;
  }
  .clip.selected {
    box-shadow:
      0 0 0 2px var(--color-text),
      0 0 0 4px var(--color-accent);
    z-index: 1;
  }
  /* Just changed by Claude: an outline that fades, on top of the selection. */
  .clip.changed-by-claude {
    animation: changed-by-claude 2.5s var(--easing-standard);
  }
  @keyframes changed-by-claude {
    0%,
    60% {
      box-shadow:
        0 0 0 2px var(--color-text),
        0 0 0 5px var(--color-success);
    }
    100% {
      box-shadow: none;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .clip.changed-by-claude {
      animation: none;
      box-shadow:
        0 0 0 2px var(--color-text),
        0 0 0 5px var(--color-success);
    }
  }
  .clip.ghost {
    opacity: 0.4;
    pointer-events: none;
  }
  .label {
    display: flex;
    align-items: center;
    gap: 4px;
    height: 18px;
    padding-right: 6px;
    flex: none;
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-medium);
    text-shadow: 0 1px 2px rgba(0, 0, 0, 0.5);
    white-space: nowrap;
    overflow: hidden;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .badge {
    flex: none;
    height: 15px;
    padding: 0 4px;
    border-radius: var(--radius-sm);
    background: rgba(0, 0, 0, 0.35);
    line-height: 15px;
  }
  .badge.blurred {
    display: grid;
    place-items: center;
  }
  /* Never colour alone: the stripes carry a warning icon and a tooltip. */
  .unsure-band {
    position: absolute;
    top: 18px;
    height: 12px;
    padding: 0 2px;
    border: 0;
    border-radius: 0 0 var(--radius-sm) var(--radius-sm);
    display: flex;
    align-items: center;
    color: var(--color-bg-inset);
    cursor: pointer;
    z-index: 1;
  }
  .unsure-band.uncertain {
    background: repeating-linear-gradient(135deg, var(--color-over-video-unsure) 0 4px, transparent 4px 7px),
      var(--color-warning-soft);
  }
  .unsure-band.lost {
    background: repeating-linear-gradient(135deg, var(--color-over-video-lost) 0 4px, transparent 4px 7px),
      var(--color-danger-soft);
  }
  .unsure-band :global(svg) {
    color: var(--color-over-video);
    filter: drop-shadow(0 0 1px var(--color-over-video-shadow));
  }
  /* Blur boxes placed by hand: dots under the label; no blur: a grey line. */
  .blur-off-band {
    position: absolute;
    top: 18px;
    height: 4px;
    background: repeating-linear-gradient(90deg, var(--color-over-video) 0 6px, transparent 6px 9px);
    opacity: 0.7;
    pointer-events: none;
    z-index: 1;
  }
  .blur-box-mark {
    position: absolute;
    top: 16px;
    width: 9px;
    height: 9px;
    margin-left: -4.5px;
    padding: 0;
    border: 1.5px solid var(--color-over-video);
    border-radius: 50%;
    background: var(--color-warning);
    box-shadow: 0 0 2px var(--color-over-video-shadow);
    cursor: pointer;
    z-index: 2;
  }
  .blur-box-mark.current {
    background: var(--color-over-video);
  }
  /* Keyframes: diamonds along the bottom edge, above the pictures. */
  /* A transition: a ramp over the edge it plays at, under the keyframes. */
  .transition-mark {
    position: absolute;
    top: 0;
    bottom: 0;
    pointer-events: none;
    z-index: 1;
    border: 1px solid var(--color-over-video);
  }
  .transition-mark.start {
    border-left: 0;
    background: linear-gradient(to top right, rgba(255, 255, 255, 0.5) 0 50%, rgba(255, 255, 255, 0.1) 50%);
  }
  .transition-mark.end {
    border-right: 0;
    background: linear-gradient(to top left, rgba(255, 255, 255, 0.5) 0 50%, rgba(255, 255, 255, 0.1) 50%);
  }
  /* At a cut without a transition: shown while the pointer is over the clip. */
  .cut-button {
    position: absolute;
    top: 50%;
    left: 10px;
    width: 18px;
    height: 18px;
    margin-top: -9px;
    padding: 0;
    border: 1.5px solid var(--color-over-video);
    border-radius: 50%;
    background: var(--color-accent);
    color: var(--color-over-video);
    box-shadow: 0 0 2px var(--color-over-video-shadow);
    display: none;
    place-items: center;
    cursor: pointer;
    z-index: 3;
  }
  .clip:hover .cut-button,
  .clip.selected .cut-button {
    display: grid;
  }
  .keyframe-mark {
    position: absolute;
    bottom: 3px;
    width: 9px;
    height: 9px;
    margin-left: -4.5px;
    padding: 0;
    border: 1.5px solid var(--color-over-video);
    border-radius: 2px;
    background: var(--color-accent);
    box-shadow: 0 0 2px var(--color-over-video-shadow);
    transform: rotate(45deg);
    cursor: ew-resize;
    z-index: 2;
  }
  .keyframe-mark.current {
    background: var(--color-over-video);
  }
  .keyframe-mark.dragged {
    z-index: 3;
  }
  .keyframe-mark.refused {
    border-color: var(--color-danger);
    background: var(--color-danger-soft);
  }
  .pictures,
  .sound {
    position: relative;
    flex: none;
    overflow: hidden;
  }
  /* Beat markers: thin lines rising from the bottom, taller for marked beats. */
  .beats {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  .beat {
    position: absolute;
    bottom: 0;
    width: 1px;
    background: var(--color-over-video);
    opacity: 0.7;
  }
  /* A sound fade: the part above its ramp is shaded (the sound rises from silence). */
  .sound-fade {
    position: absolute;
    top: 0;
    height: 100%;
    pointer-events: none;
  }
  .sound-fade polygon {
    fill: rgba(0, 0, 0, 0.35);
  }
  .sound-fade line {
    stroke: var(--color-over-video);
    stroke-width: 1.5;
  }
  .handle {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 8px;
    background: rgba(255, 255, 255, 0.9);
    cursor: ew-resize;
    z-index: 2;
  }
  .handle::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 3px;
    width: 2px;
    height: 14px;
    margin-top: -7px;
    border-radius: 1px;
    background: rgba(0, 0, 0, 0.5);
  }
  .handle.start {
    left: 0;
  }
  .handle.end {
    right: 0;
  }
</style>
