import type { Color, MatchEvent, SeatConfig } from "./api";
import { piece, readFen } from "./board";
import { make } from "./dom";

const LONG_TEXT = 280;
/** What fits in a cell without cutting it. */
const SHORT_TEXT = 60;

interface Turn {
  ply: number;
  entry: HTMLElement;
  cell: HTMLElement;
  move: HTMLElement;
  time: HTMLElement;
  log: HTMLDetailsElement;
  gist: string;
  calls: number;
  previews: number;
  budget?: { used: HTMLElement; bar?: Animation; elements: HTMLElement[] };
}

interface Options {
  /** Makes the moves buttons. */
  pick?: (step: number) => void;
  /** The seat of a player, to show how much of its turn it has used. */
  seat?: (color: Color) => SeatConfig | undefined;
}

export interface Sheet {
  /** Replaces the sheet with these events and shows its end. */
  fill(events: MatchEvent[]): void;
  /** Adds an event and keeps the end in view if it was. */
  record(event: MatchEvent): void;
  /** Marks a move, counted from 1, and brings it into view; 0 is the start position. */
  mark(step: number): void;
}

/** A score sheet with one entry per half-move, White and Black side by side. */
export function makeSheet(root: HTMLElement, { pick, seat }: Options = {}): Sheet {
  let turn: Turn | null = null;
  let played: Turn[] = [];
  let marked: Turn | undefined;
  let position = new Map<string, string>();
  let following = true;
  let live = true;

  root.addEventListener("scroll", () => {
    following = root.scrollHeight - root.scrollTop - root.clientHeight < 40;
  });

  function begin(color: Color, ply: number) {
    // A retried or resumed turn goes on in its entry, so each half-move has one number.
    if (turn?.ply !== ply) {
      const entry = make("li", `turn ${color.toLowerCase()}`);
      if (color === "White" || ply === 0) {
        entry.append(make("span", "number", String(Math.floor((ply + 1) / 2) + 1)));
      }
      const cell = make("div", "cell");
      const move = make("span", "move");
      const time = make("span", "time");
      const head = make("div", "head");
      head.append(make("span", "color", color), move, time);
      const log = make("details", "log");
      log.append(make("summary"));
      log.hidden = true;
      cell.append(head, log);
      entry.append(cell);
      root.append(entry);
      turn = { ply, entry, cell, move, time, log, gist: "", calls: 0, previews: 0 };
    }
    turn.entry.classList.add("open");
    turn.move.textContent = "Thinking";
    turn.log.open = true;
    turn.calls = 0;
    turn.previews = 0;
    if (live) showBudget(turn, color);
  }

  function showBudget(current: Turn, color: Color) {
    dropBudget(current);
    const config = seat?.(color);
    if (!config) return;
    const used = make("p", "used");
    const elements = [used];
    const seconds = config.limits.turn_seconds;
    let bar: Animation | undefined;
    if (seconds) {
      const track = make("div", "spent");
      const fill = make("i");
      track.append(fill);
      elements.push(track);
      const steps = matchMedia("(prefers-reduced-motion: reduce)").matches ? "steps(10)" : "linear";
      bar = fill.animate({ transform: ["scaleX(0)", "scaleX(1)"] }, { duration: seconds * 1000, easing: steps, fill: "both" });
    }
    current.budget = { used, bar, elements };
    current.cell.querySelector(".head")?.after(...elements);
    countCalls(current, color);
  }

  function countCalls(current: Turn, color: Color) {
    const config = seat?.(color);
    if (!current.budget || !config || !["llm", "claude_code"].includes(config.player.kind)) return;
    const { tool_calls, simulations } = config.limits;
    current.budget.used.textContent =
      `${current.calls} of ${tool_calls} calls, ${current.previews} of ${simulations} previews`;
  }

  function dropBudget({ budget }: Turn) {
    budget?.bar?.cancel();
    budget?.elements.forEach((element) => element.remove());
  }

  function close(done: Turn) {
    done.entry.classList.remove("open");
    dropBudget(done);
    const { log, gist } = done;
    const calls = log.querySelectorAll(".call").length;
    const plain = !calls && log.childElementCount === 2 && gist.length <= SHORT_TEXT && !engineScore(gist);
    log.classList.toggle("plain", plain);
    log.open = plain;
    log.querySelector("summary")?.replaceChildren(
      ...(gist ? [make("span", "gist", engineScore(gist) || gist.slice(0, LONG_TEXT))] : []),
      ...(calls ? [make("span", "count", calls === 1 ? "1 call" : `${calls} calls`)] : []),
    );
  }

  function finish(done: Turn, mv: string, ms: number | null) {
    close(done);
    done.time.textContent = ms === null ? "" : `${(ms / 1000).toFixed(1)} s`;
    const step = played.push(done);
    const moved = position.get(mv.slice(0, 2));
    const holder = pick ? make("button") : done.move;
    holder.replaceChildren(...(moved ? [piece(moved)] : []), mv);
    if (!pick) return;
    (holder as HTMLButtonElement).type = "button";
    holder.addEventListener("click", () => pick(step));
    done.move.replaceChildren(holder);
  }

  function note(text: string, kind = "note") {
    if (turn?.entry.classList.contains("open")) turn.cell.append(make("p", kind, text));
    else root.append(make("li", kind, text));
  }

  function tell(current: Turn, element: HTMLElement) {
    current.log.hidden = false;
    current.log.append(element);
  }

  function add(event: MatchEvent) {
    if ("Started" in event) {
      position = readFen(event.Started.start_fen);
    } else if ("TurnStarted" in event) {
      begin(event.TurnStarted.color, event.TurnStarted.ply);
    } else if ("Moved" in event && turn) {
      finish(turn, event.Moved.mv, event.Moved.ms ?? null);
      position = readFen(event.Moved.fen);
    } else if ("ToolCalled" in event && turn) {
      const { color, name, args, result } = event.ToolCalled;
      tell(turn, call(name, argument(args), result));
      turn.calls += 1;
      if (name === "simulate" && !/^error: (simulate needs|no simulations)/.test(result)) turn.previews += 1;
      countCalls(turn, color);
    } else if ("Said" in event && turn) {
      turn.gist ||= event.Said.text;
      tell(turn, said(event.Said.text));
    } else if ("Paused" in event && turn) {
      turn.move.textContent = "Paused";
      turn.budget?.bar?.pause();
      note(`Paused: ${event.Paused.error}`, "note failed");
    } else if ("Resumed" in event) {
      note(`Resumed with ${event.Resumed.white} as White and ${event.Resumed.black} as Black`);
    } else if ("Ended" in event && turn?.entry.classList.contains("open")) {
      close(turn);
      turn.move.textContent = "No move";
    }
  }

  return {
    fill(events) {
      root.replaceChildren();
      turn = null;
      played = [];
      marked = undefined;
      live = false;
      events.forEach(add);
      live = true;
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
      const bottom = top + Math.min(marked.entry.offsetHeight, root.clientHeight);
      if (top < root.scrollTop) root.scrollTop = top;
      else if (bottom > root.scrollTop + root.clientHeight) root.scrollTop = bottom - root.clientHeight;
    },
  };
}

/** The depth and score of an engine's `info` line, in pawns; empty for any other text. */
function engineScore(text: string): string {
  const found = /^info .*?\bdepth (\d+).*? score (cp|mate) (-?\d+)/.exec(text);
  if (!found) return "";
  const [, depth, unit, value] = found;
  const score = unit === "cp" ? `score ${(Number(value) / 100).toFixed(2)}`
    : Number(value) < 0 ? `mated in ${-Number(value)}` : `mate in ${value}`;
  return `depth ${depth}, ${score}`;
}

function call(name: string, given: string, result: string): HTMLElement {
  const kind = result.startsWith("error:") ? "call failed" : "call";
  const label = [make("b", "", name), ` ${given}`];
  if (result.length <= LONG_TEXT && !result.includes("\n")) {
    const line = make("p", kind);
    line.append(...label, make("span", "answer", result));
    return line;
  }
  const long = make("details", kind);
  const summary = make("summary");
  summary.append(...label);
  long.append(summary, make("pre", "", result));
  return long;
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
