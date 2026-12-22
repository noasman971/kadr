// A stand-in for a 2D canvas that keeps no pixels: it follows a few points of
// the tile and how much of each picture shows there, so that the transition
// drawings are tested without a screen. Blurs, colours and what a mirrored copy
// shows are not followed; a colour or a light counts as `other`, as much as it is
// opaque there. For tests only.

import type { TileContext, TilePicture } from "./transitionDrawing";

/** How much of each thing shows at a point, 1 in all. */
export interface Shown {
  leaving: number;
  arriving: number;
  other: number;
}

type Matrix = [number, number, number, number, number, number];
type Polygon = Array<[number, number]>;
interface Path {
  polygons: Polygon[];
  isEvenOdd: boolean;
}

/** A picture whose copies are all known as `name`. */
export function namedPicture(name: "leaving" | "arriving", side: number): TilePicture {
  const image = { name } as unknown as CanvasImageSource;
  const copies = [image, image, image];
  return { sharp: image, wide: image, side, blurred: copies, pixelated: [...copies, image, image], red: image, cyan: image };
}

/** How opaque a gradient is at a point: its colours are written `rgba(…, alpha)`. */
class PointGradient implements CanvasGradient {
  private readonly stops: Array<{ place: number; alpha: number }> = [];

  /** `placeOf` says where a point is from the gradient's first colour (0) to its last (1). */
  constructor(private readonly placeOf: (point: [number, number]) => number) {}

  addColorStop(place: number, color: string): void {
    this.stops.push({ place, alpha: Number(/, ([\d.e-]+)\)$/.exec(color)?.[1] ?? 1) });
  }

  alphaAt(point: [number, number]): number {
    const place = Math.min(Math.max(this.placeOf(point), 0), 1);
    const after = this.stops.findIndex((stop) => stop.place >= place);
    const next = this.stops[after];
    const last = this.stops[Math.max(0, after - 1)];
    if (!next || !last || next.place === last.place) {
      return next?.alpha ?? 0;
    }
    return last.alpha + ((next.alpha - last.alpha) * (place - last.place)) / (next.place - last.place);
  }
}

export class PointContext implements TileContext {
  globalAlpha = 1;
  globalCompositeOperation: GlobalCompositeOperation = "source-over";
  fillStyle: string | CanvasGradient | CanvasPattern = "";
  strokeStyle: string | CanvasGradient | CanvasPattern = "";
  lineWidth = 1;
  shadowColor = "";
  shadowBlur = 0;
  private matrix: Matrix = [1, 0, 0, 1, 0, 0];
  private clips: Path[] = [];
  private path: Polygon[] = [];
  private readonly saved: Array<{ alpha: number; operation: GlobalCompositeOperation; matrix: Matrix; clips: Path[] }> = [];
  private readonly shown: Shown[];

  constructor(private readonly points: Array<[number, number]>) {
    this.shown = points.map(() => ({ leaving: 0, arriving: 0, other: 0 }));
  }

  /** What shows at each point. */
  read(): Shown[] {
    return this.shown;
  }

  save(): void {
    this.saved.push({
      alpha: this.globalAlpha,
      operation: this.globalCompositeOperation,
      matrix: [...this.matrix],
      clips: [...this.clips],
    });
  }

  restore(): void {
    const last = this.saved.pop();
    if (last) {
      this.globalAlpha = last.alpha;
      this.globalCompositeOperation = last.operation;
      this.matrix = last.matrix;
      this.clips = last.clips;
    }
  }

  translate(x: number, y: number): void {
    this.multiply([1, 0, 0, 1, x, y]);
  }

  rotate(angle: number): void {
    this.multiply([Math.cos(angle), Math.sin(angle), -Math.sin(angle), Math.cos(angle), 0, 0]);
  }

  scale(x: number, y: number): void {
    this.multiply([x, 0, 0, y, 0, 0]);
  }

  beginPath(): void {
    this.path = [];
  }

  moveTo(x: number, y: number): void {
    this.path.push([this.toTile(x, y)]);
  }

  lineTo(x: number, y: number): void {
    const last = this.path.at(-1);
    if (last) {
      last.push(this.toTile(x, y));
    } else {
      this.moveTo(x, y);
    }
  }

