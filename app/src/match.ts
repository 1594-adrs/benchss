import {
  type Color, type MatchConfig, type MatchEvent, type Message,
  playMove, resign, startMatch, stopMatch,
} from "./api";
import * as board from "./board";
import { byId } from "./dom";
import * as nav from "./nav";
import { elapsed, orient, showNames, startClock, stopClock } from "./players";
import { describeResult } from "./result";
import { initSetup, showSetup } from "./setup";
import * as sheet from "./sheet";

const COLORS: Color[] = ["White", "Black"];
const setup = byId("setup");
const match = byId("match");
const status = byId("status");
const saved = byId("saved");
const resignButton = byId<HTMLButtonElement>("resign");
const stopButton = byId<HTMLButtonElement>("stop");
const againButton = byId<HTMLButtonElement>("again");

let limits: Record<Color, number | null> = { White: null, Black: null };
let turn: Color | null = null;

function finish(text: string) {
  turn = null;
  status.textContent = text;
  resignButton.hidden = true;
  stopButton.hidden = true;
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
  } else if ("Moved" in event) {
    board.show(event.Moved.fen, event.Moved.mv);
  }
  sheet.record(event, elapsed());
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
  nav.lock(true);
  try {
    await startMatch(config, (message) => (ready ? onMessage(message) : early.push(message)));
  } catch (reason) {
    nav.lock(false);
    throw reason;
  }
  limits = { White: config.white.limits.turn_seconds, Black: config.black.limits.turn_seconds };
  const humans = COLORS.filter((color) =>
    (color === "White" ? config.white : config.black).player.kind === "human");
  orient(humans.length === 1 && humans[0] === "Black" ? "Black" : "White");
  sheet.clear();
  saved.textContent = "";
  setup.hidden = true;
  match.hidden = false;
  againButton.hidden = true;
  stopButton.hidden = false;
  resignButton.hidden = !humans.length;
  ready = true;
  early.forEach(onMessage);
}

function show() {
  match.hidden = true;
  setup.hidden = false;
  showNames();
  showSetup();
}

export function initMatch() {
  stopButton.addEventListener("click", () => void stopMatch());
  resignButton.addEventListener("click", () => {
    if (turn) void resign(turn);
  });
  againButton.addEventListener("click", show);
  initSetup(start);
  nav.register("play", show);
}
