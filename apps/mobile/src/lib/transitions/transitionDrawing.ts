// What each transition looks like, drawn small on a canvas for the tiles of the
// transition sheet: one function by kind, from two pictures and how far the
// transition is. They follow the engine's own formulas (`kadr-render`,
// `transitions.rs` and `transition_combining/combine.rs`) with what a 2D canvas
// does fast: moved pictures, clipped shapes, a few copies laid over each other
// for a blur. At 0 a tile shows the leaving picture alone, at 1 the arriving one.
//
// Lengths are fractions of the tile's side, x to the right and y downwards.

import type { TransitionDirection, TransitionKind } from "$desktop/api/types";

/** What the drawings use of a canvas (tests give one that reads its points). */
export type TileContext = Pick<
  CanvasRenderingContext2D,
  | "save"
  | "restore"
  | "translate"
  | "rotate"
  | "scale"
  | "beginPath"
  | "moveTo"
  | "lineTo"
  | "arc"
  | "rect"
  | "quadraticCurveTo"
  | "closePath"
  | "clip"
  | "fill"
  | "stroke"
  | "fillRect"
  | "drawImage"
  | "createLinearGradient"
  | "createRadialGradient"
  | "globalAlpha"
  | "globalCompositeOperation"
  | "fillStyle"
  | "strokeStyle"
  | "lineWidth"
  | "shadowColor"
  | "shadowBlur"
>;

/** How blurred each of a picture's blurred copies is, in tile sides. */
export const BLUR_RADII = [0.02, 0.05, 0.1] as const;
/** How many squares a side of each pixelated copy has. */
export const PIXELATED_SIDES = [44, 30, 22, 16, 12] as const;

/** One of the two pictures, with the copies the drawings read: made once, before anything moves. */
export interface TilePicture {
  /** The picture, square. */
  sharp: CanvasImageSource;
  /** `sharp` in the middle of its mirror images, three sides wide: for what reads past its edges. */
  wide: CanvasImageSource;
  /** The pixels of a side of `sharp` in `wide`. */
  side: number;
  /** One by `BLUR_RADII`. */
  blurred: CanvasImageSource[];
  /** One by `PIXELATED_SIDES`, as large as `sharp`. */
  pixelated: CanvasImageSource[];
  /** Its red, and its green and blue, alone. */
  red: CanvasImageSource;
  cyan: CanvasImageSource;
}

/** The pictures on each side of the cut. */
export interface TilePair {
  leaving: TilePicture;
  arriving: TilePicture;
}

/** What a tile draws. */
export interface TileStyle {
  kind: TransitionKind;
  /** `null` for a kind that has none. */
  direction: TransitionDirection | null;
}

interface Point {
  x: number;
  y: number;
}

interface Scene extends TilePair {
  context: TileContext;
  /** The tile's side, in the canvas's pixels. */
  size: number;
  /** From 0 to 1. */
  progress: number;
  /** The way the style goes (`combine.rs` spells them the same). */
  step: Point;
}

const STEPS: Record<TransitionDirection, Point> = {
  left: { x: -1, y: 0 },
  right: { x: 1, y: 0 },
  up: { x: 0, y: -1 },
  down: { x: 0, y: 1 },
  in: { x: 1, y: 0 },
  out: { x: -1, y: 0 },
  horizontal: { x: 1, y: 0 },
  vertical: { x: 0, y: 1 },
};

const TURN = 2 * Math.PI;
/** From the tile's centre to a corner. */
const HALF_DIAGONAL = Math.SQRT1_2;
const BLACK = "#000000";
const WHITE = "#ffffff";

/** Draws `style` at `progress` (0 to 1) on a tile `size` pixels wide. */
export function drawTransition(
  context: TileContext,
  style: TileStyle,
  progress: number,
  pair: TilePair,
  size: number,
): void {
  const step = style.direction ? STEPS[style.direction] : { x: 1, y: 0 };
  context.save();
  DRAWINGS[style.kind]({ ...pair, context, size, step, progress: clamp(progress) });
  context.restore();
}

// ----- Curves -----

function clamp(value: number): number {
  return Math.min(Math.max(value, 0), 1);
}

function mix(from: number, to: number, fraction: number): number {
  return from + (to - from) * fraction;
}

/** 0 below `low`, 1 above `high`, smooth between them. */
function softStep(low: number, high: number, value: number): number {
  return ease(clamp((value - low) / (high - low)));
}

/** Starts and ends gently. */
function ease(progress: number): number {
  return progress * progress * (3 - 2 * progress);
}

/** Starts and ends more gently, and goes faster in the middle. */
function easeStrongly(progress: number): number {
  return progress ** 3 * (progress * (progress * 6 - 15) + 10);
}

