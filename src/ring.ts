import { h } from "./dom";
import { createFire, SIZE } from "./fire";

const FRAME = 84; // ms: 12 frames each second

const fire = createFire();
const canvas = h("canvas", { width: SIZE, height: SIZE, "aria-hidden": "true" });
const pen = canvas.getContext("2d")!;
const image = new ImageData(new Uint8ClampedArray(fire.pixels.buffer), SIZE, SIZE);
const reduced = matchMedia("(prefers-reduced-motion: reduce)");
let copyPen: CanvasRenderingContext2D | undefined;
let moving = localStorage.getItem("fire") !== "paused";
let timer = 0;

function stop() {
  clearInterval(timer);
  timer = 0;
}

function frame() {
  if (!canvas.isConnected) return stop();
  fire.step();
  paint();
}

function paint() {
  pen.putImageData(image, 0, 0);
  if (copyPen?.canvas.isConnected) copyPen.putImageData(image, 0, 0);
}

function play() {
  stop();
  if (document.hidden) return;
  if (!moving || reduced.matches) {
    fire.settle();
    paint();
  } else timer = setInterval(frame, FRAME) as unknown as number;
}
document.addEventListener("visibilitychange", play);
reduced.addEventListener("change", play);

/** The only ring of the window. Each screen puts it in its own place, then calls light(). */
export const ring = {
  el: h("div", { className: "ring" }, canvas),
  light(part = 1) {
    fire.light(part);
    if (!timer) play();
  },
  /** A second view of the same fire. It costs nothing when it is not in the page. */
  copy() {
    const second = h("canvas", { width: SIZE, height: SIZE, "aria-hidden": "true" });
    copyPen = second.getContext("2d")!;
    return h("div", { className: "ring" }, second);
  },
  /** The setting "Fire animation". */
  moves: () => moving,
  move(active: boolean) {
    moving = active;
    localStorage.setItem("fire", active ? "" : "paused");
    play();
  },
  rouse(active: boolean) {
    fire.rouse(active);
    if (!timer) play();
  },
};
