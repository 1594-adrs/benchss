import { Channel, invoke } from "@tauri-apps/api/core";
import {
  type Color, type MatchConfig, type MatchEvent, type Message,
  playMove, resign, startMatch, stopMatch,
} from "./api";
import * as board from "./board";
import { byId } from "./dom";
import * as nav from "./nav";
import { orient, showNames, startClock, stopClock } from "./players";
import { describeResult } from "./result";
import { initSetup, showSetup } from "./setup";
import { makeSheet } from "./sheet";

const COLORS: Color[] = ["White", "Black"];
const setup = byId("setup");
const match = byId("match");
const status = byId("status");
const saved = byId("saved");
const resignButton = byId<HTMLButtonElement>("resign");
const stopButton = byId<HTMLButtonElement>("stop");
const againButton = byId<HTMLButtonElement>("again");
const retryButton = byId<HTMLButtonElement>("retry");
const sheet = makeSheet(byId("sheet"));

interface SavedMatch {
  file: string;
  events: MatchEvent[];
}

let limits: Record<Color, number | null> = { White: null, Black: null };
let turn: Color | null = null;
let opening: SavedMatch | null = null;
let resuming: SavedMatch | null = null;

function finish(text: string) {
  turn = null;
  status.textContent = text;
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
    startClock(turn, limits[turn]);
    status.textContent = `${turn} to move`;
    resignButton.disabled = true;
    retryButton.hidden = true;
  } else if ("Paused" in event) {
    stopClock();
    status.textContent = `Paused. ${event.Paused.color} could not play: ${event.Paused.error}`;
    retryButton.hidden = false;
  } else if ("Resumed" in event) {
    showNames(event.Resumed.white, event.Resumed.black);
  } else if ("Moved" in event) {
    board.show(event.Moved.fen, event.Moved.mv);
  }
  sheet.record(event);
  if ("Ended" in event) finish(describeResult(event.Ended.result));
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
  limits = { White: config.white.limits.turn_seconds, Black: config.black.limits.turn_seconds };
  const humans = COLORS.filter((color) =>
    (color === "White" ? config.white : config.black).player.kind === "human");
  orient(humans.length === 1 && humans[0] === "Black" ? "Black" : "White");
  saved.textContent = "";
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

/** Asks who goes on with a stopped match; the board must already show its last position. */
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
  initSetup(start);
  nav.register("play", show);
}