/** 0 at both ends, 1 in the middle. */
function bell(progress: number): number {
  return progress <= 0 || progress >= 1 ? 0 : Math.sin(progress * Math.PI);
}

/** 0 at both ends, 1 soon after the start and until soon before the end. */
function decoration(progress: number): number {
  return softStep(0, 0.14, progress) * (1 - softStep(0.86, 1, progress));
}

// ----- Noise -----

/** A number from 0 to 1 that looks random, always the same for the same whole numbers. */
function hash(x: number, y: number, seed: number): number {
  let bits = (Math.imul(x, 0x9e3779b1) + Math.imul(y, 0x85ebca77) + Math.imul(seed, 0xc2b2ae3d)) >>> 0;
  bits = Math.imul(bits ^ (bits >>> 15), 0x2c1b3c6d) >>> 0;
  bits = Math.imul(bits ^ (bits >>> 12), 0x297a2d39) >>> 0;
  return ((bits ^ (bits >>> 15)) >>> 8) / 16_777_216;
}

/** Smooth noise from 0 to 1 along a line, one bump per unit. */
function smoothNoise(position: number, seed: number): number {
  const cell = Math.floor(position);
  return mix(hash(cell, 0, seed), hash(cell + 1, 0, seed), ease(position - cell));
}

/** An uneven edge from -0.5 to 0.5. */
function ragged(position: number, seed: number): number {
  return 0.7 * smoothNoise(position * 3, seed) + 0.3 * smoothNoise(position * 8, seed + 1) - 0.5;
}

// ----- Pictures -----

/** Draws a whole picture over the tile. */
function drawWhole({ context, size }: Scene, image: CanvasImageSource, alpha = 1): void {
  if (alpha <= 0) {
    return;
  }
  context.save();
  context.globalAlpha *= alpha;
  context.drawImage(image, 0, 0, size, size);
  context.restore();
}

/** The leaving picture, then `fraction` of the arriving one over it. */
function dissolve(scene: Scene, fraction: number): void {
  if (fraction < 1) {
    drawWhole(scene, scene.leaving.sharp);
  }
  drawWhole(scene, scene.arriving.sharp, fraction);
}

/** Draws a picture moved by `x`, `y` (in sides) and scaled around its centre. */
function drawMoved({ context, size }: Scene, picture: TilePicture, x: number, y: number, scale = 1, alpha = 1): void {
  if (alpha <= 0 || scale <= 0) {
    return;
  }
  context.save();
  context.globalAlpha *= alpha;
  const side = size * scale;
  context.drawImage(picture.sharp, (0.5 + x) * size - side / 2, (0.5 + y) * size - side / 2, side, side);
  context.restore();
}

/** Draws a picture turned by `angle`, scaled and moved, its mirror images around it. */
function drawTurned({ context, size }: Scene, picture: TilePicture, angle: number, scale: number, x = 0, y = 0): void {
  context.save();
  context.translate((0.5 + x) * size, (0.5 + y) * size);
  context.rotate(angle);
  context.scale(scale, scale);
  context.drawImage(picture.wide, -1.5 * size, -1.5 * size, 3 * size, 3 * size);
  context.restore();
}

/** Copies the part of a picture at `x`, `y` (which may be past its edges) to `toX`, `toY`. */
function drawPart(
  { context, size }: Scene,
  picture: TilePicture,
  part: { x: number; y: number; width: number; height: number },
  toX: number,
  toY: number,
): void {
  // On whole pixels, or a line shows between two parts side by side.
  const [left, top] = [Math.round(toX * size), Math.round(toY * size)];
  context.drawImage(
    picture.wide,
    (1 + part.x) * picture.side,
    (1 + part.y) * picture.side,
    part.width * picture.side,
    part.height * picture.side,
    left,
    top,
    Math.round((toX + part.width) * size) - left,
    Math.round((toY + part.height) * size) - top,
  );
}

/** A picture blurred over `radius` (in sides), between two of its blurred copies. */
function drawBlurred(scene: Scene, picture: TilePicture, radius: number, alpha = 1): void {
  const copies = [picture.sharp, ...picture.blurred];
  const radii = [0, ...BLUR_RADII];
  const above = radii.findIndex((known) => known >= radius);
  const upper = above === -1 ? radii.length - 1 : above;
  const lower = Math.max(0, upper - 1);
  const span = (radii[upper] ?? 0) - (radii[lower] ?? 0);
  const fraction = span > 0 ? clamp((radius - (radii[lower] ?? 0)) / span) : 0;
  drawWhole(scene, copies[lower] ?? picture.sharp, alpha);
  drawWhole(scene, copies[upper] ?? picture.sharp, alpha * fraction);
}

