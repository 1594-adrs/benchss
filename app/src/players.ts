import type { Color } from "./api";
import * as board from "./board";
import { byId, make } from "./dom";

let names: Record<Color, string> = { White: "White", Black: "Black" };
let running: Color | null = null;
let limit: number | null = null;
let start = 0;

export const other = (color: Color): Color => (color === "White" ? "Black" : "White");

/** Seconds since the clock started. */
export const elapsed = () => (performance.now() - start) / 1000;

function clock(seconds: number): string {
  const whole = Math.floor(seconds);
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`;
}

function render() {
  for (const [id, color] of [["far", other(board.orientation())], ["near", board.orientation()]] as const) {
    const strip = byId(id);
    const thinking = running === color;
    strip.className = `player ${color.toLowerCase()}${thinking ? " running" : ""}`;
    const time = make("span", "clock");
    if (thinking) {
      time.textContent = clock(elapsed());
      if (limit) time.append(make("small", "", ` of ${clock(limit)}`));
      time.classList.toggle("late", !!limit && elapsed() > limit * 0.8);
    }
    const side = make("span", "side-piece");
    side.append(board.piece(color === "White" ? "K" : "k"));
    strip.replaceChildren(side, make("span", "name", names[color]), time);
  }
}

export function showNames(white = "White", black = "Black") {
  names = { White: white, Black: black };
  render();
}

export function startClock(color: Color, seconds: number | null) {
  running = color;
  limit = seconds;
  start = performance.now();
  render();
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
byId("flip").addEventListener("click", () => orient(other(board.orientation())));
