import { invoke } from "@tauri-apps/api/core";
import type { MatchEvent, MatchResult } from "./api";
import { checkVariant } from "./api";
import * as board from "./board";
import { byId, make } from "./dom";
import "./library.css";
import { resume } from "./match";
import * as nav from "./nav";
import { orient, showNames } from "./players";
import { describeResult } from "./result";
import { makeSheet } from "./sheet";
import { showPieces } from "./variant";

const START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

interface Saved {
  file: string;
  summary: {
    white: string;
    black: string;
    variant: string;
    result: MatchResult | null;
    plies: number;
  } | null;
}

interface Step {
  fen: string;
  mv: string;
  white: string;
  black: string;
}

const index = byId("saved-list");
const list = byId("saved-matches");
const note = byId("library-note");
const review = byId("review");
const title = byId("review-title");
const resumeButton = byId<HTMLButtonElement>("resume");
const sheet = makeSheet(byId("review-sheet"), go);

let steps: Step[] = [];
let step = 0;
let leave = () => {};
let resumeShown = () => {};

function points(result: MatchResult | null): [white: string, black: string] {
  if (!result || result === "Stopped") return ["", ""];
  const winner = "Rules" in result
    ? result.Rules.winner
    : result.Forfeit.loser === "White" ? "Black" : "White";
  if (!winner) return ["½", "½"];
  return winner === "White" ? ["1", "0"] : ["0", "1"];
}

function row({ file, summary }: Saved): HTMLElement {
  const item = make("li");
  const date = new Date(Number(file.replace(".json", "")));
  const when = Number.isNaN(date.getTime())
    ? ""
    : date.toLocaleString("en", { dateStyle: "medium", timeStyle: "short" });
  if (!summary) {
    item.className = "unreadable";
    item.append(make("p", "", `${file} cannot be read`), make("p", "about", when));
    return item;
  }
  const { white, black, variant, result, plies } = summary;
  const [whitePoints, blackPoints] = points(result);
  const moves = Math.ceil(plies / 2);
  const about = [variant, `${moves} ${moves === 1 ? "move" : "moves"}`, when];
  const button = make("button");
  button.type = "button";
  button.dataset.file = file;
  button.append(
    make("span", "side-name white", white),
    make("span", "points", whitePoints),
    make("span", "side-name black", black),
    make("span", "points", blackPoints),
    make("span", "outcome", result ? describeResult(result) : "Not finished."),
    make("span", "about", about.filter(Boolean).join(" · ")),
  );
  button.addEventListener("click", () => void open(file));
  item.append(button);
  return item;
}

function showList() {
  review.hidden = true;
  index.hidden = false;
  showPieces([]);
  board.show(START);
  showNames();
}

async function load() {
  showList();
  try {
    const saved = await invoke<Saved[]>("list_matches");
    list.replaceChildren(...saved.map(row));
    note.textContent = saved.length ? "" : "Matches appear here when they end or are stopped.";
  } catch (reason) {
    note.textContent = `The saved matches cannot be listed: ${reason}`;
  }
}

async function open(file: string) {
  note.textContent = "";
  try {
    const { events } = await invoke<{ events: MatchEvent[] }>("open_match", { file });
    if (!index.offsetParent) return;
    view(events, () => {
      showList();
      list.querySelector<HTMLElement>(`[data-file="${file}"]`)?.focus();
    });
    resumeButton.hidden = !events.some((event) => "Ended" in event && event.Ended.result === "Stopped");
    resumeShown = () => {
      go(steps.length - 1);
      resume({ file, events });
    };
  } catch (reason) {
    note.textContent = String(reason);
  }
}

function readSteps(events: MatchEvent[]): Step[] {
  const found: Step[] = [];
  for (const event of events) {
    const last = found[found.length - 1];
    if ("Started" in event) {
      const { start_fen, white, black } = event.Started;
      found.push({ fen: start_fen, mv: "", white, black });
    } else if ("Moved" in event && last) {
      found.push({ ...last, fen: event.Moved.fen, mv: event.Moved.mv });
    } else if ("Resumed" in event && last) {
      Object.assign(last, event.Resumed);
    }
  }
  return found;
}

function go(wanted: number) {
  step = Math.max(0, Math.min(wanted, steps.length - 1));
  const shown = steps[step];
  if (!shown) return;
  board.show(shown.fen, shown.mv);
  showNames(shown.white, shown.black);
  sheet.mark(step);
}

async function showVariant(events: MatchEvent[]) {
  const shown = steps;
  const start = events.find((event) => "Started" in event) as
    | { Started: { variant_json: string } }
    | undefined;
  if (!start) return;
  const { pieces } = await checkVariant(start.Started.variant_json);
  if (shown !== steps || review.hidden) return;
  showPieces(pieces);
  go(step);
}

function view(events: MatchEvent[], back: () => void) {
  steps = readSteps(events);
  leave = back;
  index.hidden = true;
  review.hidden = false;
  resumeButton.hidden = true;
  const last = steps[steps.length - 1];
  title.textContent = last ? `${last.white} – ${last.black}` : "";
  const ended = events.find((event) => "Ended" in event);
  byId("review-result").textContent = ended && "Ended" in ended
    ? describeResult(ended.Ended.result)
    : "Not finished.";
  sheet.fill(events);
  showPieces([]);
  orient("White");
  go(steps.length - 1);
  void showVariant(events).catch(() => {});
  scrollTo(0, 0);
  title.focus({ preventScroll: true });
}

/** Shows a match in this section, read-only; `back` runs when the user leaves it with Back. */
export function showRecord(events: MatchEvent[], back: () => void): void {
  nav.open("library");
  view(events, back);
}

const KEYS: Record<string, () => number> = {
  ArrowLeft: () => step - 1,
  ArrowUp: () => step - 1,
  ArrowRight: () => step + 1,
  ArrowDown: () => step + 1,
  Home: () => 0,
  End: () => steps.length - 1,
};

export function initLibrary() {
  for (const [id, key] of [
    ["first", "Home"], ["previous", "ArrowLeft"], ["next", "ArrowRight"], ["last", "End"],
  ] as const) {
    byId(id).addEventListener("click", () => go(KEYS[key]?.() ?? step));
  }
  document.addEventListener("keydown", (event) => {
    const wanted = KEYS[event.key];
    if (!wanted || !review.offsetParent || event.defaultPrevented) return;
    if (event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    go(wanted());
  });
  byId("leave").addEventListener("click", () => leave());
  resumeButton.addEventListener("click", () => resumeShown());
  nav.register("library", () => void load());
}