/**
 * The mean of `count` copies drawn by `draw`, each at its `instant` (-0.5 to
 * 0.5): the blur of a movement. `fraction` of them show the arriving picture.
 */
function drawSmeared(
  scene: Scene,
  count: number,
  fraction: number,
  draw: (isArriving: boolean, instant: number) => void,
): void {
  const { context } = scene;
  for (let index = 0; index < count; index += 1) {
    context.save();
    context.globalAlpha /= index + 1;
    // The golden ratio spreads the arriving copies among the others.
    draw((index * 0.618) % 1 < fraction, (index + 0.5) / count - 0.5);
    context.restore();
  }
}

/** Covers the tile with a plain colour. */
function cover({ context, size }: Scene, color: string, alpha: number): void {
  if (alpha <= 0) {
    return;
  }
  context.save();
  context.globalAlpha *= alpha;
  context.fillStyle = color;
  context.fillRect(0, 0, size, size);
  context.restore();
}

// ----- Shapes -----

/** The point `along` the way of the style (0 where it comes from, 1 where it goes) and `across` it. */
function placeOf({ step, size }: Scene, along: number, across: number): [number, number] {
  if (step.x !== 0) {
    return [(step.x > 0 ? along : 1 - along) * size, across * size];
  }
  return [across * size, (step.y > 0 ? along : 1 - along) * size];
}

/** Adds what is before `edge`, a place along the way for each place across it. */
function pathBehind(scene: Scene, edge: (across: number) => number, points = 1): void {
  const { context } = scene;
  context.moveTo(...placeOf(scene, -2, -0.01));
  for (let index = 0; index <= points; index += 1) {
    const across = -0.01 + (1.02 * index) / points;
    context.lineTo(...placeOf(scene, Math.max(-2, edge(across)), across));
  }
  context.lineTo(...placeOf(scene, -2, 1.01));
  context.closePath();
}

/**
 * Draws a picture inside a shape with a soft edge: several shapes one inside
 * the other, each `addPath`ed at its distance from the edge, add up to a ramp
 * `softness` wide on each side.
 */
function drawInside(
  scene: Scene,
  image: CanvasImageSource,
  softness: number,
  addPath: (distance: number) => void,
  layers = 4,
): void {
  const { context } = scene;
  for (let layer = 0; layer < layers; layer += 1) {
    context.save();
    context.beginPath();
    addPath(softness * (1 - (2 * layer + 1) / layers));
    context.clip();
    drawWhole(scene, image, 1 / (layers - layer));
    context.restore();
  }
}

/** The edge of a soft shape growing over `end`, out of the way at both ends. */
function edgeAt(progress: number, end: number, softness: number): number {
  return mix(-softness, end + softness, ease(progress));
}

/** Darkens the tile next to an edge across the way: `strength` at `from`, nothing at `to`. */
function shadeFrom(scene: Scene, from: number, to: number, strength: number): void {
  if (strength <= 0) {
    return;
  }
  const { context, size } = scene;
  const [startX, startY] = placeOf(scene, from, 0);
  const [endX, endY] = placeOf(scene, to, 1);
  const isAcross = scene.step.x !== 0;
  const gradient = context.createLinearGradient(startX, isAcross ? 0 : startY, isAcross ? endX : 0, isAcross ? 0 : endY);
  gradient.addColorStop(0, `rgba(0, 0, 0, ${strength})`);
  gradient.addColorStop(1, "rgba(0, 0, 0, 0)");
  context.fillStyle = gradient;
  if (isAcross) {
    context.fillRect(Math.min(startX, endX), 0, Math.abs(endX - startX), size);
  } else {
    context.fillRect(0, Math.min(startY, endY), size, Math.abs(endY - startY));
  }
}

const SHADOW_STRENGTH = 0.45;
const SHADOW_REACH = 0.14;

/** The leaving picture, with the arriving one inside a growing shape. */
function growShape(scene: Scene, end: number, softness: number, addPath: (edge: number) => void, layers = 4): void {
  const edge = edgeAt(scene.progress, end, softness);
  drawWhole(scene, scene.leaving.sharp);
  drawInside(scene, scene.arriving.sharp, softness, (distance) => addPath(edge + distance), layers);
}

function addCircle({ context, size }: Scene, radius: number): void {
  if (radius > 0) {
    context.arc(size / 2, size / 2, radius * size, 0, TURN);
  }
}

// ----- One function by kind -----

