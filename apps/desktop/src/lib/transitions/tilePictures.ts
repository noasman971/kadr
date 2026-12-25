// The two pictures the transition tiles of both apps move, with the blurred,
// pixelated and mirrored copies their drawings read (`transitionDrawing.ts`):
// made once for all the tiles, so that moving them costs only a few copies.

import type { RgbaPicture } from "../api/binaryMessages";
import { BLUR_RADII, PIXELATED_SIDES, type TilePicture } from "./transitionDrawing";

/** What stands for a picture not made yet, or a side where there is none. */
export type PlainPicture = readonly [top: string, bottom: string];

/** Two calm gradients, until the real pictures arrive. */
export const WAITING_LEAVING: PlainPicture = ["#5b6b84", "#2b3444"];
export const WAITING_ARRIVING: PlainPicture = ["#c3a78c", "#6d5548"];
/** What is beside a free edge: nothing. Dark, but not the black of a picture that is missing. */
export const NO_PICTURE: PlainPicture = ["#34343a", "#202024"];

type PictureCanvas = HTMLCanvasElement;

function newCanvas(side: number): { canvas: PictureCanvas; context: CanvasRenderingContext2D } {
  const canvas = document.createElement("canvas");
  canvas.width = side;
  canvas.height = side;
  const context = canvas.getContext("2d");
  if (!context) {
    throw new Error("this web view has no 2D canvas");
  }
  return { canvas, context };
}

/** `picture` cropped around its middle into a square of `side` pixels, with its copies. */
export function tilePictureOf(picture: ImageBitmap | HTMLCanvasElement, side: number): TilePicture {
  const { canvas, context } = newCanvas(side);
  const cropped = Math.min(picture.width, picture.height);
  context.imageSmoothingQuality = "high";
  context.drawImage(picture, (picture.width - cropped) / 2, (picture.height - cropped) / 2, cropped, cropped, 0, 0, side, side);
  return withCopies(canvas, side);
}

/** A gradient of two colours as a tile picture. */
export function plainTilePicture([top, bottom]: PlainPicture, side: number): TilePicture {
  const { canvas, context } = newCanvas(side);
  const gradient = context.createLinearGradient(0, 0, side * 0.4, side);
  gradient.addColorStop(0, top);
  gradient.addColorStop(1, bottom);
  context.fillStyle = gradient;
  context.fillRect(0, 0, side, side);
  return withCopies(canvas, side);
}

/** A picture answered by the back end as a tile picture: its largest centred square. */
export function tilePictureOfPixels(picture: RgbaPicture, side: number): TilePicture {
  const canvas = document.createElement("canvas");
  canvas.width = picture.width;
  canvas.height = picture.height;
  canvas.getContext("2d")?.putImageData(new ImageData(picture.pixels, picture.width, picture.height), 0, 0);
  return tilePictureOf(canvas, side);
}

/** A plain landscape in four flat colours: what the computer's tiles move before there is a cut. */
export interface ExampleScene {
  sky: string;
  sun: string;
  far: string;
  near: string;
  /** Where the sun is, in tile sides. */
  sunAt: readonly [x: number, y: number];
}

/** Two calm scenes, told apart at a glance: a cool one, then a warm one. */
export const EXAMPLE_LEAVING: ExampleScene = {
  sky: "#5d7390",
  sun: "#cfd8e3",
  far: "#41546d",
  near: "#2f3e52",
  sunAt: [0.3, 0.3],
};
export const EXAMPLE_ARRIVING: ExampleScene = {
  sky: "#c79f7f",
  sun: "#f3e2cc",
  far: "#96705a",
  near: "#6b4d40",
  sunAt: [0.7, 0.36],
};

/** `scene` as a tile picture. */
export function exampleTilePicture(scene: ExampleScene, side: number): TilePicture {
  const { canvas, context } = newCanvas(side);
  const disc = (color: string, x: number, y: number, radius: number): void => {
    context.fillStyle = color;
    context.beginPath();
    context.arc(x * side, y * side, radius * side, 0, 2 * Math.PI);
    context.fill();
  };
  context.fillStyle = scene.sky;
  context.fillRect(0, 0, side, side);
  disc(scene.sun, ...scene.sunAt, 0.11);
  // Two hills: the tops of large circles.
  disc(scene.far, 1 - scene.sunAt[0], 1.32, 0.72);
  disc(scene.near, scene.sunAt[0], 1.55, 0.8);
  return withCopies(canvas, side);
}

function withCopies(sharp: PictureCanvas, side: number): TilePicture {
  const wide = mirroredAround(sharp, side);
  return {
    sharp,
    wide,
    side,
    blurred: BLUR_RADII.map((radius) => blurredCopy(wide, side, radius)),
    pixelated: PIXELATED_SIDES.map((squares) => pixelatedCopy(sharp, side, squares)),
    red: tinted(sharp, side, "#ff0000"),
    cyan: tinted(sharp, side, "#00ffff"),
  };
}

/** The picture in the middle of its eight mirror images. */
function mirroredAround(sharp: PictureCanvas, side: number): PictureCanvas {
  const { canvas, context } = newCanvas(3 * side);
  for (let row = 0; row < 3; row += 1) {
    for (let column = 0; column < 3; column += 1) {
      const [flipsX, flipsY] = [column !== 1, row !== 1];
      context.setTransform(
        flipsX ? -1 : 1,
        0,
        0,
        flipsY ? -1 : 1,
        (column + (flipsX ? 1 : 0)) * side,
        (row + (flipsY ? 1 : 0)) * side,
      );
      context.drawImage(sharp, 0, 0);
    }
  }
  return canvas;
}

function blurredCopy(wide: PictureCanvas, side: number, radius: number): PictureCanvas {
  const { canvas, context } = newCanvas(side);
  // A disc of a radius looks like a Gaussian of half of it.
  context.filter = `blur(${(radius * side) / 2}px)`;
  context.drawImage(wide, -side, -side);
  return canvas;
}

function pixelatedCopy(sharp: PictureCanvas, side: number, squares: number): PictureCanvas {
  const small = newCanvas(squares);
  small.context.imageSmoothingQuality = "high";
  small.context.drawImage(sharp, 0, 0, squares, squares);
  const { canvas, context } = newCanvas(side);
  context.imageSmoothingEnabled = false;
  context.drawImage(small.canvas, 0, 0, side, side);
  return canvas;
}

function tinted(sharp: PictureCanvas, side: number, color: string): PictureCanvas {
  const { canvas, context } = newCanvas(side);
  context.drawImage(sharp, 0, 0);
  context.globalCompositeOperation = "multiply";
  context.fillStyle = color;
  context.fillRect(0, 0, side, side);
  return canvas;
}
