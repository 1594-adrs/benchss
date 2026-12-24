import { Channel, invoke } from "@tauri-apps/api/core";
import {
  type Color, type MatchConfig, type MatchEvent, type Message, type SeatConfig,
  playMove, resign, startMatch, stopMatch,
} from "./api";
import * as board from "./board";
import { byId } from "./dom";
import * as game from "./game";
import * as nav from "./nav";
import { orient, showNames } from "./players";
import { describeResult, moves } from "./result";
import { initSetup, showSetup } from "./setup";

const COLORS: Color[] = ["White", "Black"];
const resignButton = byId<HTMLButtonElement>("resign");
const stopButton = byId<HTMLButtonElement>("stop");
const againButton = byId<HTMLButtonElement>("again");
const retryButton = byId<HTMLButtonElement>("retry");

interface SavedMatch {
  file: string;
  events: MatchEvent[];
}

let seats: Record<Color, SeatConfig> | null = null;
let turn: Color | null = null;
let ending = "";
let opening: SavedMatch | null = null;
let resuming: SavedMatch | null = null;

function finish(text: string) {
  turn = null;
  ending = text;
  game.say(text, `${moves(game.count())}.`);
  resignButton.hidden = true;
  stopButton.hidden = true;
  retryButton.hidden = true;
  againButton.hidden = false;
  board.closePromotion();
  board.ask([], () => {});
  nav.lock(false);
}

function onEvent(event: MatchEvent) {
  if ("TurnStarted" in event) {
    turn = event.TurnStarted.color;
    resignButton.disabled = true;
    retryButton.hidden = true;
  } else if ("Paused" in event) {
    game.say("Paused");
    retryButton.hidden = false;
  }
  game.record(event);
  if ("Ended" in event) finish(describeResult(event.Ended.result).replace(/\.$/, ""));
}

function onMessage(message: Message) {
  switch (message.kind) {
    case "event":
      onEvent(message.event);
      break;
    case "your_turn":
      resignButton.disabled = false;
      game.ask(message.legal, (mv) => void playMove(message.color, mv));
      break;
    case "saved":
      // Also sent in the middle of a match, once a move can be saved again.
      if (turn) game.fail("");
      else game.say(ending, `${moves(game.count())}. Saved.`);
      break;
    case "unsaved":
      game.fail(message.message);
      break;
    case "failed":
      if (turn) finish("The match broke down");
      game.fail(message.message);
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
  const humans = COLORS.filter((color) => seats?.[color].player.kind === "human");
  orient(humans.length === 1 && humans[0] === "Black" ? "Black" : "White");
  game.show({ live: true, seats, tellTurns: true });
  game.fill(resuming?.events.filter((event) => !("Ended" in event)) ?? []);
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
  game.close();
  if (!resuming) showNames();
  showSetup(!!resuming);
}

/** Asks who goes on with an unfinished match. */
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