function dipThrough(scene: Scene, color: string): void {
  const isBefore = scene.progress < 0.5;
  drawWhole(scene, (isBefore ? scene.leaving : scene.arriving).sharp);
  cover(scene, color, ease(1 - Math.abs(2 * scene.progress - 1)));
}

function slide(scene: Scene): void {
  const travelled = ease(scene.progress);
  const { step } = scene;
  drawMoved(scene, scene.leaving, step.x * travelled, step.y * travelled);
  drawMoved(scene, scene.arriving, step.x * (travelled - 1), step.y * (travelled - 1));
}

function zoom(scene: Scene): void {
  const growth = scene.step.x > 0 ? 2 : 0.5;
  const eased = ease(scene.progress);
  cover(scene, BLACK, 1);
  drawMoved(scene, scene.leaving, 0, 0, mix(1, growth, eased));
  drawMoved(scene, scene.arriving, 0, 0, mix(1 / growth, 1, eased), scene.progress);
}

function coverWith(scene: Scene): void {
  const eased = easeStrongly(scene.progress);
  drawWhole(scene, scene.leaving.sharp);
  cover(scene, BLACK, 0.3 * eased);
  shadeFrom(scene, eased, eased + SHADOW_REACH, SHADOW_STRENGTH * softStep(0, 0.12, scene.progress));
  drawMoved(scene, scene.arriving, scene.step.x * (eased - 1), scene.step.y * (eased - 1));
}

function reveal(scene: Scene): void {
  const eased = easeStrongly(scene.progress);
  drawWhole(scene, scene.arriving.sharp);
  cover(scene, BLACK, 0.3 * (1 - eased));
  shadeFrom(scene, eased, eased - SHADOW_REACH, SHADOW_STRENGTH * (1 - softStep(0.88, 1, scene.progress)));
  drawMoved(scene, scene.leaving, scene.step.x * eased, scene.step.y * eased);
}

function stretch(scene: Scene): void {
  const pull = ease(1 - Math.abs(2 * scene.progress - 1));
  const length = 1 + 6 * pull * pull;
  const { context, size, step } = scene;
  const draw = (picture: TilePicture, isHeldAtStart: boolean, alpha: number) => {
    // Held by the side it comes from (the leaving one) or goes to (the arriving one).
    const isAtOrigin = isHeldAtStart === step.x + step.y > 0;
    const start = isAtOrigin ? 0 : size * (1 - length);
    context.save();
    context.globalAlpha *= alpha;
    if (step.x !== 0) {
      context.drawImage(picture.sharp, start, 0, size * length, size);
    } else {
      context.drawImage(picture.sharp, 0, start, size, size * length);
    }
    context.restore();
  };
  const fraction = softStep(0.4, 0.6, scene.progress);
  if (fraction < 1) {
    draw(scene.leaving, true, 1);
  }
  if (fraction > 0) {
    draw(scene.arriving, false, fraction);
  }
}

function spin(scene: Scene): void {
  const angle = 1.9;
  const travelled = easeStrongly(scene.progress);
  const middle = bell(scene.progress);
  const spread = 0.4 * middle * middle;
  drawSmeared(scene, spread > 0.01 ? 7 : 1, softStep(0.42, 0.58, scene.progress), (isArriving, instant) => {
    const turned = angle * (isArriving ? travelled - 1 : travelled) + spread * instant;
    drawTurned(scene, isArriving ? scene.arriving : scene.leaving, turned, 1 + 0.35 * middle);
  });
}

function shrink(scene: Scene): void {
  const eased = ease(scene.progress);
  const { context, size } = scene;
  drawMoved(scene, scene.arriving, 0, 0, 1.12 - 0.12 * eased);
  cover(scene, BLACK, 0.4 * (1 - eased));
  context.save();
  context.shadowColor = `rgba(0, 0, 0, ${0.6 * softStep(0, 0.1, scene.progress)})`;
  context.shadowBlur = 0.1 * size;
  drawMoved(scene, scene.leaving, 0, 0, 1 - eased, 1 - softStep(0.85, 1, scene.progress));
  context.restore();
}

function blurDissolve(scene: Scene): void {
  const radius = 0.07 * bell(scene.progress);
  const fraction = softStep(0.25, 0.75, scene.progress);
  if (fraction < 1) {
    drawBlurred(scene, scene.leaving, radius);
  }
  if (fraction > 0) {
    drawBlurred(scene, scene.arriving, radius, fraction);
  }
}

function zoomBlur(scene: Scene): void {
  const growth = 2.6;
  const travelled = easeStrongly(scene.progress);
  const spread = 0.42 * bell(scene.progress);
  drawSmeared(scene, spread > 0.02 ? 8 : 1, softStep(0.38, 0.62, scene.progress), (isArriving, instant) => {
    const scale = growth ** (scene.step.x * (isArriving ? travelled - 1 : travelled));
    drawTurned(scene, isArriving ? scene.arriving : scene.leaving, 0, scale * (1 + spread * instant));
  });
}

