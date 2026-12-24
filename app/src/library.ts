import { invoke } from "@tauri-apps/api/core";
import { type MatchEvent, type MatchResult, openMatch } from "./api";
import * as board from "./board";
import { askFirst } from "./confirm";
import { byId, make } from "./dom";
import * as game from "./game";
import "./library.css";
import { resume } from "./match";
import * as nav from "./nav";
import { orient, showNames } from "./players";
import { describeResult, moves, points } from "./result";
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

const index = byId("library");
const list = byId("saved-matches");
const note = byId("library-note");
const search = byId<HTMLInputElement>("search");
const resumeButton = byId<HTMLButtonElement>("resume");
const deleteButton = byId<HTMLButtonElement>("delete-match");

let leave = () => {};
let resumeShown = () => {};
let deleteShown = () => {};

function playedAt(file: string): string {
  const date = new Date(Number(file.replace(".json", "")));
  return Number.isNaN(date.getTime()) ? "" : date.toLocaleString("en", { dateStyle: "medium", timeStyle: "short" });
}

function row({ file, summary }: Saved): HTMLElement {
  const item = make("li");
  const when = playedAt(file);
  const remove = make("button", "remove-match", "Delete");
  remove.type = "button";
  if (!summary) {
    item.className = "unreadable";
    item.append(make("p", "", `${file} cannot be read`), make("p", "when", when), remove);
    remove.setAttribute("aria-label", `Delete ${file}`);
    remove.addEventListener("click", () => void erase(file, file));
    return item;
  }
  const { white, black, variant, result, plies } = summary;
  const button = make("button");
  button.type = "button";
  button.dataset.file = file;
  button.append(
    make("span", "side-name white", white),
    make("span", "points", points(result).join("–")),
    make("span", "side-name black", black),
    make("span", "outcome", result ? describeResult(result) : "Not finished."),
    make("span", "about", `${variant}, ${moves(plies)}`),
    make("span", "when", when),
  );
  button.addEventListener("click", () => void open(file));
  item.append(button, remove);
  remove.setAttribute("aria-label", `Delete ${white} against ${black}, ${when}`);
  remove.addEventListener("click", () => void erase(file, `${white} against ${black}`));
  return item;
}

/** Hides the matches without every word the user looks for. */
function filter() {
  const words = search.value.toLowerCase().split(/\s+/).filter(Boolean);
  const rows = [...list.children] as HTMLElement[];
  for (const item of rows) {
    const text = [...item.querySelectorAll("span, p")].map((part) => part.textContent).join(" ").toLowerCase();
    item.hidden = !words.every((word) => text.includes(word));
  }
  if (!rows.length) note.textContent = "Matches appear here from their first move.";
  else note.textContent = rows.every((item) => item.hidden) ? "No match has all of those words." : "";
}

async function erase(file: string, match: string) {
  if (!(await askFirst(`Delete ${match}, ${playedAt(file)}? This cannot be undone.`, "Delete match"))) return;
  try {
    await invoke("delete_match", { file });
    await load();
    search.focus();
  } catch (reason) {
    note.textContent = String(reason);
    game.fail(String(reason));
  }
}

function showList() {
  game.close();
  showPieces([]);
  board.show(START);
  showNames();
}

async function load() {
  showList();
  try {
    const saved = await invoke<Saved[]>("list_matches");
    list.replaceChildren(...saved.map(row));
    filter();
  } catch (reason) {
    note.textContent = `The saved matches cannot be listed: ${reason}`;
  }
}

async function open(file: string) {
  note.textContent = "";
  try {
    const { events, seats } = await openMatch(file);
    if (!index.offsetParent) return;
    view(events, playedAt(file), () => {
      showList();
      list.querySelector<HTMLElement>(`[data-file="${file}"]`)?.focus();
    });
    resumeButton.hidden = events.some((event) => "Ended" in event && event.Ended.result !== "Stopped");
    resumeShown = () => resume({ file, events, seats });
    deleteButton.hidden = false;
    deleteShown = () => void erase(file, "this match");
  } catch (reason) {
    note.textContent = String(reason);
  }
}

function view(events: MatchEvent[], when: string, back: () => void) {
  leave = back;
  resumeButton.hidden = true;
  deleteButton.hidden = true;
  orient("White");
  game.show();
  game.fill(events);
  const names = { White: "White", Black: "Black" };
  let result: MatchResult | null = null;
  for (const event of events) {
    if ("Started" in event) Object.assign(names, { White: event.Started.white, Black: event.Started.black });
    if ("Resumed" in event) Object.assign(names, { White: event.Resumed.white, Black: event.Resumed.black });
    if ("Ended" in event) result = event.Ended.result;
  }
  const [white] = points(result);
  const verb = white === "1" ? "beat" : white === "0" ? "lost to" : white ? "drew with" : "against";
  game.say(
    `${names.White} ${verb} ${names.Black}`,
    [result ? describeResult(result) : "Not finished.", `${moves(game.count())}.`, when].join(" ").trim(),
  );
  scrollTo(0, 0);
  byId("status").focus({ preventScroll: true });
}

/** Shows a match in this section, read-only; `back` runs when the user leaves it with Back. */
export function showRecord(events: MatchEvent[], back: () => void): void {
  nav.open("library");
  view(events, "", back);
}

export function initLibrary() {
  byId("leave").addEventListener("click", () => leave());
  resumeButton.addEventListener("click", () => resumeShown());
  deleteButton.addEventListener("click", () => deleteShown());
  search.addEventListener("input", filter);
  nav.register("library", () => void load());
}
