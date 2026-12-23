import type { MatchEvent } from "./api";
import { make } from "./dom";

const LONG_TEXT = 280;

interface Turn {
  ply: number;
  entry: HTMLElement;
  move: HTMLElement;
  time: HTMLElement;
}

export interface Sheet {
  /** Replaces the sheet with these events and shows its end. */
  fill(events: MatchEvent[]): void;
  /** Adds an event and keeps the end in view if it was. */
  record(event: MatchEvent): void;
  /** Marks a move, counted from 1, and brings it into view; 0 is the start position. */
  mark(step: number): void;
}

/** A score sheet with one entry per half-move; `pick` makes the moves buttons. */
export function makeSheet(root: HTMLElement, pick?: (step: number) => void): Sheet {
  let turn: Turn | null = null;
  let played: Turn[] = [];
  let marked: Turn | undefined;
  let following = true;

  root.addEventListener("scroll", () => {
    following = root.scrollHeight - root.scrollTop - root.clientHeight < 40;
  });

  function begin(color: string, ply: number) {
    // A retried or resumed turn goes on in its entry, so each half-move has one number.
    if (turn?.ply === ply) {
      turn.entry.classList.add("open");
      turn.move.textContent = "Thinking";
      return;
    }
    const entry = make("li", `turn ${color.toLowerCase()} open`);
    const number = color === "White" || ply === 0 ? `${Math.floor((ply + 1) / 2) + 1}` : "";
    const move = make("span", "move", "Thinking");
    const time = make("span", "time");
    const head = make("div", "head");
    head.append(make("span", "number", number), make("span", "color", color), move, time);
    entry.append(head);
    root.append(entry);
    turn = { ply, entry, move, time };
  }

  function finish(done: Turn, mv: string, ms: number | null) {
    done.entry.classList.remove("open");
    done.time.textContent = ms === null ? "" : `${(ms / 1000).toFixed(1)} s`;
    done.move.textContent = mv;
    const step = played.push(done);
    if (!pick) return;
    const button = make("button", "", mv);
    button.type = "button";
    button.addEventListener("click", () => pick(step));
    done.move.replaceChildren(button);
  }

  function note(text: string, kind = "note") {
    if (turn?.entry.classList.contains("open")) turn.entry.append(make("p", kind, text));
    else root.append(make("li", kind, text));
  }

  function add(event: MatchEvent) {
    if ("TurnStarted" in event) {
      begin(event.TurnStarted.color, event.TurnStarted.ply);
    } else if ("Moved" in event && turn) {
      finish(turn, event.Moved.mv, event.Moved.ms ?? null);
    } else if ("ToolCalled" in event && turn) {
      const { name, args, result } = event.ToolCalled;
      const call = make("details", result.startsWith("error:") ? "call failed" : "call");
      call.append(make("summary", "", `${name} ${argument(args)}`.trim()), make("pre", "", result));
      turn.entry.append(call);
    } else if ("Said" in event && turn) {
      turn.entry.append(said(event.Said.text));
    } else if ("Paused" in event && turn) {
      turn.move.textContent = "Paused";
      note(`Paused: ${event.Paused.error}`, "note failed");
    } else if ("Resumed" in event) {
      note(`Resumed with ${event.Resumed.white} as White and ${event.Resumed.black} as Black`);
    } else if ("Ended" in event && turn?.entry.classList.contains("open")) {
      turn.entry.classList.remove("open");
      turn.move.textContent = "No move";
    }
  }

  return {
    fill(events) {
      root.replaceChildren();
      turn = null;
      played = [];
      marked = undefined;
      events.forEach(add);
      following = true;
      root.scrollTop = root.scrollHeight;
    },
    record(event) {
      add(event);
      if (following) root.scrollTop = root.scrollHeight;
    },
    mark(step) {
      marked?.entry.removeAttribute("aria-current");
      marked = played[step - 1];
      if (!marked) {
        root.scrollTop = 0;
        return;
      }
      marked.entry.setAttribute("aria-current", "true");
      // Not scrollIntoView: it would also scroll the page and hide the board on a narrow window.
      const top = marked.entry.offsetTop;
      const bottom = top + marked.move.offsetHeight + 16;
      if (top < root.scrollTop) root.scrollTop = top;
      else if (bottom > root.scrollTop + root.clientHeight) root.scrollTop = bottom - root.clientHeight;
    },
  };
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