function whipPan(scene: Scene): void {
  const { progress, step, context, size, leaving, arriving } = scene;
  const travelled = easeStrongly(progress);
  const speed = 16 * progress ** 2 * (1 - progress) ** 2;
  const isFast = speed > 0.2;
  drawWhole(scene, (progress < 0.5 ? leaving : arriving).sharp);
  drawSmeared(scene, speed > 0.02 ? 9 : 1, 0, (_isArriving, instant) => {
    const shift = travelled + 0.4 * speed * instant;
    const draw = (picture: TilePicture, place: number) =>
      context.drawImage(
        (isFast ? picture.blurred[0] : undefined) ?? picture.sharp,
        step.x * place * size,
        step.y * place * size,
        size,
        size,
      );
    // The arriving picture follows the leaving one on the same strip.
    draw(leaving, shift);
    draw(arriving, shift - 1);
  });
}

function whiteFlash(scene: Scene): void {
  const peak = 0.35;
  const isBefore = scene.progress < peak;
  const light = isBefore ? softStep(0, peak, scene.progress) : 1 - softStep(peak, 1, scene.progress);
  drawWhole(scene, (isBefore ? scene.leaving : scene.arriving).sharp);
  cover(scene, WHITE, light * light);
}

function lightFade(scene: Scene): void {
  const { context, progress } = scene;
  const fraction = ease(progress);
  const glow = bell(progress);
  dissolve(scene, fraction);
  if (glow > 0) {
    context.globalCompositeOperation = "screen";
    drawBlurred(scene, scene.leaving, 0.1, glow * (1 - fraction));
    drawBlurred(scene, scene.arriving, 0.1, glow * (0.3 + 0.7 * fraction));
    cover(scene, "#fff2dc", 0.3 * glow);
  }
}

function filmBurn(scene: Scene): void {
  const { context, progress, size } = scene;
  const front = mix(-0.5, 1.5, progress);
  drawWhole(scene, scene.leaving.sharp);
  const edge = (across: number) => front + 0.4 * ragged(across + progress, 41);
  drawInside(scene, scene.arriving.sharp, 0.12, (distance) =>
    pathBehind({ ...scene, step: { x: 1, y: 0 } }, (across) => edge(across) + distance, 16),
  );
  const heat = decoration(progress) * (0.9 + 0.1 * hash(Math.floor(progress * 24), 0, 43));
  if (heat <= 0) {
    return;
  }
  // The light of the burning film: a few warm glows along its edge.
  context.globalCompositeOperation = "screen";
  context.globalAlpha *= heat;
  for (let glow = 0; glow < 4; glow += 1) {
    const across = (glow + 0.5) / 4;
    const x = edge(across) * size;
    const y = across * size;
    const reach = (0.42 + 0.2 * hash(glow, 1, 44)) * size;
    const light = context.createRadialGradient(x, y, 0, x, y, reach);
    light.addColorStop(0, "rgba(255, 240, 200, 1)");
    light.addColorStop(0.35, "rgba(255, 176, 70, 0.85)");
    light.addColorStop(0.7, "rgba(230, 70, 10, 0.4)");
    light.addColorStop(1, "rgba(200, 30, 0, 0)");
    context.fillStyle = light;
    context.fillRect(x - reach, y - reach, 2 * reach, 2 * reach);
  }
}

function wipe(scene: Scene): void {
  growShape(scene, 1, 0.06, (edge) => pathBehind(scene, () => edge));
}

function diagonalWipe(scene: Scene): void {
  const { context, size, step } = scene;
  // From corner to corner: the way turned an eighth of a turn, as the engine does.
  const way = { x: (step.x - step.y) * Math.SQRT1_2, y: (step.x + step.y) * Math.SQRT1_2 };
  growShape(scene, 1, 0.05, (edge) => {
    const distance = (edge - 0.5) * Math.SQRT2;
    const corner = (along: number, across: number): [number, number] => [
      (0.5 + way.x * along - way.y * across) * size,
      (0.5 + way.y * along + way.x * across) * size,
    ];
    context.moveTo(...corner(-2, -1));
    context.lineTo(...corner(distance, -1));
    context.lineTo(...corner(distance, 1));
    context.lineTo(...corner(-2, 1));
    context.closePath();
  });
}

function circleOpen(scene: Scene): void {
  growShape(scene, HALF_DIAGONAL, 0.02, (edge) => addCircle(scene, edge), 2);
}

