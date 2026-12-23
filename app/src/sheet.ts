import type { MatchEvent } from "./api";
import { make, byId } from "./dom";

const LONG_TEXT = 280;
const root = byId("sheet");
let turn: { entry: HTMLElement; move: HTMLElement; time: HTMLElement } | null = null;

export function clear() {
  root.replaceChildren();
  turn = null;
}

export function record(event: MatchEvent, seconds: number) {
  const atEnd = root.scrollHeight - root.scrollTop - root.clientHeight < 40;
  if ("TurnStarted" in event) {
    const { color, ply } = event.TurnStarted;
    const entry = make("li", `turn ${color.toLowerCase()} open`);
    const number = color === "White" || ply === 0 ? `${Math.floor((ply + 1) / 2) + 1}` : "";
    const move = make("span", "move", "Thinking");
    const time = make("span", "time");
    const head = make("div", "head");
    head.append(make("span", "number", number), make("span", "color", color), move, time);
    entry.append(head);
    root.append(entry);
    turn = { entry, move, time };
  } else if ("Moved" in event && turn) {
    turn.entry.classList.remove("open");
    turn.move.textContent = event.Moved.mv;
    turn.time.textContent = `${seconds.toFixed(1)} s`;
  } else if ("ToolCalled" in event && turn) {
    const { name, args, result } = event.ToolCalled;
    const call = make("details", result.startsWith("error:") ? "call failed" : "call");
    call.append(make("summary", "", `${name} ${argument(args)}`.trim()), make("pre", "", result));
    turn.entry.append(call);
  } else if ("Said" in event && turn) {
    turn.entry.append(said(event.Said.text));
  } else if ("Ended" in event && turn?.entry.classList.contains("open")) {
    turn.entry.classList.remove("open");
    turn.move.textContent = "No move";
  }
  if (atEnd) root.scrollTop = root.scrollHeight;
}

function said(text: string): HTMLElement {
  if (text.length <= LONG_TEXT) return make("p", "said", text);
  const long = make("details", "said");
  long.append(make("summary", "", `${text.slice(0, 160).trimEnd()}…`), make("p", "", text));
  return long;
}

function argument(args: string): string {
  try {
    const values: unknown = JSON.parse(args);
    return values && typeof values === "object" ? Object.values(values).join(" ") : "";
  } catch {
    return args;
  }
}