  quadraticCurveTo(bendX: number, bendY: number, x: number, y: number): void {
    // The paths tested are not turned: the last point is where the pen is.
    const [startX, startY] = this.path.at(-1)?.at(-1) ?? [x, y];
    for (let index = 1; index <= 16; index += 1) {
      const t = index / 16;
      const at = (start: number, bend: number, end: number) => (1 - t) ** 2 * start + 2 * t * (1 - t) * bend + t * t * end;
      this.lineTo(at(startX, bendX, x), at(startY, bendY, y));
    }
  }

  arc(x: number, y: number, radius: number, from: number, to: number): void {
    for (let index = 0; index <= 64; index += 1) {
      const angle = from + ((to - from) * index) / 64;
      this.lineTo(x + radius * Math.cos(angle), y + radius * Math.sin(angle));
    }
  }

  rect(x: number, y: number, width: number, height: number): void {
    this.path.push([
      this.toTile(x, y),
      this.toTile(x + width, y),
      this.toTile(x + width, y + height),
      this.toTile(x, y + height),
    ]);
  }

  closePath(): void {}

  clip(): void {
    this.clips = [...this.clips, { polygons: this.path, isEvenOdd: false }];
  }

  fill(rule?: CanvasFillRule | Path2D): void {
    this.lay("other", { polygons: this.path, isEvenOdd: rule === "evenodd" });
  }

  stroke(): void {}

  fillRect(x: number, y: number, width: number, height: number): void {
    const fill = this.fillStyle;
    this.layRect("other", x, y, width, height, (point) => (fill instanceof PointGradient ? fill.alphaAt(point) : 1));
  }

  drawImage(image: CanvasImageSource, ...numbers: number[]): void {
    const [x = 0, y = 0, width = 0, height = 0] = numbers.length === 8 ? numbers.slice(4) : numbers;
    this.layRect((image as unknown as { name: "leaving" | "arriving" }).name, x, y, width, height);
  }

  createLinearGradient(startX: number, startY: number, endX: number, endY: number): CanvasGradient {
    const [wayX, wayY] = [endX - startX, endY - startY];
    const length = wayX * wayX + wayY * wayY || 1;
    return new PointGradient(([x, y]) => ((x - startX) * wayX + (y - startY) * wayY) / length);
  }

  createRadialGradient(x: number, y: number, _from: number, _x: number, _y: number, radius: number): CanvasGradient {
    return new PointGradient((point) => Math.hypot(point[0] - x, point[1] - y) / radius);
  }

  private layRect(
    what: keyof Shown,
    x: number,
    y: number,
    width: number,
    height: number,
    opacityAt: (point: [number, number]) => number = () => 1,
  ): void {
    const corners: Polygon = [
      this.toTile(x, y),
      this.toTile(x + width, y),
      this.toTile(x + width, y + height),
      this.toTile(x, y + height),
    ];
    this.lay(what, { polygons: [corners], isEvenOdd: false }, opacityAt);
  }

  private lay(what: keyof Shown, shape: Path, opacityAt: (point: [number, number]) => number = () => 1): void {
    this.points.forEach((point, index) => {
      const shown = this.shown[index];
      if (!shown || ![shape, ...this.clips].every((path) => isInside(path, point))) {
        return;
      }
      const alpha = this.globalAlpha * opacityAt(point);
      for (const key of ["leaving", "arriving", "other"] as const) {
        shown[key] = shown[key] * (1 - alpha) + (key === what ? alpha : 0);
      }
    });
  }

  private multiply([a, b, c, d, e, f]: Matrix): void {
    const [A, B, C, D, E, F] = this.matrix;
    this.matrix = [A * a + C * b, B * a + D * b, A * c + C * d, B * c + D * d, A * e + C * f + E, B * e + D * f + F];
  }

  private toTile(x: number, y: number): [number, number] {
    const [a, b, c, d, e, f] = this.matrix;
    return [a * x + c * y + e, b * x + d * y + f];
  }
}

function isInside({ polygons, isEvenOdd }: Path, [x, y]: [number, number]): boolean {
  let winding = 0;
  let crossings = 0;
  for (const polygon of polygons) {
    polygon.forEach(([startX, startY], index) => {
      const [endX, endY] = polygon[(index + 1) % polygon.length] ?? [startX, startY];
      if (startY <= y !== endY <= y && x < startX + ((y - startY) / (endY - startY)) * (endX - startX)) {
        crossings += 1;
        winding += endY > startY ? 1 : -1;
      }
    });
  }
  return isEvenOdd ? crossings % 2 === 1 : winding !== 0;
}