function circleClose(scene: Scene): void {
  const radius = mix(HALF_DIAGONAL + 0.02, -0.02, ease(scene.progress));
  drawWhole(scene, scene.arriving.sharp);
  drawInside(scene, scene.leaving.sharp, 0.02, (distance) => addCircle(scene, radius + distance), 2);
}

function diamond(scene: Scene): void {
  const { context, size } = scene;
  growShape(
    scene,
    1,
    0.025,
    (edge) => {
      if (edge > 0) {
        context.moveTo(size / 2, (0.5 - edge) * size);
        context.lineTo((0.5 + edge) * size, size / 2);
        context.lineTo(size / 2, (0.5 + edge) * size);
        context.lineTo((0.5 - edge) * size, size / 2);
        context.closePath();
      }
    },
    2,
  );
}

function clockWipe(scene: Scene): void {
  const { context, size } = scene;
  growShape(
    scene,
    1,
    0.012,
    (edge) => {
      if (edge >= 1) {
        context.rect(0, 0, size, size);
      } else if (edge > 0) {
        context.moveTo(size / 2, size / 2);
        context.arc(size / 2, size / 2, size, -TURN / 4, -TURN / 4 + edge * TURN);
        context.closePath();
      }
    },
    2,
  );
}

const SLAT_COUNT = 6;

function blinds(scene: Scene): void {
  const { context, size, progress, step } = scene;
  const isAcross = step.x > 0;
  const slats = Array.from({ length: SLAT_COUNT }, (_, slat) => {
    const own = clamp(progress * 1.4 - (0.4 * slat) / (SLAT_COUNT - 1));
    return { start: slat / SLAT_COUNT, opened: ease(own) / SLAT_COUNT, shadow: 0.5 * bell(own) };
  });
  drawWhole(scene, scene.leaving.sharp);
  context.save();
  context.beginPath();
  for (const { start, opened } of slats) {
    if (opened > 0) {
      context.rect(isAcross ? 0 : start * size, isAcross ? start * size : 0, isAcross ? size : opened * size, isAcross ? opened * size : size);
    }
  }
  context.clip();
  drawWhole(scene, scene.arriving.sharp);
  context.restore();
  // The slats run across the way of the shadow under each.
  const down: Scene = { ...scene, step: isAcross ? { x: 0, y: 1 } : { x: 1, y: 0 } };
  for (const { start, opened, shadow } of slats) {
    const edge = start + opened;
    shadeFrom(down, edge, Math.min(edge + 0.05, start + 1 / SLAT_COUNT), shadow);
  }
}

function splitDoors(scene: Scene): void {
  const eased = easeStrongly(scene.progress);
  const opening = eased / 2;
  const isAcross = scene.step.x > 0;
  drawMoved(scene, scene.arriving, 0, 0, 1.1 - 0.1 * eased);
  cover(scene, BLACK, 0.35 * (1 - eased));
  const shadow = SHADOW_STRENGTH * (1 - softStep(0.8, 1, scene.progress));
  shadeFrom(scene, 0.5 - opening, Math.min(0.5, 0.5 - opening + SHADOW_REACH), shadow);
  shadeFrom(scene, 0.5 + opening, Math.max(0.5, 0.5 + opening - SHADOW_REACH), shadow);
  if (opening >= 0.5) {
    return;
  }
  if (isAcross) {
    drawPart(scene, scene.leaving, { x: 0, y: 0, width: 0.5, height: 1 }, -opening, 0);
    drawPart(scene, scene.leaving, { x: 0.5, y: 0, width: 0.5, height: 1 }, 0.5 + opening, 0);
  } else {
    drawPart(scene, scene.leaving, { x: 0, y: 0, width: 1, height: 0.5 }, 0, -opening);
    drawPart(scene, scene.leaving, { x: 0, y: 0.5, width: 1, height: 0.5 }, 0, 0.5 + opening);
  }
}

const STRIP_COUNT = 6;

function slices(scene: Scene): void {
  const width = 1 / STRIP_COUNT;
  for (let strip = 0; strip < STRIP_COUNT; strip += 1) {
    const way = strip % 2 === 0 ? 1 : -1;
    const travelled = easeStrongly(clamp(scene.progress * 1.4 - (0.4 * strip) / (STRIP_COUNT - 1)));
    const part = { x: strip * width, y: 0, width, height: 1 };
    if (travelled < 1) {
      drawPart(scene, scene.leaving, part, strip * width, way * travelled);
    }
    if (travelled > 0) {
      drawPart(scene, scene.arriving, part, strip * width, way * (travelled - 1));
    }
  }
}

