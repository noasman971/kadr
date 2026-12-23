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
      transitions: { canHaveTransitions: true, entry: null, exit: null, previousClipId: null, nextClipId: null, heldFrameTicks: 0 },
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
  const TEMPLATES = [["bold_caption", "trending"], ["punch_word", "trending"], ["coral_tag", "trending"], ["night_neon", "trending"], ["soft_focus", "trending"], ["big_headline", "titles"], ["wide_cinema", "titles"], ["name_strip", "titles"], ["chapter", "titles"], ["impact", "titles"], ["handwritten_note", "vlog"], ["travel_diary", "vlog"], ["day_marker", "vlog"], ["soft_diary", "vlog"], ["weekend_script", "vlog"], ["follow_pill", "social"], ["question_box", "social"], ["price_tag", "social"], ["breaking_news", "social"], ["wedding_script", "elegant"], ["fashion_cover", "elegant"], ["museum", "elegant"], ["magazine", "elegant"], ["premiere", "elegant"], ["video_tape", "retro"], ["diner_sign", "retro"], ["typewriter_page", "retro"], ["disco_lights", "retro"], ["sunset_groove", "retro"], ["comic_bang", "fun"], ["jelly_bean", "fun"], ["rainbow_wave", "fun"], ["balloon", "fun"]];
  const FONTS = [["Inter", ["bold"], "InterVariable.ttf"], ["Anton", ["bold"], "Anton-Regular.ttf"], ["Bebas Neue", ["bold"], "BebasNeue-Regular.ttf"], ["Archivo Black", ["bold"], "ArchivoBlack-Regular.ttf"], ["Oswald", ["bold"], "Oswald-Variable.ttf"], ["League Spartan", ["bold"], "LeagueSpartan-Variable.ttf"], ["Poppins", ["bold"], "Poppins-SemiBold.ttf"], ["Lilita One", ["bold", "retro"], "LilitaOne-Regular.ttf"], ["Titan One", ["bold", "retro"], "TitanOne-Regular.ttf"], ["Bowlby One", ["bold", "retro"], "BowlbyOne-Regular.ttf"], ["Alfa Slab One", ["bold", "retro"], "AlfaSlabOne-Regular.ttf"], ["Abril Fatface", ["elegant", "bold"], "AbrilFatface-Regular.ttf"], ["DM Serif Display", ["elegant"], "DMSerifDisplay-Regular.ttf"], ["Playfair Display", ["elegant"], "PlayfairDisplay-Variable.ttf"], ["Prata", ["elegant"], "Prata-Regular.ttf"], ["Libre Caslon Text", ["elegant"], "LibreCaslonText-Variable.ttf"], ["Cinzel", ["elegant"], "Cinzel-Variable.ttf"], ["Great Vibes", ["handwritten", "elegant"], "GreatVibes-Regular.ttf"], ["Pinyon Script", ["handwritten", "elegant"], "PinyonScript-Regular.ttf"], ["Dancing Script", ["handwritten"], "DancingScript-Variable.ttf"], ["Caveat", ["handwritten"], "Caveat-Variable.ttf"], ["Amatic SC", ["handwritten"], "AmaticSC-Bold.ttf"], ["Permanent Marker", ["handwritten"], "PermanentMarker-Regular.ttf"], ["Pacifico", ["handwritten", "retro"], "Pacifico-Regular.ttf"], ["Lobster", ["handwritten", "retro"], "Lobster-Regular.ttf"], ["Bangers", ["retro", "bold"], "Bangers-Regular.ttf"], ["Shrikhand", ["retro"], "Shrikhand-Regular.ttf"], ["Righteous", ["retro"], "Righteous-Regular.ttf"], ["Monoton", ["retro"], "Monoton-Regular.ttf"], ["Courier Prime", ["mono"], "CourierPrime-Regular.ttf"], ["Special Elite", ["mono", "retro"], "SpecialElite-Regular.ttf"], ["VT323", ["mono", "retro"], "VT323-Regular.ttf"], ["Rubik Mono One", ["mono", "bold"], "RubikMonoOne-Regular.ttf"], ["Orbitron", ["mono"], "Orbitron-Variable.ttf"]];
  const LETTERINGS = ["soft_shadow", "bold_outline", "caption_box", "highlight", "neon", "cinematic", "pop", "sticker", "comic", "breaking", "hollow", "riso_print", "marker", "pill", "neon_sign", "neon_script", "diner", "western", "terminal", "typewriter", "editorial", "gold", "signature"];
  const KINDS = ["fade", "slide", "pop", "zoomIn", "zoomOut", "blurIn", "glowIn", "wipe", "swing", "spinIn", "stamp", "neonFlicker", "lineReveal", "wordByWord", "wordPop", "elasticSlide", "typeOn", "cursorTyping", "riseByLetter", "dropByLetter", "waveIn", "bounceByLetter", "blurByLetter", "rotateIn", "flip", "randomLetters", "stretch", "trackingExpand"];
  const LOOPS = ["pulse", "float", "swing", "wave", "bounce", "shake", "blink", "neonFlicker", "glowPulse", "rainbow", "jelly", "slowZoom"];
  // ----- Texts: Kadr's own fonts, and looks and movements made up here -----
  for (const [family, , file] of FONTS) {
    const face = new FontFace(family, `url(/__fonts/${file})`);
    document.fonts.add(face);
    face.load().catch((error) => console.warn("font", family, String(error)));
  }
  const hash = (words) => [...words].reduce((sum, letter) => (sum * 31 + letter.charCodeAt(0)) % 9973, 7);
  const COLOURS = ["#FFFFFF", "#FFE45C", "#FF6B4A", "#FF5C9A", "#5ED37A", "#38BDF8", "#F3E3C7", "#B07CFF"];
  /** A look for an id, always the same: a font, a colour, one effect. */
  function lookOf(id) {
    const n = hash(id);
    const size = 1;
    const effects = [
      { outline: { color: "#111111FF", width: 0.09 * size } },
      { glow: { color: COLOURS[(n + 3) % 8] + "FF", radius: 0.3, strength: 0.9 } },
      { shadow: { color: "#000000C0", offsetX: 0.05, offsetY: 0.06, softness: 0.05 } },
      { background: { color: (n % 2 ? "#E5383B" : "#111111") + "FF", padding: 0.25, cornerRadius: n % 3 ? 0.15 : 0.6 } },
      {},
    ][n % 5];
    return { fontFamily: FONTS[n % FONTS.length][0], color: COLOURS[(n >> 2) % 8] + "FF", isBold: false, effects };
  }
  function withLook(text, id) {
    const { effects, ...rest } = lookOf(id);
    const sized = (effect) => effect && Object.fromEntries(Object.entries(effect).map(([name, one]) => [name, typeof one === "number" && name !== "strength" ? one * text.fontSize : one]));
    return { ...text, ...rest, outline: sized(effects.outline) ?? null, glow: sized(effects.glow) ?? null, shadow: sized(effects.shadow) ?? null, background: sized(effects.background) ?? null };
  }
  const casedLines = (text) => {
    const words = { uppercase: (w) => w.toUpperCase(), lowercase: (w) => w.toLowerCase(), titleCase: (w) => w.replace(/(^|\s)\S/g, (l) => l.toUpperCase()) }[text.letterCase]?.(text.text) ?? text.text;
    return words.split("\n");
  };
  const fontOf = (text) => `${text.isItalic ? "italic " : ""}${text.isBold ? 700 : 400} ${text.fontSize}px "${text.fontFamily}", system-ui`;
  function sizeOf(text) {
    const context = new OffscreenCanvas(8, 8).getContext("2d");
    context.font = fontOf(text);
    context.letterSpacing = `${text.letterSpacing}px`;
    const lines = casedLines(text);
    const around = 2 * (text.background?.padding ?? 0) + text.fontSize * 0.2;
    return { width: Math.max(...lines.map((line) => context.measureText(line).width)) + around, height: lines.length * text.fontSize * 1.2 * text.lineSpacing + around };
  }
  /** Writes `text` around the context's origin. */
  function write(context, text) {
    const lines = casedLines(text);
    context.font = fontOf(text);
    context.letterSpacing = `${text.letterSpacing}px`;
    context.textBaseline = "middle";
    context.textAlign = "center";
    context.lineJoin = "round";
    const step = text.fontSize * 1.2 * text.lineSpacing;
    const widths = lines.map((line) => context.measureText(line).width);
    const widest = Math.max(...widths);
    if (text.background) {
      const { padding, cornerRadius, color } = text.background;
      context.fillStyle = color;
      context.beginPath();
      context.roundRect(-widest / 2 - padding, (-step * lines.length) / 2 - padding / 2, widest + 2 * padding, step * lines.length + padding, cornerRadius);
      context.fill();
    }
    lines.forEach((line, index) => {
      const x = text.alignment === "left" ? (widths[index] - widest) / 2 : text.alignment === "right" ? (widest - widths[index]) / 2 : 0;
      const y = (index - (lines.length - 1) / 2) * step;
      const scale = context.getTransform().a;
      const shaded = (color, blur, dx, dy, draw) => {
        context.save();
        Object.assign(context, { shadowColor: color, shadowBlur: blur * scale, shadowOffsetX: dx * scale, shadowOffsetY: dy * scale });
        draw();
        context.restore();
      };
      const fill = () => context.fillText(line, x, y);
      context.fillStyle = text.color;
      if (text.glow) shaded(text.glow.color, text.glow.radius * 1.4, 0, 0, () => { fill(); fill(); });
      if (text.shadow) shaded(text.shadow.color, text.shadow.softness, text.shadow.offsetX, text.shadow.offsetY, fill);
      if (text.outline) {
        context.strokeStyle = text.outline.color;
        context.lineWidth = 2 * text.outline.width;
        context.strokeText(line, x, y);
      }
      fill();
      if (text.isUnderlined) context.fillRect(x - widths[index] / 2, y + text.fontSize * 0.42, widths[index], text.fontSize * 0.06);
    });
  }
  /** An entry `done` 0 to 1. */
  function move(context, kind, done, size) {
    const n = hash(kind) % 5, left = (1 - done) ** 2;
    context.globalAlpha *= Math.min(1, done * 1.6);
    if (n === 0) context.translate(0, left * size);
    if (n === 1) context.scale(1 - left * 0.6, 1 - left * 0.6);
    if (n === 2) context.rotate(-left * 0.5);
    if (n === 3) context.translate(-left * size * 1.5, 0);
    if (n === 4) context.scale(1 + left, 1 + left);
  }
  function swing(context, kind, place, size) {
    const n = hash(kind) % 4, wave = Math.sin(place * 2 * Math.PI);
    if (n === 0) context.scale(1 + 0.08 * wave, 1 + 0.08 * wave);
    if (n === 1) context.translate(0, wave * size * 0.15);
    if (n === 2) context.rotate(wave * 0.08);
    if (n === 3) context.globalAlpha *= 0.65 + 0.35 * wave;
  }
  const plainText = (words, fontSize) => ({
    text: words, fontFamily: "Inter", fontSize, color: "#FFFFFFFF", alignment: "center", isBold: false, isItalic: false, isUnderlined: false,
    letterCase: "asTyped", letterSpacing: 0, lineSpacing: 1, outline: null, shadow: null, glow: null, background: null,
  });
  const FRESH = {
    outline: (size) => ({ color: "#000000FF", width: size * 0.06 }),
    shadow: (size) => ({ color: "#000000B3", offsetX: size * 0.04, offsetY: size * 0.04, softness: size * 0.08 }),
    glow: (size) => ({ color: "#FFFFFFFF", radius: size * 0.25, strength: 0.8 }),
    background: (size) => ({ color: "#000000B3", padding: size * 0.2, cornerRadius: size * 0.1 }),
  };
  function changeText(text, changes) {
    const names = { bold: "isBold", italic: "isItalic", underline: "isUnderlined" };
    for (const [name, wanted] of Object.entries(changes)) {
      if (FRESH[name]) text[name] = wanted.enabled === false ? null : { ...(text[name] ?? FRESH[name](text.fontSize)), ...wanted };
      else text[names[name] ?? name] = wanted;
    }
  }
  const animationsOf = (id) => ({
    entry: { kind: KINDS[hash(id) % KINDS.length], direction: null, durationTicks: 0.8 * SECOND },
    loop: hash(id) % 3 === 0 ? { kind: LOOPS[hash(id) % LOOPS.length], periodTicks: SECOND } : null,
    exit: { kind: "fade", direction: null, durationTicks: 0.4 * SECOND },
  });
  /** Makes `request` in `project`; answers the clips created. */
  function change(project, request) {
    const one = project.tracks.flatMap((track) => track.clips).find((clip) => clip.id === request.clipId);
    const edge = request.edge === "end" ? "exit" : "entry";
    switch (request.type) {
      case "setClipValues":
        for (const { value: name, amount } of request.changes) one[name].value = amount;
        break;
      case "setClipText":
        changeText(one.text, request.changes);
        break;
      case "addTitle":
      case "addTextTemplate":
      case "addTextEffect": {
        const made = clip({
          kind: "text", name: request.text, startTicks: request.startTicks, durationTicks: 4 * SECOND, hasSound: false,
          text: plainText(request.text, 173), textAnimations: { entry: null, loop: null, exit: null },
        });
        made.trackId = 30;
        const id = request.templateId ?? request.effectId;
        if (id) made.text = withLook(made.text, id);
        if (request.templateId) made.textAnimations = animationsOf(id);
        project.tracks.unshift(track(30, "video", [made], { hasSound: false }));
        return [made.id];
      }
      case "applyTextTemplate":
        one.text = withLook(one.text, request.templateId);
        one.textAnimations = animationsOf(request.templateId);
        break;
      case "applyTextEffect":
        one.text = withLook(one.text, request.effectId);
        break;
      case "setTextAnimation":
        one.textAnimations[edge] = { ...(one.textAnimations[edge] ?? { kind: "fade", direction: null, durationTicks: 0.8 * SECOND }), ...request.changes };
        break;
      case "removeTextAnimation":
        one.textAnimations[edge] = null;
        break;
      case "setTextLoop":
        one.textAnimations.loop = { ...(one.textAnimations.loop ?? { periodTicks: SECOND }), ...request.changes };
        break;
      case "removeTextLoop":
        one.textAnimations.loop = null;
        break;
    }
    return [];
  }
  let saved = params.has("saved") ? [["Style 1", "museum"], ["Style 2", "big_headline"], ["Style 3", "jelly_bean"]] : [];
  const titleStyles = () => ({
    styles: [
      ...LETTERINGS.map((name) => ({ name, isBuiltIn: true, cycle: null })),
      ...saved.map(([name]) => ({ name, isBuiltIn: false, cycle: { durationTicks: 3 * SECOND, wholeAtTicks: 1.5 * SECOND } })),
    ],
    unreadableCount: 0,
    problem: null,
  });
  function drawTile({ subject, text, width, height, timeTicks }) {
    const canvas = new OffscreenCanvas(width, height);
    const context = canvas.getContext("2d", { willReadFrequently: true });
    const lines = text.split("\n");
    let styled = plainText(text, 100);
    const id = subject.id ?? subject.name;
    if (id) styled = withLook(styled, saved.find(([name]) => name === id)?.[1] ?? id);
    if (subject.kind === "font") styled.fontFamily = subject.family;
    if (["entry", "exit", "loop"].includes(subject.kind)) styled.isBold = true;
    const size = sizeOf(styled);
    const fit = Math.min((width * 0.84) / size.width, (height * 0.8) / size.height, (height * 0.4) / 100);
    context.translate(width / 2, height / 2);
    context.scale(fit, fit);
    const seconds = timeTicks / SECOND;
    if (subject.kind === "template") move(context, animationsOf(id).entry.kind, Math.min(1, (seconds % 3) / 1), 100);
    if (subject.kind === "entry") move(context, subject.animation, Math.min(1, seconds % 2), 100);
    if (subject.kind === "exit") move(context, subject.animation, Math.min(1, Math.max(0, 2 - (seconds % 2.25))), 100);
    if (subject.kind === "loop") swing(context, subject.animation, seconds % 1, 100);
    write(context, styled);
    void lines;
    return context.getImageData(0, 0, width, height).data;
  }
  window.standinTiles = { messages: 0, tiles: 0 };
  const textCommands = {
    get_text_library: async () => {
      await document.fonts.ready;
      return {
        templateCategories: ["trending", "titles", "vlog", "social", "elegant", "retro", "fun"],
        templates: TEMPLATES.map(([id, category]) => ({ id, category, cycle: { durationTicks: 3 * SECOND, wholeAtTicks: 1.2 * SECOND } })),
        titleStyles: titleStyles(),
        animations: KINDS.map((kind) => ({ kind })),
        loops: LOOPS.map((kind) => ({ kind, defaultPeriodTicks: SECOND })),
        fontCategories: ["bold", "elegant", "handwritten", "retro", "mono"],
        fonts: FONTS.map(([family, categories]) => ({ family, categories })),
      };
    },
    get_text_tiles: async ({ requests }) => {
      window.standinTiles.messages += 1;
      window.standinTiles.tiles += requests.length;
      const pictures = requests.map((request) => ({ request, pixels: drawTile(request) }));
      const buffer = new ArrayBuffer(pictures.reduce((sum, { pixels }) => sum + 8 + pixels.length, 0));
      let at = 0;
      for (const { request, pixels } of pictures) {
        new DataView(buffer).setUint32(at, request.width, true);
        new DataView(buffer).setUint32(at + 4, request.height, true);
        new Uint8Array(buffer, at + 8).set(pixels);
        at += 8 + pixels.length;
      }
      return buffer;
    },
    apply_title_style: ({ clipId, name }) => applyEdit({ type: "applyTextTemplate", clipId, templateId: saved.find(([one]) => one === name)?.[1] ?? name }),
    save_title_style: ({ name }) => {
      saved = [...saved, [name, "wedding_script"]];
      return { styles: titleStyles(), replaced: false };
    },
    delete_title_style: ({ name }) => {
      saved = saved.filter(([one]) => one !== name);
      return titleStyles();
    },
  };

  // ----- A phone's keyboard: only the visual viewport gets smaller -----
  if (!params.has("nokeyboard")) {
    const KEYBOARD = 336;
    const viewport = Object.assign(new EventTarget(), { height: innerHeight, width: innerWidth, offsetTop: 0, offsetLeft: 0, scale: 1 });
    Object.defineProperty(window, "visualViewport", { value: viewport });
    const panel = document.createElement("div");
    panel.style.cssText = `position:fixed;left:0;right:0;bottom:0;height:${KEYBOARD}px;z-index:9999;background:#26282b;display:none;padding:14px 6px;color:#ddd;font:20px system-ui;text-align:center;box-sizing:border-box`;
    panel.innerHTML = ["azertyuiop", "qsdfghjklm", "wxcvbn"].map((row) => `<div style="display:flex;gap:5px;justify-content:center;margin-bottom:10px">${[...row].map((letter) => `<span style="flex:0 1 36px;background:#4a4d52;border-radius:6px;padding:12px 0">${letter}</span>`).join("")}</div>`).join("");
    document.addEventListener("DOMContentLoaded", () => document.documentElement.append(panel));
    const raise = (isUp) => {
      panel.style.display = isUp ? "block" : "none";
      viewport.height = innerHeight - (isUp ? KEYBOARD : 0);
      viewport.dispatchEvent(new Event("resize"));
    };
    document.addEventListener("focusin", (event) => event.target.matches?.("textarea, input:not([type=range])") && setTimeout(() => raise(true), 60));
    document.addEventListener("focusout", (event) => event.target.matches?.("textarea, input:not([type=range])") && setTimeout(() => raise(false), 60));
    window.standinKeyboard = raise;
  }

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

  function frameBuffer(ticks, maxWidth, maxHeight, shown = view) {
    const scale = Math.min(maxWidth / CANVAS.width, maxHeight / CANVAS.height, 1);
    const width = Math.max(2, Math.round((CANVAS.width * scale) / 2) * 2);
    const height = Math.max(2, Math.round((CANVAS.height * scale) / 2) * 2);
    const canvas = new OffscreenCanvas(width, height);
    const context = canvas.getContext("2d", { willReadFrequently: true });
    const { scene, seconds } = sceneAt(ticks);
    paint(context, width, height, scene, seconds);
    context.textAlign = "center";
    context.textBaseline = "middle";
    for (const one of shown.tracks.flatMap((track) => track.clips)) {
      if (one.kind === "text" && ticks >= one.startTicks && ticks < one.startTicks + one.durationTicks) {
        context.save();
        context.scale(height / CANVAS.height, height / CANVAS.height);
        context.translate(540 + one.positionX.value, 960 + one.positionY.value);
        context.rotate((one.rotation.value * Math.PI) / 180);
        context.scale(one.scale.value, one.scale.value);
        const entry = one.textAnimations.entry, loop = one.textAnimations.loop, exit = one.textAnimations.exit;
        const inside = ticks - one.startTicks, left = one.startTicks + one.durationTicks - ticks;
        if (entry && inside < entry.durationTicks) move(context, entry.kind, inside / entry.durationTicks, one.text.fontSize);
        else if (exit && left < exit.durationTicks) move(context, exit.kind, left / exit.durationTicks, one.text.fontSize);
        else if (loop) swing(context, loop.kind, (inside % loop.periodTicks) / loop.periodTicks, one.text.fontSize);
        write(context, one.text);
        context.restore();
      }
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

  const respond = (changed = {}) => {
    view = { ...view, revision: view.revision + 1, ...changed, tracks: (changed.tracks ?? view.tracks).map((one) => ({ ...one, clips: one.clips.map((c) => ({ ...c })) })) };
    return { view, outcome: { createdClipIds: [], notices: [] } };
  };
  const findClip = (id) => view.tracks.flatMap((one) => one.clips).find((one) => one.id === id);

  function applyEdit(request) {
    (window.standinEdits ??= []).push(request);
    const next = structuredClone(view);
    const createdClipIds = change(next, request);
    const answer = respond({ tracks: next.tracks, undoLabel: request.type });
    for (const one of view.tracks.flatMap((track) => track.clips)) {
      const original = videos.find((video) => video.id === one.id);
      if (original) Object.assign(original, { positionX: one.positionX, positionY: one.positionY, scale: one.scale, rotation: one.rotation });
    }
    return { ...answer, outcome: { createdClipIds, notices: [] } };
  }

  const commands = {
    ...textCommands,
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
      const { width, height } = sizeOf(one.text), s = one.scale.value, turn = (one.rotation.value * Math.PI) / 180;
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
      let shown = view;
      if (request) {
        shown = structuredClone(view);
        change(shown, request);
      }
      const answer = new Response(frameBuffer(Number(query.get("time")), Number(query.get("width")), Number(query.get("height")), shown));
      return answer;
    }
    return realFetch(address, options);
  };
  // A phone's bars.
  const bars = document.createElement("style");
  bars.textContent = ":root{--safe-top:34px !important;--safe-bottom:18px !important}";
  document.addEventListener("DOMContentLoaded", () => document.head.append(bars));
})();
