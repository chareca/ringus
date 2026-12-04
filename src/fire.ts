export const SIZE = 56;
const HOLE = 18;
const BAND = 2.6;
const [CENTER_X, CENTER_Y] = [SIZE / 2, SIZE / 2 + 3]; // More space above, because flames rise.

const rgba = (hex: number) => ((255 << 24) | ((hex & 255) << 16) | (hex & 0xff00) | (hex >> 16)) >>> 0;
const UNLIT = rgba(0x2b1813);
const COLORS = new Uint32Array(256).map((_, heat) =>
  heat > 212 ? rgba(0xfff1c9) : heat > 165 ? rgba(0xffc65c) : heat > 112 ? rgba(0xf5803e) : heat > 62 ? rgba(0xd6452b) : heat > 24 ? rgba(0x7e1f18) : 0);

/** The fire as pixels, without a DOM. Each step moves the heat one cell away from the ring and up, and cools it. */
export function createFire() {
  const pixels = new Uint32Array(SIZE * SIZE);
  let heat = new Uint8Array(SIZE * SIZE);
  let next = new Uint8Array(SIZE * SIZE);
  const band: { turn: number; at: number; depth: number; fuel: number; lit: boolean }[] = [];
  const flames: { at: number; from: number[]; cooling: number }[] = [];
  const seed = new Int32Array([1]); // An array, because a large number in a variable can use new memory in each step.
  let time = 0;
  let roused = false;

  for (let y = 1; y < SIZE - 1; y++) {
    for (let x = 1; x < SIZE - 1; x++) {
      const [dx, dy] = [x + 0.5 - CENTER_X, y + 0.5 - CENTER_Y];
      const radius = Math.hypot(dx, dy);
      if (radius < HOLE) continue;
      const at = y * SIZE + x;
      if (radius < HOLE + BAND) {
        const turn = (Math.atan2(dx, -dy) / (2 * Math.PI) + 1) % 1;
        band.push({ at, turn, depth: (radius - HOLE) / BAND, fuel: 0, lit: false });
        continue;
      }
      // The heat comes from the ring and from below.
      const [vx, vy] = [dx / radius, dy / radius - 0.75];
      const length = Math.hypot(vx, vy);
      const [ux, uy] = [vx / length, vy / length];
      const from = [-0.8, 0, 0.8].map((side) => Math.round(y - uy + ux * side) * SIZE + Math.round(x - ux - uy * side));
      flames.push({ at, from, cooling: 48 + 26 * (dy / radius) + 5 * (radius - HOLE - BAND) });
    }
  }

  function step() {
    time++;
    for (const cell of band) {
      cell.fuel += Math.max(-48, Math.min(48, (cell.lit ? 255 : 0) - cell.fuel));
      // Two slow waves go around the ring, so that the flames have tongues.
      const angle = cell.turn * 2 * Math.PI;
      const wave = Math.sin(angle * 9 + time * 0.23) + Math.sin(angle * 14 - time * 0.31);
      next[cell.at] = Math.max(0, cell.fuel - cell.depth * (roused ? 50 - wave * 24 : 105 - wave * 45));
    }
    let random = seed[0]!;
    for (const cell of flames) {
      random ^= random << 13;
      random ^= random >>> 17;
      random ^= random << 5;
      const cooling = (cell.cooling * (random & 255)) / (roused ? 255 : 190);
      next[cell.at] = Math.max(0, heat[cell.from[(random >>> 8) % 3]!]! - cooling);
    }
    seed[0] = random;
    const old = heat;
    heat = next;
    next = old;
    for (const cell of flames) pixels[cell.at] = COLORS[heat[cell.at]!]!;
    for (const cell of band) pixels[cell.at] = COLORS[heat[cell.at]!]! || UNLIT;
  }

  return {
    pixels,
    step,
    /** The part of the ring that burns: 0 to 1, clockwise from the top. */
    light(part: number) {
      for (const cell of band) cell.lit = cell.turn < part;
    },
    /** The flames become higher and brighter. */
    rouse(active: boolean) {
      roused = active;
    },
    /** One still image. The same light always gives the same image. */
    settle() {
      seed[0] = 1;
      time = 0;
      heat.fill(0);
      for (let i = 0; i < 30; i++) step();
    },
  };
}