function blink(scene: Scene): void {
  const { context, size, progress } = scene;
  const openness = ease(Math.abs(2 * progress - 1));
  drawBlurred(scene, progress < 0.5 ? scene.leaving : scene.arriving, 0.03 * (1 - openness));
  const lid = mix(-0.14, 1.95, openness) / 2;
  const layers = 3;
  for (let layer = 0; layer < layers; layer += 1) {
    const height = lid + 0.05 * ((2 * layer + 1) / layers - 1);
    // Wide open, the eyelids are off the tile.
    if (height * 0.64 >= 0.5) {
      continue;
    }
    context.save();
    context.globalAlpha /= layers - layer;
    context.fillStyle = BLACK;
    context.beginPath();
    context.rect(0, 0, size, size);
    if (height > 0) {
      // The eye: 0.64 of its height at the sides, all of it in the middle.
      const [side, bend] = [0.64 * height, 1.36 * height];
      context.moveTo(0, (0.5 - side) * size);
      context.quadraticCurveTo(size / 2, (0.5 - bend) * size, size, (0.5 - side) * size);
      context.lineTo(size, (0.5 + side) * size);
      context.quadraticCurveTo(size / 2, (0.5 + bend) * size, 0, (0.5 + side) * size);
      context.closePath();
    }
    context.fill("evenodd");
    context.restore();
  }
}

function pixelate(scene: Scene): void {
  const coarseness = ease(1 - Math.abs(2 * scene.progress - 1));
  // The squares grow in steps, so that they do not crawl.
  const copy = Math.floor(coarseness * (PIXELATED_SIDES.length + 0.99)) - 1;
  const fraction = softStep(0.4, 0.6, scene.progress);
  if (fraction < 1) {
    drawWhole(scene, scene.leaving.pixelated[copy] ?? scene.leaving.sharp);
  }
  drawWhole(scene, scene.arriving.pixelated[copy] ?? scene.arriving.sharp, fraction);
}

const GLITCH_BANDS = 11;

function glitch(scene: Scene): void {
  const { context, progress } = scene;
  const power = bell(progress);
  const tick = Math.floor(progress * 10);
  const switchAfter = softStep(0.25, 0.75, progress);
  const height = 1 / GLITCH_BANDS;
  for (let band = 0; band < GLITCH_BANDS; band += 1) {
    // Each band switches to the arriving picture on its own, and jumps at each step.
    const picture = hash(band >> 1, band, 71) < switchAfter ? scene.arriving : scene.leaving;
    const jump = hash(band, tick, 51) < 0.6 * power ? (hash(band, tick, 52) - 0.5) * 0.5 * power : 0;
    drawPart(scene, picture, { x: -jump, y: band * height, width: 1, height }, 0, band * height);
  }
  if (power > 0) {
    // The colours come apart.
    const split = 0.05 * power * (0.4 + hash(tick, 2, 5));
    const picture = progress < 0.5 ? scene.leaving : scene.arriving;
    context.globalCompositeOperation = "screen";
    context.globalAlpha *= 0.55 * power;
    context.drawImage(picture.red, split * scene.size, 0, scene.size, scene.size);
    context.drawImage(picture.cyan, -split * scene.size, 0, scene.size, scene.size);
  }
}

const BLOTCHES = 8;

function noiseDissolve(scene: Scene): void {
  const { context, size } = scene;
  // Blotches that start one after the other, and grow until they cover everything.
  const cell = 1 / BLOTCHES;
  const softness = 0.35;
  const edge = mix(0, 1 + softness, ease(scene.progress));
  drawWhole(scene, scene.leaving.sharp);
  context.beginPath();
  for (let row = 0; row < BLOTCHES; row += 1) {
    for (let column = 0; column < BLOTCHES; column += 1) {
      const start = 0.6 * hash(column >> 1, row >> 1, 11) + 0.4 * hash(column, row, 12);
      const grown = clamp((edge - start) / softness);
      if (grown <= 0) {
        continue;
      }
      const x = (column + 0.5 + 0.5 * (hash(column, row, 13) - 0.5)) * cell * size;
      const y = (row + 0.5 + 0.5 * (hash(column, row, 14) - 0.5)) * cell * size;
      const radius = 1.1 * grown * cell * size;
      context.moveTo(x + radius, y);
      context.arc(x, y, radius, 0, TURN);
    }
  }
  context.clip();
  drawWhole(scene, scene.arriving.sharp);
}

