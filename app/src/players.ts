import type { Color } from "./api";
import * as board from "./board";
import { byId, make } from "./dom";

interface Side {
  name: string;
  kind?: string;
  /** The pieces it has taken. */
  taken?: string[];
  /** What it spent on its last turn. */
  ms?: number | null;
}

const VALUES: Record<string, number> = { p: 1, n: 3, b: 3, r: 5, q: 9, k: 0 };
const ORDER = "pnbrq";

let sides: Record<Color, Side> = { White: { name: "White" }, Black: { name: "Black" } };
let position = "";
/** The board shows the last position, so the clock of the turn in progress belongs to it. */
let current = true;
let running: Color | null = null;
let limit: number | null = null;
let start = 0;
/** Until then the clock stands still. */
let heldUntil = 0;
/** When the request in progress was sent. */
let asked = 0;

export const other = (color: Color): Color => (color === "White" ? "Black" : "White");

function clock(seconds: number): string {
  const whole = Math.floor(seconds);
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`;
}

export const duration = (ms: number) =>
  ms < 100 ? `${ms} ms` : ms < 9950 ? `${(ms / 1000).toFixed(1)} s` : ms < 60000 ? `${Math.round(ms / 1000)} s` : clock(ms / 1000);

/** How many pawns ahead White is; 0 if the board has pieces of unknown value. */
function lead(fen: string): number {
  let sum = 0;
  for (const symbol of board.readFen(fen).values()) {
    const value = VALUES[symbol.toLowerCase()];
    if (value === undefined) return 0;
    sum += symbol === symbol.toLowerCase() ? -value : value;
  }
  return sum;
}

function takenPieces(color: Color): HTMLElement {
  const holder = make("span", "captured");
  const pieces = [...(sides[color].taken ?? [])]
    .sort((a, b) => ORDER.indexOf(a.toLowerCase()) - ORDER.indexOf(b.toLowerCase()));
  if (pieces.length) {
    holder.setAttribute("role", "img");
    holder.setAttribute("aria-label", `Took ${pieces.map(board.pieceName).join(", ")}`);
  }
  pieces.forEach((symbol, index) => {
    const drawn = board.piece(symbol);
    drawn.classList.toggle("next", pieces[index - 1] !== symbol);
    holder.append(drawn);
  });
  const ahead = lead(position) * (color === "White" ? 1 : -1);
  if (ahead > 0) holder.append(make("b", "", `+${ahead}`));
  return holder;
}

function render() {
  for (const [id, color] of [["far", other(board.orientation())], ["near", board.orientation()]] as const) {
    const { name, kind, ms } = sides[color];
    const thinks = current && running === color;
    const time = make("span", "clock");
    if (thinks) {
      const elapsed = Math.max(0, Math.max(performance.now(), heldUntil) - start) / 1000;
      time.textContent = clock(elapsed);
      if (limit) time.append(make("small", "", ` of ${clock(limit)}`));
      time.classList.add("on");
      time.classList.toggle("late", !!limit && elapsed > limit * 0.8);
    } else if (ms !== undefined && ms !== null) {
      time.textContent = duration(ms);
    }
    byId(id).replaceChildren(
      make("span", "name", name), make("span", "kind", kind === name ? "" : kind), takenPieces(color), time,
    );
  }
}

/** Shows only names, for boards without a match. */
export function showNames(white = "White", black = "Black") {
  position = "";
  sides = { White: { name: white }, Black: { name: black } };
  render();
}

export function showGame(both: Record<Color, Side>, fen: string, isLast: boolean) {
  sides = both;
  position = fen;
  current = isLast;
  render();
}

export function startClock(color: Color, seconds: number | null) {
  running = color;
  limit = seconds;
  start = asked = performance.now();
  heldUntil = 0;
  render();
}

/** The service of the player has answered, so what comes next is another request. */
export function answered() {
  asked = performance.now();
}

/**
 * Stops the clock for a wait that does not count against the player. With `request`, the one that
 * has just failed does not count either. Returns the milliseconds already shown that are taken back.
 */
export function holdClock(ms: number, request: boolean): number {
  const now = performance.now();
  const back = request ? now - asked : 0;
  start += back + ms;
  heldUntil = asked = now + ms;
  return back;
}

export function stopClock() {
  running = null;
  render();
}

/** Puts a side at the bottom of the board. */
export function orient(color: Color) {
  board.orient(color);
  render();
}

setInterval(() => running && render(), 500);
for (const button of document.querySelectorAll("[data-flip]")) {
  button.addEventListener("click", () => orient(other(board.orientation())));
}
