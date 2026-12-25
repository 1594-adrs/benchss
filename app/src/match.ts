import { Channel, invoke } from "@tauri-apps/api/core";
import { initMessageButton } from "./agent";
import {
  type Color, type MatchConfig, type MatchEvent, type Message, type SavedMatch, type SeatConfig,
  openMatch, playMove, resign, startMatch, stopMatch,
} from "./api";
import * as board from "./board";
import { askFirst, dismiss } from "./confirm";
import { byId } from "./dom";
import * as game from "./game";
import * as nav from "./nav";
import { orient, other, showNames } from "./players";
import { describeResult, moves } from "./result";
import { initSetup, showSetup } from "./setup";

const COLORS: Color[] = ["White", "Black"];
const resignButton = byId<HTMLButtonElement>("resign");
const stopButton = byId<HTMLButtonElement>("stop");
const againButton = byId<HTMLButtonElement>("again");
const retryButton = byId<HTMLButtonElement>("retry");
const goOnButton = byId<HTMLButtonElement>("go-on");
const messageButton = byId<HTMLButtonElement>("copy-message");

type Unfinished = SavedMatch & { file: string };

let seats: Record<Color, SeatConfig> | null = null;
let turn: Color | null = null;
let ending = "";
let stopped = false;
/** Why the last moves are not on disk yet. */
let unsaved = "";
let file = "";
let opening: Unfinished | null = null;
let resuming: Unfinished | null = null;

function finish(text: string) {
  turn = null;
  ending = text;
  game.say(text, `${moves(game.count())}.`);
  resignButton.hidden = true;
  stopButton.hidden = true;
  messageButton.hidden = true;
  retryButton.hidden = true;
  againButton.hidden = false;
  board.closePromotion();
  dismiss();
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
  if ("TurnStarted" in event && unsaved) game.fail(unsaved);
  if ("Ended" in event) stopped = event.Ended.result === "Stopped";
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
    case "turn_taken":
      game.takeTurn(message.color);
      break;
    case "saved":
      // Also sent in the middle of a match, once a move can be saved again.
      unsaved = "";
      if (turn) game.fail("");
      else {
        game.say(ending, `${moves(game.count())}. Saved.`);
        file = message.path.split(/[\\/]/).at(-1) ?? "";
        goOnButton.hidden = !stopped;
      }
      break;
    case "unsaved":
      unsaved = message.message;
      game.fail(unsaved);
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
  stopped = false;
  unsaved = "";
  againButton.hidden = true;
  goOnButton.hidden = true;
  retryButton.hidden = true;
  stopButton.hidden = false;
  resignButton.hidden = !humans.length;
  messageButton.hidden = !COLORS.some((color) => seats?.[color].player.kind === "external");
  ready = true;
  early.forEach(onMessage);
}

function show() {
  resuming = opening;
  opening = null;
  game.close();
  showNames();
  showSetup(resuming);
  if (resuming) board.show(lastPosition(resuming.events));
}

const lastPosition = (events: MatchEvent[]) =>
  events.reduce((fen, event) =>
    "Started" in event ? event.Started.start_fen : "Moved" in event ? event.Moved.fen : fen, "");

/** Asks who goes on with an unfinished match. */
export function resume(saved: Unfinished) {
  opening = saved;
  nav.open("play");
}

export function initMatch() {
  initMessageButton();
  stopButton.addEventListener("click", async () => {
    if (await askFirst("Stop this match? It is saved, and you can resume it later.", "Stop match")) void stopMatch();
  });
  goOnButton.addEventListener("click", async () => {
    try {
      resume({ file, ...(await openMatch(file)) });
    } catch (reason) {
      game.fail(String(reason));
    }
  });
  retryButton.addEventListener("click", () => void invoke("retry_turn"));
  resignButton.addEventListener("click", async () => {
    const loser = turn;
    if (loser && (await askFirst(`Resign this match? ${other(loser)} wins.`, "Resign"))) void resign(loser);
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
