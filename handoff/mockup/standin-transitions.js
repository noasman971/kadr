// A stand-in for Kadr's back end, for looking at the mobile front end in a
// browser: a made-up project with painted landscapes. Never shipped.
(() => {
  const SECOND = 705_600_000;
  const params = new URLSearchParams(location.search);
  const CANVAS = { width: 1080, height: 1920 };

  // Painted landscapes: sky, sun, hills. Each media has its own colours.
  const SCENES = [
    { sky: ["#ff9a6b", "#ffd9a0"], sun: "#fff3d0", hills: ["#8a4a5e", "#5c2f4a", "#2f1a33"] },
    { sky: ["#3d7fc4", "#bfe0f2"], sun: "#ffffff", hills: ["#5f9c7c", "#3a7159", "#1f4a3c"] },
    { sky: ["#1b2350", "#6b4d8f"], sun: "#f6e8ff", hills: ["#3a3468", "#262248", "#12102a"] },
    { sky: ["#f2c9b8", "#fbeee0"], sun: "#ffe0c0", hills: ["#d99a7c", "#b56e58", "#7a4238"] },
    { sky: ["#0f5e6b", "#7fc9b8"], sun: "#f8ffe8", hills: ["#2b7d74", "#185850", "#0c3330"] },
  ];

  function paint(context, width, height, scene, seconds, turned = 0) {
    const colours = SCENES[scene % SCENES.length];
    const sky = context.createLinearGradient(0, 0, 0, height);
    sky.addColorStop(0, colours.sky[0]);
    sky.addColorStop(0.7, colours.sky[1]);
    context.fillStyle = sky;
    context.fillRect(0, 0, width, height);
    const sunX = width * (0.3 + 0.05 * seconds + 0.13 * scene) % width;
    const sunY = height * (0.34 - 0.01 * seconds);
    const glow = context.createRadialGradient(sunX, sunY, 0, sunX, sunY, width * 0.55);
    glow.addColorStop(0, colours.sun);
    glow.addColorStop(0.16, colours.sun);
    glow.addColorStop(0.2, colours.sun + "88");
    glow.addColorStop(1, colours.sun + "00");
    context.fillStyle = glow;
    context.fillRect(0, 0, width, height);
    colours.hills.forEach((colour, layer) => {
      context.fillStyle = colour;
      context.beginPath();
      context.moveTo(0, height);
      for (let x = 0; x <= width; x += Math.max(2, width / 90)) {
        const place = (x / width) * (5 + layer * 2) + scene * 2.1 + layer * 1.7 + seconds * 0.12 * (layer + 1);
        const wave = Math.sin(place) * 0.6 + Math.sin(place * 2.3) * 0.28 + Math.sin(place * 5.1) * 0.08;
        context.lineTo(x, height * (0.56 + layer * 0.14 - wave * 0.06));
      }
      context.lineTo(width, height);
      context.closePath();
      context.fill();
    });
    void turned;
  }

  // ?longest=0.33: the longest transition possible, in seconds.
  const LONGEST = Math.round(Number(params.get("longest") ?? 1.6) * SECOND);
  const value = (number) => ({ value: number, keyframes: [] });
  let nextId = 100;

  function clip(changes) {
    return {
      id: nextId++,
      trackId: 1,
      kind: "video",
      name: "VID.mp4",
      startTicks: 0,
      durationTicks: SECOND,
      mediaId: null,
      sourceStartTicks: null,
      sourceEndTicks: null,
      sourceDurationTicks: null,
      speed: 1,
      direction: "forward",
      speedCurve: null,
      sourceTimeMap: null,
      keepsPitch: true,
      hasPicture: true,
      hasSound: true,
      volume: value(1),
      soundFades: { fadeInTicks: 0, fadeOutTicks: 0 },
      soundEffects: [],
      beats: null,
      opacity: value(1),
      positionX: value(0),
      positionY: value(0),
      scale: value(1),
      rotation: value(0),
      crop: { left: 0, top: 0, right: 0, bottom: 0 },
      isFlippedHorizontally: false,
      isFlippedVertically: false,
      text: null,
      cueText: null,
      colorAdjustment: null,
      colorLut: null,
      blendMode: "normal",
      backgroundFill: null,
      chromaKey: null,
      sharpen: null,
      vignette: null,
      trackedBlurs: [],
      stabilization: null,
      effectCount: 0,
      transitions: { canHaveTransitions: true, entry: null, exit: null, previousClipId: null, nextClipId: null, heldFrameTicks: 0, handleTicks: null, borrowedTicks: 0, longestTransitionTicks: { start: LONGEST, end: LONGEST } },
      textAnimations: null,
      ...changes,
    };
  }

  function track(id, kind, clips, changes = {}) {
    for (const one of clips) one.trackId = id;
    return { id, kind, name: kind, isMuted: false, hasSound: kind !== "subtitle" && kind !== "text", isHidden: false, subtitleStyle: null, clips, ...changes };
  }

  const LENGTHS = [3.2, 2.1, 4.4, 1.6, 3.7];
  let start = 0;
  const videos = LENGTHS.map((seconds, index) => {
    const made = clip({
      name: `20261220_1804${index}.mp4`,
      mediaId: index + 1,
      startTicks: start,
      durationTicks: Math.round(seconds * SECOND),
      sourceStartTicks: Math.round(0.8 * SECOND),
      sourceEndTicks: Math.round((0.8 + seconds) * SECOND),
      sourceDurationTicks: 9 * SECOND,
    });
    start += made.durationTicks;
    return made;
  });
  videos.forEach((one, index) => {
    one.transitions.previousClipId = videos[index - 1]?.id ?? null;
    one.transitions.nextClipId = videos[index + 1]?.id ?? null;
  });
  videos[2].transitions.entry = { kind: "slide", direction: "left", durationTicks: Math.round(0.5 * SECOND) };
  const total = start;

  const title = clip({
    kind: "text",
    name: "Un été à Biarritz",
    startTicks: Math.round(0.4 * SECOND),
    durationTicks: Math.round(3.4 * SECOND),
    hasSound: false,
    positionY: value(-420),
    text: {
      text: "Un été à Biarritz", fontFamily: "Inter", fontSize: 120, color: "#FFFFFFFF", alignment: "center", isBold: true, isItalic: false,
      isUnderlined: false, letterCase: "asTyped", letterSpacing: 0, lineSpacing: 1, outline: null, shadow: null, glow: null, background: null,
    },
    textAnimations: { entry: null, exit: null },
  });
  title.transitions.canHaveTransitions = false;

  const cues = [
    ["On est arrivés vendredi soir", 0.6, 2.8],
    ["et la mer était déjà là", 3.0, 5.0],
    ["tout le monde a couru", 6.0, 8.2],
  ].map(([words, from, to]) =>
    clip({ kind: "subtitle", name: words, cueText: words, startTicks: from * SECOND, durationTicks: (to - from) * SECOND, hasSound: false }),
  );

  const music = clip({
    kind: "audio",
    name: "Golden hour.mp3",
    mediaId: 9,
    hasPicture: false,
    startTicks: 0,
    durationTicks: total,
    sourceStartTicks: 0,
    sourceEndTicks: total,
    sourceDurationTicks: 180 * SECOND,
  });
  music.transitions.canHaveTransitions = false;

  const subtitleStyle = {
    fontFamily: "Inter", fontSize: 64, isBold: true, isItalic: false, letterCase: "asTyped", letterSpacing: 0, textColor: "#FFFFFFFF",
    backdrop: "outline", backdropColor: "#000000FF", outlineWidth: 4, placement: "bottom", margin: 220, maximumLineWidth: 0.86, shadow: null, glow: null,
  };

  const bare = params.has("bare");
  let view = {
    openingIdentity: 1,
    revision: 1,
    name: "Un été à Biarritz",
    filePath: "/projects/a.kadr",
    saveFailure: null,
    settings: { canvasWidth: CANVAS.width, canvasHeight: CANVAS.height, frameRateNumerator: 30, frameRateDenominator: 1, audioSampleRate: 48000, backgroundColor: "#000000FF" },
    adoptsFirstVideoFormat: false,
    durationTicks: total,
    media: [
      ...videos.map((one, index) => ({
        id: index + 1, name: one.name, filePath: `/media/${one.name}`, kind: "video", durationTicks: 9 * SECOND, width: 1080, height: 1920,
        hasPicture: true, hasSound: true, useCount: 1, isMissing: false,
      })),
      { id: 9, name: "Golden hour.mp3", filePath: "/media/golden.mp3", kind: "audio", durationTicks: 180 * SECOND, width: null, height: null, hasPicture: false, hasSound: true, useCount: 1, isMissing: false },
    ],
    tracks: bare
      ? [track(1, "video", videos)]
      : [
          track(3, "text", [title], { hasSound: false }),
          track(4, "subtitle", cues, { hasSound: false, subtitleStyle }),
          track(1, "video", videos),
          track(2, "audio", [music]),
        ],
    undoLabel: "splitClips",
    redoLabel: null,
  };
  if (!bare) view.tracks[0].kind = "video";

  const PROJECTS = [
    ["Un été à Biarritz", 0.4], ["Anniversaire", 26], ["Rando Belledonne", 50], ["Recette tiramisu", 120], ["Voyage Lisbonne", 300],
  ].map(([name, hours], index) => ({ fileName: `${index}.kadr`, name, savedAtMilliseconds: Date.now() - hours * 3_600_000, scene: index, durationTicks: (14 + index * 9) * SECOND }));

  function pictureBuffer(width, height, scene, seconds) {
    const canvas = new OffscreenCanvas(width, height);
    const context = canvas.getContext("2d", { willReadFrequently: true });
    paint(context, width, height, scene, seconds);
    const pixels = context.getImageData(0, 0, width, height).data;
    const buffer = new ArrayBuffer(8 + pixels.length);
    const header = new DataView(buffer);
    header.setUint32(0, width, true);
    header.setUint32(4, height, true);
    new Uint8Array(buffer, 8).set(pixels);
    return buffer;
  }

  function sceneAt(ticks) {
    const found = videos.find((one) => ticks >= one.startTicks && ticks < one.startTicks + one.durationTicks) ?? videos[videos.length - 1];
    return { scene: found.mediaId - 1, seconds: (ticks - found.startTicks) / SECOND + 0.8 };
  }

  function frameBuffer(ticks, maxWidth, maxHeight) {
    const scale = Math.min(maxWidth / CANVAS.width, maxHeight / CANVAS.height, 1);
    const width = Math.max(2, Math.round((CANVAS.width * scale) / 2) * 2);
    const height = Math.max(2, Math.round((CANVAS.height * scale) / 2) * 2);
    const canvas = new OffscreenCanvas(width, height);
    const context = canvas.getContext("2d", { willReadFrequently: true });
    const { scene, seconds } = sceneAt(ticks);
    paint(context, width, height, scene, seconds);
    const entering = videos.find((one) => ticks >= one.startTicks && ticks < one.startTicks + (one.transitions.entry?.durationTicks ?? 0));
    const previous = entering && videos.find((one) => one.id === entering.transitions.previousClipId);
    if (previous) {
      const under = new OffscreenCanvas(width, height);
      paint(under.getContext("2d"), width, height, previous.mediaId - 1, previous.durationTicks / SECOND + 0.8);
      context.globalAlpha = 1 - (ticks - entering.startTicks) / entering.transitions.entry.durationTicks;
      context.drawImage(under, 0, 0);
      context.globalAlpha = 1;
    }
    context.textAlign = "center";
    context.textBaseline = "middle";
    if (!bare && ticks >= title.startTicks && ticks < title.startTicks + title.durationTicks) {
      context.fillStyle = "#fff";
      context.font = `700 ${(title.text.fontSize * height) / CANVAS.height}px system-ui`;
      context.save();
      context.translate(width / 2 + (title.positionX.value * width) / CANVAS.width, height / 2 + (title.positionY.value * height) / CANVAS.height);
      context.rotate((title.rotation.value * Math.PI) / 180);
      context.scale(title.scale.value, title.scale.value);
      context.fillText(title.text.text, 0, 0);
      context.restore();
    }
    const cue = bare ? null : cues.find((one) => ticks >= one.startTicks && ticks < one.startTicks + one.durationTicks);
    if (cue) {
      context.font = `700 ${(64 * height) / CANVAS.height}px system-ui`;
      context.lineWidth = (10 * height) / CANVAS.height;
      context.strokeStyle = "#000";
      context.lineJoin = "round";
      context.strokeText(cue.cueText, width / 2, height * 0.87);
      context.fillStyle = "#fff";
      context.fillText(cue.cueText, width / 2, height * 0.87);
    }
    const pixels = context.getImageData(0, 0, width, height).data;
    const chroma = (width / 2) * (height / 2);
    const buffer = new ArrayBuffer(20 + 8 + width * height + 2 * chroma);
    const header = new DataView(buffer);
    header.setFloat64(12, Date.now(), true);
    header.setUint32(20, width, true);
    header.setUint32(24, height, true);
    const y = new Uint8Array(buffer, 28, width * height);
    const u = new Uint8Array(buffer, 28 + width * height, chroma);
    const v = new Uint8Array(buffer, 28 + width * height + chroma, chroma);
    for (let row = 0; row < height; row++) {
      for (let column = 0; column < width; column++) {
        const at = (row * width + column) * 4;
        const r = pixels[at], g = pixels[at + 1], b = pixels[at + 2];
        const luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        y[row * width + column] = 16 + (luma * 219) / 255;
        if (row % 2 === 0 && column % 2 === 0) {
          const place = (row / 2) * (width / 2) + column / 2;
          u[place] = 128 + (((b - luma) / 1.8556) * 224) / 255;
          v[place] = 128 + (((r - luma) / 1.5748) * 224) / 255;
        }
      }
    }
    return buffer;
  }

  const DIRECTIONS = { slide: "left", cover: "left", reveal: "left", stretch: "left", whipPan: "left", wipe: "left", diagonalWipe: "left", vapourWipe: "left", wave: "left", zoom: "in", zoomBlur: "in", blinds: "horizontal", splitDoors: "horizontal" };
  function holderOf(clipId, edge) {
    const one = videos.find((v) => v.id === clipId);
    if (edge === "start") return [one, "entry"];
    const next = videos.find((v) => v.id === one.transitions.nextClipId);
    return next ? [next, "entry"] : [one, "exit"];
  }
  function putTransition(holder, slot, changes) {
    const before = holder.transitions[slot] ?? { kind: "fade", direction: null, durationTicks: 0.5 * SECOND };
    const after = { ...before, ...changes };
    if (changes.kind) after.direction = DIRECTIONS[changes.kind] ?? null;
    after.durationTicks = Math.min(after.durationTicks, LONGEST);
    holder.transitions = { ...holder.transitions, [slot]: after };
    for (const one of view.tracks.flatMap((t) => t.clips)) if (one.id === holder.id) one.transitions = holder.transitions;
  }
  const respond = (changed = {}) => {
    view = { ...view, revision: view.revision + 1, ...changed, tracks: view.tracks.map((one) => ({ ...one, clips: one.clips.map((c) => ({ ...c })) })) };
    return { view, outcome: { createdClipIds: [], notices: [] } };
  };
  const findClip = (id) => view.tracks.flatMap((one) => one.clips).find((one) => one.id === id);

  function applyEdit(request) {
    const log = (window.standinEdits ??= []);
    log.push(request);
    if (request.type === "setClipValues") {
      const target = findClip(request.clipId);
      for (const change of request.changes) target[change.value].value = change.amount;
      const original = [title, ...videos].find((one) => one.id === request.clipId);
      if (original) for (const change of request.changes) original[change.value].value = change.amount;
    }
    if (request.type === "setTransitionAtCut") {
      const [holder, slot] = holderOf(request.clipId, request.edge);
      putTransition(holder, slot, request.changes);
      return respond({ undoLabel: "setTransition" });
    }
    const drop = (holder, slot) => { holder.transitions = { ...holder.transitions, [slot]: null }; for (const one of view.tracks.flatMap((t) => t.clips)) if (one.id === holder.id) one.transitions = holder.transitions; };
    if (request.type === "removeTransitionAtCut") {
      drop(...holderOf(request.clipId, request.edge));
      return respond({ undoLabel: "removeTransition" });
    }
    if (request.type === "applyTransitionAtEveryCut") {
      const [holder, slot] = holderOf(request.source.clipId, request.source.edge);
      for (const one of videos.slice(1, 4)) putTransition(one, "entry", holder.transitions[slot]);
      const answer = respond({ undoLabel: "applyTransitionToCuts" });
      answer.outcome.notices = [{ type: "transitionsApplied", cutCount: 3, heldFrameCutCount: 0, skippedCutCount: 1 }];
      return answer;
    }
    if (request.type === "removeTransitionsAtEveryCut") {
      for (const one of videos.slice(1)) drop(one, "entry");
      return respond({ undoLabel: "removeTransitions" });
    }
    return respond({ undoLabel: "setClipValues" });
  }

  const commands = {
    app_facts: () => ({ canPickVideos: true, canShare: true, mediaFolder: "/Media" }),
    list_projects: () => (params.has("empty") ? [] : PROJECTS),
    list_media_videos: () => [],
    take_measurement_request: () => null,
    open_project: () => view,
    create_project: () => ({ view, leftOut: [] }),
    close_project: () => null,
    pick_several: () => ({ names: ["a.mp4", "b.mp4"], failedCount: 0 }),
    apply_edit: ({ request }) => applyEdit(request),
    undo: () => respond({ undoLabel: null, redoLabel: "splitClips" }).view,
    redo: () => respond({ undoLabel: "splitClips", redoLabel: null }).view,
    get_thumbnail: ({ mediaId, sourceTimeTicks, maxHeight }) =>
      pictureBuffer(Math.round((maxHeight * 9) / 16), maxHeight, mediaId - 1, sourceTimeTicks / SECOND),
    get_project_cover: ({ fileName, maxHeight }) => pictureBuffer(Math.round((maxHeight * 9) / 16), maxHeight, Number.parseInt(fileName, 10), 1.5),
    get_timeline_sound: ({ sampleCount }) => new ArrayBuffer(sampleCount * 8),
    get_waveform: ({ mediaId }) => {
      const peaksPerSecond = 40;
      const count = 180 * peaksPerSecond;
      const buffer = new ArrayBuffer(4 + count);
      new DataView(buffer).setUint32(0, peaksPerSecond, true);
      const peaks = new Uint8Array(buffer, 4);
      for (let i = 0; i < count; i++) {
        const beat = Math.exp(-((i % 20) / 6));
        peaks[i] = 40 + 170 * beat * (0.6 + 0.4 * Math.sin(i / 37 + mediaId)) + 30 * Math.abs(Math.sin(i * 1.7));
      }
      return buffer;
    },
    get_clip_overlay: ({ clipId }) => {
      const one = findClip(clipId);
      if (!one || one.kind !== "video") return null;
      const s = one.scale.value;
      return {
        clipId, sourceWidth: 1080, sourceHeight: 1920, sourceTimeTicks: 0,
        sourceToCanvas: [s, 0, 0, s, 540 - 540 * s + one.positionX.value, 960 - 960 * s + one.positionY.value],
        visibleSource: [0, 0, 1080, 1920], minimumRegionSide: 24, blurBoxes: [],
      };
    },
    get_title_overlay: ({ clipId, timeTicks }) => {
      const one = findClip(clipId);
      if (!one || timeTicks < one.startTicks || timeTicks >= one.startTicks + one.durationTicks) return null;
      const width = 940, height = 170, s = one.scale.value, turn = (one.rotation.value * Math.PI) / 180;
      const cosine = Math.cos(turn) * s, sine = Math.sin(turn) * s;
      const x = 540 + one.positionX.value, y = 960 + one.positionY.value;
      return { clipId, pictureWidth: width, pictureHeight: height, pictureToCanvas: [cosine, sine, -sine, cosine, x - (cosine * width) / 2 + (sine * height) / 2, y - (sine * width) / 2 - (cosine * height) / 2] };
    },
    start_export: ({ onEvent }) => {
      const send = (message) => { const id = onEvent.id ?? onEvent; window.standinChannel?.(id, message); };
      window.standinExport = send;
      return { exportId: 1, filePath: "/Exports/ete.mp4" };
    },
    get_export_formats: () => ({ videoCodecs: [{ codec: "h264", isAvailable: true }, { codec: "hevc", isAvailable: true }], soundFormats: [] }),
    list_speech_models: () => ({ models: [], languages: [] }),
  };

  let callback = 1;
  window.__TAURI_INTERNALS__ = {
    invoke: async (command, args) => {
      const run = commands[command];
      if (!run) {
        console.warn("stand-in: no answer for", command, args);
        return null;
      }
      return run(args ?? {});
    },
    transformCallback: () => callback++,
    unregisterCallback: () => {},
    convertFileSrc: (path, scheme) => `http://${scheme}.localhost/${path}`,
  };

  const realFetch = window.fetch.bind(window);
  window.fetch = async (address, options) => {
    const url = String(address);
    if (url.startsWith("http://kadr-frame.localhost/")) {
      const query = new URL(url).searchParams;
      // An edit under a finger: drawn, then put back.
      const spelt = query.get("trial");
      const request = spelt ? JSON.parse(new TextDecoder().decode(Uint8Array.from(spelt.match(/../g), (two) => parseInt(two, 16)))) : null;
      const target = request?.type === "setClipValues" ? [title, ...videos].find((one) => one.id === request.clipId) : null;
      const before = target ? request.changes.map((change) => [change.value, target[change.value].value]) : [];
      for (const change of target ? request.changes : []) target[change.value].value = change.amount;
      const answer = new Response(frameBuffer(Number(query.get("time")), Number(query.get("width")), Number(query.get("height"))));
      for (const [name, value] of before) target[name].value = value;
      return answer;
    }
    return realFetch(address, options);
  };
  // A phone's bars.
  const bars = document.createElement("style");
  bars.textContent = ":root{--safe-top:34px !important;--safe-bottom:18px !important}";
  document.addEventListener("DOMContentLoaded", () => document.head.append(bars));
})();
