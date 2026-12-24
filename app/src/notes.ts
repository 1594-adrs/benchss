import { type MatchEvent, writeMoves } from "./api";
import { make } from "./dom";
import { duration } from "./players";

/** The depth and score of an engine's `info` line, in pawns; empty for any other text. */
export function engineScore(text: string): string {
  const found = /^info .*?\bdepth (\d+).*? score (cp|mate) (-?\d+)/.exec(text);
  if (!found) return "";
  const [, depth, unit, value] = found;
  const amount = Number(value);
  const score = unit === "cp" ? `score ${amount > 0 ? "+" : ""}${(amount / 100).toFixed(2)}`
    : amount < 0 ? `mated in ${-amount}` : `mate in ${amount}`;
  return `Depth ${depth}, ${score}`;
}

function argument(args: string): string {
  try {
    const values: unknown = JSON.parse(args);
    return values && typeof values === "object" ? Object.values(values).join(" ") : "";
  } catch {
    return args;
  }
}

function called(name: string, given: string): string {
  switch (name) {
    case "board": return "Looked at the board";
    case "legal_moves": return given ? `Listed the legal moves from ${given}` : "Listed the legal moves";
    case "simulate": return `Tried ${given}`;
    case "move": return `Tried to play ${given}`;
    default: return `Called ${name} ${given}`;
  }
}

/** Something a player said or did before moving; `null` if the move itself already tells it. */
export function note(event: MatchEvent, variant: string, fen: string): HTMLElement | null {
  if ("Said" in event) {
    const text = event.Said.text.trim();
    return text ? make("p", "said", engineScore(text) || text) : null;
  }
  if ("Paused" in event) return make("p", "paused", `Paused: ${event.Paused.error}`);
  if ("Retrying" in event) {
    const { error, ms } = event.Retrying;
    return make("p", "retrying", `Request failed (${error}). Next try after ${duration(ms)}.`);
  }
  if ("Resumed" in event) {
    const { white, black } = event.Resumed;
    return make("p", "resumed", `Resumed with ${white} as White and ${black} as Black`);
  }
  if (!("ToolCalled" in event)) return null;
  const { name, args, result } = event.ToolCalled;
  const failed = result.startsWith("error:");
  if (name === "move" && !failed) return null;
  const given = argument(args);
  const call = make("details", failed ? "call failed" : "call");
  const summary = make("summary", "", called(name, given));
  if (failed) summary.append(make("span", "", result.slice(6)));
  call.append(summary, make("pre", "", result));
  if (name === "simulate" && !failed) {
    void writeMoves(variant, fen, given.trim().split(/\s+/)).then((moves) => {
      summary.textContent = called(name, moves.map(({ san }) => san).join(" "));
    }, () => {});
  }
  return call;
}

/** The notes of a finished turn, led by the last thing the player said. */
export function notes(events: MatchEvent[], variant: string, fen: string): HTMLElement[] {
  const all = events.flatMap((event) => note(event, variant, fen) ?? []);
  const last = all.findLast((element) => element.className === "said");
  if (!last || all[0] === last) return all;
  last.classList.add("lead");
  return [last, make("h3", "", "Before that"), ...all.filter((element) => element !== last)];
}
