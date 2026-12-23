import {
  type Color, type MatchConfig, type MatchEvent, type MatchResult, type Message,
  playMove, resign, startMatch, stopMatch,
} from "./api";
import * as board from "./board";
import { byId, make } from "./dom";
import { initSetup, showVariant } from "./setup";
import * as sheet from "./sheet";

const COLORS: Color[] = ["White", "Black"];
const setup = byId("setup");
const match = byId("match");
const status = byId("status");
const saved = byId("saved");
const resignButton = byId<HTMLButtonElement>("resign");
const stopButton = byId<HTMLButtonElement>("stop");
const againButton = byId<HTMLButtonElement>("again");

let names: Record<Color, string> = { White: "White", Black: "Black" };
let limits: Record<Color, number | null> = { White: null, Black: null };
let turn: Color | null = null;
let turnStart = 0;

const other = (color: Color): Color => (color === "White" ? "Black" : "White");
const elapsed = () => (performance.now() - turnStart) / 1000;

function clock(seconds: number): string {
  const whole = Math.floor(seconds);
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`;
}

function showPlayers() {
  for (const [id, color] of [["far", other(board.orientation())], ["near", board.orientation()]] as const) {
    const strip = byId(id);
    const running = turn === color;
    strip.className = `player ${color.toLowerCase()}${running ? " running" : ""}`;
    const time = make("span", "clock");
    if (running) {
      const limit = limits[color];
      time.textContent = clock(elapsed()) + (limit ? ` of ${clock(limit)}` : "");
      time.classList.toggle("late", !!limit && elapsed() > limit * 0.8);
    }
    strip.replaceChildren(make("span", "name", names[color]), time);
  }
}

setInterval(() => turn && showPlayers(), 500);

function describe(result: MatchResult): string {
  if (result === "Stopped") return "Match stopped.";
  if ("Rules" in result) {
    const { outcome, winner } = result.Rules;
    return winner ? `${winner} wins by ${outcome}.` : `Draw by ${outcome}.`;
  }
  const { loser, reason } = result.Forfeit;
  const why =
    reason === "NoMove" ? "ended the turn without a move"
    : reason === "ToolCalls" ? "used up its tool calls"
    : reason === "Timeout" ? "ran out of time"
    : reason.PlayerError === "resigned" ? "resigned"
    : `could not play: ${reason.PlayerError}`;
  return `${other(loser)} wins. ${loser} ${why}.`;
}

function finish(text: string) {
  turn = null;
  status.textContent = text;
  resignButton.hidden = true;
  stopButton.hidden = true;
  againButton.hidden = false;
  board.closePromotion();
  board.ask([], () => {});
  showPlayers();
}

function onEvent(event: MatchEvent) {
  if ("Started" in event) {
    names = { White: event.Started.white, Black: event.Started.black };
    board.show(event.Started.start_fen);
  } else if ("TurnStarted" in event) {
    turn = event.TurnStarted.color;
    turnStart = performance.now();
    status.textContent = `${turn} to move`;
    resignButton.disabled = true;
  } else if ("Moved" in event) {
    board.show(event.Moved.fen, event.Moved.mv);
  }
  sheet.record(event, elapsed());
  if ("Ended" in event) finish(describe(event.Ended.result));
  showPlayers();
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
  await startMatch(config, (message) => (ready ? onMessage(message) : early.push(message)));
  limits = { White: config.white.limits.turn_seconds, Black: config.black.limits.turn_seconds };
  const humans = COLORS.filter((color) =>
    (color === "White" ? config.white : config.black).player.kind === "human");
  board.orient(humans.length === 1 && humans[0] === "Black" ? "Black" : "White");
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

byId("flip").addEventListener("click", () => {
  board.orient(other(board.orientation()));
  showPlayers();
});
stopButton.addEventListener("click", () => void stopMatch());
resignButton.addEventListener("click", () => {
  if (turn) void resign(turn);
});
againButton.addEventListener("click", () => {
  match.hidden = true;
  setup.hidden = false;
  names = { White: "White", Black: "Black" };
  showPlayers();
  void showVariant();
});

initSetup(start);
showPlayers();