function vapourWipe(scene: Scene): void {
  const { context, progress, size } = scene;
  const reach = 0.5;
  const front = mix(-reach, 1 + reach, progress);
  const edge = (across: number) => front + 0.45 * ragged(across * 0.8 + progress, 23);
  drawWhole(scene, scene.leaving.sharp);
  drawInside(scene, scene.arriving.sharp, 0.2, (distance) => pathBehind(scene, (across) => edge(across) + distance, 14), 7);
  context.globalCompositeOperation = "screen";
  for (let puff = 0; puff < 5; puff += 1) {
    const across = (puff + 0.5) / 5;
    const [x, y] = placeOf(scene, edge(across), across);
    const radius = (0.16 + 0.08 * hash(puff, 0, 24)) * size;
    const mist = context.createRadialGradient(x, y, 0, x, y, radius);
    mist.addColorStop(0, "rgba(244, 248, 255, 0.36)");
    mist.addColorStop(1, "rgba(244, 248, 255, 0)");
    context.fillStyle = mist;
    context.fillRect(x - radius, y - radius, 2 * radius, 2 * radius);
  }
}

function wave(scene: Scene): void {
  const { context, progress, size } = scene;
  const height = 0.055;
  const front = edgeAt(progress, 1, height + 0.01);
  const edge = (across: number) =>
    front -
    height *
      (0.62 * Math.sin(across * TURN * 1.6 + progress * 9) + 0.38 * Math.sin(across * TURN * 3.4 - progress * 7));
  drawWhole(scene, scene.leaving.sharp);
  drawInside(scene, scene.arriving.sharp, 0.008, (distance) => pathBehind(scene, (across) => edge(across) + distance, 28), 2);
  const gleam = decoration(progress);
  if (gleam <= 0) {
    return;
  }
  context.strokeStyle = WHITE;
  for (const [behind, strength, width] of [
    [0, 0.55, 0.018],
    [0.05, 0.22, 0.012],
  ] as const) {
    context.globalAlpha = strength * gleam;
    context.lineWidth = width * size;
    context.beginPath();
    for (let index = 0; index <= 28; index += 1) {
      const across = index / 28;
      context.lineTo(...placeOf(scene, edge(across) - behind, across));
    }
    context.stroke();
  }
}

const HAZE_ROWS = 30;

function heatHaze(scene: Scene): void {
  const { context, progress } = scene;
  const power = bell(progress);
  const height = 1 / HAZE_ROWS;
  const drawBent = (picture: TilePicture) => {
    for (let row = 0; row < HAZE_ROWS; row += 1) {
      const y = row * height;
      const bend = 0.045 * power * (Math.sin(y * 21 + progress * 16) + 0.5 * Math.sin(y * 43 - progress * 11));
      const lift = 0.03 * power * Math.sin(y * 17 + progress * 13);
      drawPart(scene, picture, { x: bend, y: y + lift, width: 1, height }, 0, y);
    }
  };
  const fraction = softStep(0.25, 0.75, progress);
  if (fraction < 1) {
    drawBent(scene.leaving);
  }
  if (fraction > 0) {
    context.globalAlpha *= fraction;
    drawBent(scene.arriving);
  }
}

function shake(scene: Scene): void {
  const { progress } = scene;
  const power = bell(progress);
  drawSmeared(scene, power > 0.05 ? 4 : 1, softStep(0.42, 0.58, progress), (isArriving, instant) => {
    const time = progress + 0.03 * instant;
    drawTurned(
      scene,
      isArriving ? scene.arriving : scene.leaving,
      0.06 * power * Math.sin(time * 27),
      1 + 0.2 * power,
      0.075 * power * Math.sin(time * 40),
      0.06 * power * Math.cos(time * 33 + 1),
    );
  });
}

const DRAWINGS: Record<TransitionKind, (scene: Scene) => void> = {
  fade: (scene) => dissolve(scene, scene.progress),
  dipToBlack: (scene) => dipThrough(scene, BLACK),
  dipToWhite: (scene) => dipThrough(scene, WHITE),
  slide,
  zoom,
  cover: coverWith,
  reveal,
  stretch,
  spin,
  shrink,
  blurDissolve,
  zoomBlur,
  whipPan,
  whiteFlash,
  lightFade,
  filmBurn,
  wipe,
  diagonalWipe,
  circleOpen,
  circleClose,
  diamond,
  clockWipe,
  blinds,
  splitDoors,
  slices,
  blink,
  pixelate,
  glitch,
  noiseDissolve,
  vapourWipe,
  wave,
  heatHaze,
  shake,
};

/** The moment that shows a style best on a tile that does not move: halfway, unless both pictures are hidden there. */
export function stillProgressOf(kind: TransitionKind): number {
  const hidesBothHalfway: TransitionKind[] = ["dipToBlack", "dipToWhite", "blink"];
  return hidesBothHalfway.includes(kind) ? 0.3 : 0.5;
}
