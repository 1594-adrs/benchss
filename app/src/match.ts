import { Channel, invoke } from "@tauri-apps/api/core";
import {
  type Color, type MatchConfig, type MatchEvent, type MatchResult, type Message, type SeatConfig,
  playMove, resign, startMatch, stopMatch,
} from "./api";
import * as board from "./board";
import { byId, make } from "./dom";
import * as nav from "./nav";
import { orient, showNames, startClock, stopClock } from "./players";
import { describeResult, points } from "./result";
import { initSetup, showSetup } from "./setup";
import { makeSheet } from "./sheet";

const COLORS: Color[] = ["White", "Black"];
const setup = byId("setup");
const match = byId("match");
const status = byId("status");
const why = byId("why");
const score = byId("score");
const saved = byId("saved");
const resignButton = byId<HTMLButtonElement>("resign");
const stopButton = byId<HTMLButtonElement>("stop");
const againButton = byId<HTMLButtonElement>("again");
const retryButton = byId<HTMLButtonElement>("retry");
const sheet = makeSheet(byId("sheet"), { seat: (color) => seats?.[color] });

interface SavedMatch {
  file: string;
  events: MatchEvent[];
}

let seats: Record<Color, SeatConfig> | null = null;
let turn: Color | null = null;
let opening: SavedMatch | null = null;
let resuming: SavedMatch | null = null;

function tell(text: string, detail = "") {
  match.classList.toggle("paused", !!detail);
  status.textContent = text;
  why.textContent = detail;
}

function finish(text: string, result: MatchResult | null = null) {
  turn = null;
  tell(text);
  score.replaceChildren(...points(result).map((side) => make("span", "", side)));
  resignButton.hidden = true;
  stopButton.hidden = true;
  retryButton.hidden = true;
  againButton.hidden = false;
  board.closePromotion();
  board.ask([], () => {});
  stopClock();
  nav.lock(false);
}

function onEvent(event: MatchEvent) {
  if ("Started" in event) {
    showNames(event.Started.white, event.Started.black);
    board.show(event.Started.start_fen);
  } else if ("TurnStarted" in event) {
    turn = event.TurnStarted.color;
    startClock(turn, seats?.[turn].limits.turn_seconds ?? null);
    tell(`${turn} to move`);
    resignButton.disabled = true;
    retryButton.hidden = true;
  } else if ("Paused" in event) {
    stopClock();
    tell(`Paused. ${event.Paused.color} could not play.`, event.Paused.error);
    retryButton.hidden = false;
  } else if ("Resumed" in event) {
    showNames(event.Resumed.white, event.Resumed.black);
  } else if ("Moved" in event) {
    board.show(event.Moved.fen, event.Moved.mv);
  }
  sheet.record(event);
  if ("Ended" in event) finish(describeResult(event.Ended.result), event.Ended.result);
}

function onMessage(message: Message) {
  switch (message.kind) {
    case "event":
      onEvent(message.event);
      break;
    case "your_turn":
      resignButton.disabled = false;
      board.ask(message.legal, (mv) => void playMove(message.color, mv));
      break;
    case "saved":
      saved.textContent = `Saved in ${message.path}`;
      break;
    case "unsaved":
      saved.textContent = message.message;
      break;
    case "failed":
      if (turn) finish(message.message);
      else saved.textContent = message.message;
  }
}

async function start(config: MatchConfig) {
  const early: Message[] = [];
  let ready = false;
  const receive = (message: Message) => void (ready ? onMessage(message) : early.push(message));
  nav.lock(true);
  try {
    if (resuming) {
      const { white, black } = config;
      const messages = new Channel(receive);
      await invoke("resume_match", { file: resuming.file, white, black, messages });
    } else {
      await startMatch(config, receive);
    }
  } catch (reason) {
    nav.lock(false);
    throw reason;
  }
  seats = { White: config.white, Black: config.black };
  const humans = COLORS.filter((color) =>
    (color === "White" ? config.white : config.black).player.kind === "human");
  orient(humans.length === 1 && humans[0] === "Black" ? "Black" : "White");
  saved.textContent = "";
  score.replaceChildren();
  setup.hidden = true;
  match.hidden = false;
  sheet.fill(resuming?.events.filter((event) => !("Ended" in event)) ?? []);
  againButton.hidden = true;
  retryButton.hidden = true;
  stopButton.hidden = false;
  resignButton.hidden = !humans.length;
  ready = true;
  early.forEach(onMessage);
}

function show() {
  resuming = opening;
  opening = null;
  match.hidden = true;
  setup.hidden = false;
  if (!resuming) showNames();
  showSetup(!!resuming);
}

/** Asks who goes on with an unfinished match; the board must already show its last position. */
export function resume(saved: SavedMatch) {
  opening = saved;
  nav.open("play");
}

export function initMatch() {
  stopButton.addEventListener("click", () => void stopMatch());
  retryButton.addEventListener("click", () => void invoke("retry_turn"));
  resignButton.addEventListener("click", () => {
    if (turn) void resign(turn);
  });
  againButton.addEventListener("click", show);
  // Reloading the window would cut the match off. Tauri's browserAcceleratorKeys misses the first page.
  document.addEventListener("keydown", (event) => {
    if (event.key === "F5" || (event.ctrlKey && event.key.toLowerCase() === "r")) event.preventDefault();
  });
  document.addEventListener("contextmenu", (event) => {
    if (!(event.target as HTMLElement).closest("input, textarea")) event.preventDefault();
  });
  initSetup(start);
  nav.register("play", show);
}
