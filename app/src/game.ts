import {
  type Color, type MatchEvent, type SeatConfig, checkVariant, writeMoves,
} from "./api";
import * as board from "./board";
import { byId, make } from "./dom";
import "./game.css";
import { engineScore, note, notes } from "./notes";
import * as players from "./players";
import { isMuted, knock, mute } from "./sound";
import { showPieces } from "./variant";

interface Step {
  fen: string;
  /** Empty for the start position and for a last turn without a move. */
  mv: string;
  san: string;
  check: boolean;
  ms: number | null;
  notes: MatchEvent[];
  names: Record<Color, string>;
  taken: Record<Color, string[]>;
}

interface Options {
  /** More events will come. */
  live?: boolean;
  seats?: Record<Color, SeatConfig>;
  /** Instead of the names in the events. */
  names?: Record<Color, string>;
  /** Tells whose turn it is in the title. */
  tellTurns?: boolean;
}

const KINDS: Record<string, string> = {
  human: "Human", uci: "Engine", llm: "Model", claude_code: "Claude Code",
  external: "External agent",
};

const section = byId("game");
const title = byId("status");
const detail = byId("detail");
const error = byId("game-error");
const timeBar = byId("turn-time");
const thinking = byId("thinking");
const list = byId("moves");
const playButton = byId("play");
const soundButton = byId("sound");
const pace = byId<HTMLSelectElement>("pace");
const tabList = byId("game-tabs");
const tabs = [...tabList.querySelectorAll<HTMLButtonElement>("[role=tab]")];

let options: Options = {};
let variant = "";
let steps: Step[] = [];
let shown = 0;
/** The turn in progress and what its player has said and done so far. */
let turn: Color | null = null;
/** An external agent has not received its turn yet, so its time does not count. */
let untaken = false;
let open: MatchEvent[] = [];
/** A model plays, so there is reasoning to read. */
let talks = false;
let calls = 0;
let previews = 0;
let live = false;
let playing = false;
/** The board is still catching up with a live match. */
let following = false;
let shownAt = 0;
let timer = 0;
/** Brings the title back once a player asks its service again. */
let waiting = 0;
let head = { title: "", detail: "" };
let asked: { legal: string[]; answer: (mv: string) => void } | null = null;
let buttons: HTMLButtonElement[] = [];

const isModel = (kind: string) => kind === "llm" || kind === "claude_code" || kind === "external";
const atEnd = () => shown >= steps.length - 1;
const isHuman = (color: Color) => options.seats?.[color].player.kind === "human";
const hasHuman = () => isHuman("White") || isHuman("Black");
const blackStarts = () => steps[0]?.fen.split(" ")[1] === "b";
/** Half-moves before a step in a match that White starts. */
const half = (step: number) => step - 1 + (blackStarts() ? 1 : 0);
const colorOf = (step: number): Color => (half(step) % 2 ? "Black" : "White");
const numberOf = (step: number) => Math.floor(half(step) / 2) + 1;

/** Moves played so far. */
export const count = () => steps.filter(({ mv }) => mv).length;

export function show(chosen: Options = {}) {
  close();
  options = chosen;
  live = playing = following = !!chosen.live;
  talks = Object.values(chosen.seats ?? {}).some(({ player }) => isModel(player.kind));
  section.hidden = false;
  showTabs([]);
}

export function close() {
  clearTimeout(timer);
  stopWaiting();
  players.stopClock();
  steps = [];
  open = [];
  buttons = [];
  shown = 0;
  turn = null;
  asked = null;
  live = playing = following = false;
  list.replaceChildren();
  thinking.replaceChildren();
  timeBar.hidden = true;
  say("");
  section.hidden = true;
}

/** Sets the title of the panel, for when the board is at the last move. */
export function say(text: string, more = "") {
  head = { title: text, detail: more };
  fail("");
  drawHead();
}

export function fail(text: string) {
  error.textContent = text;
  section.classList.toggle("paused", !!text);
}

/** Lets the user move once the board shows the last position. */
export function ask(legal: string[], answer: (mv: string) => void) {
  asked = { legal, answer };
  if (atEnd()) board.ask(legal, answer);
}

/** Shows the end of a match already played, or the part already played of one that goes on. */
export function fill(events: MatchEvent[]) {
  events.forEach(apply);
  shown = Math.max(0, steps.length - 1);
  draw();
  void annotate(1);
}

/** Adds an event of a live match. */
export function record(event: MatchEvent) {
  if (!("Retrying" in event)) stopWaiting();
  apply(event);
  if ("Started" in event) {
    shown = 0;
    draw();
  } else if ("Moved" in event) {
    void annotate(steps.length - 1);
    drawControls();
    advance();
  } else if ("Ended" in event) {
    live = false;
    timeBar.hidden = true;
    players.stopClock();
    if (event.Ended.result === "Stopped" && following) step(steps.length - 1);
    advance();
    drawNotes();
    drawControls();
  } else if ("TurnStarted" in event) {
    beginTurn(event.TurnStarted.color);
  } else if ("Paused" in event) {
    players.stopClock();
    timeBar.hidden = true;
    fail(`${nameOf(event.Paused.color)} could not play. ${event.Paused.error}`);
    drawNotes();
  } else if ("Resumed" in event) {
    draw();
  } else {
    addNote(event);
  }
}

function wait(color: Color, ms: number) {
  if (options.tellTurns) {
    say(`${nameOf(color)} is waiting for its service`, `The last request failed. Trying again in ${players.duration(ms)}.`);
  }
  // Claude Code tells its waits, but not how long the request that failed took.
  const back = players.holdClock(ms, options.seats?.[color].player.kind === "llm");
  timeBar.querySelector("i")?.getAnimations().forEach((animation) => {
    animation.pause();
    animation.currentTime = Math.max(0, Number(animation.currentTime) - back);
  });
  clearTimeout(waiting);
  waiting = setTimeout(() => {
    stopWaiting();
    tellTurn();
  }, ms);
}

function stopWaiting() {
  clearTimeout(waiting);
  for (const animation of timeBar.querySelector("i")?.getAnimations() ?? []) {
    if (animation.playState === "paused") animation.play();
  }
}

function apply(event: MatchEvent) {
  const last = steps[steps.length - 1];
  if ("Started" in event) {
    const { start_fen, variant_json, white, black } = event.Started;
    variant = variant_json;
    open = [];
    steps = [{
      fen: start_fen, mv: "", san: "", check: false, ms: null, notes: [],
      names: options.names ?? { White: white, Black: black }, taken: { White: [], Black: [] },
    }];
    list.replaceChildren();
    buttons = [];
    void showVariant();
  } else if (!last) {
    return;
  } else if ("Moved" in event) {
    const { color, mv, fen, ms } = event.Moved;
    const victim = takenBy(last.fen, mv);
    const taken = victim ? { ...last.taken, [color]: [...last.taken[color], victim] } : last.taken;
    steps.push({ fen, mv, san: mv, check: false, ms, notes: open, names: last.names, taken });
    open = [];
    turn = null;
    asked = null;
  } else if ("Ended" in event) {
    // What the last player did without moving explains how the match ended.
    if (open.length) steps.push({ ...last, mv: "", san: "No move", ms: null, notes: open });
    open = [];
    turn = null;
    asked = null;
  } else if (!("TurnStarted" in event)) {
    open.push(event);
    talks ||= "ToolCalled" in event || ("Said" in event && !engineScore(event.Said.text));
    if ("Resumed" in event && !options.names) {
      last.names = { White: event.Resumed.white, Black: event.Resumed.black };
    }
  }
}

/** The piece that a move takes, also in passing. */
function takenBy(fen: string, mv: string): string | undefined {
  const pieces = board.readFen(fen);
  const [from, to] = [mv.slice(0, 2), mv.slice(2, 4)];
  const passing = pieces.get(from)?.toLowerCase() === "p" && from.charAt(0) !== to.charAt(0);
  return pieces.get(to) ?? (passing ? pieces.get(to.charAt(0) + from.charAt(1)) : undefined);
}

async function showVariant() {
  const mine = steps;
  showPieces([]);
  const { pieces } = await checkVariant(variant, true).catch(() => ({ pieces: [] }));
  if (mine !== steps || !pieces.length) return;
  showPieces(pieces);
  draw();
}

/** Rewrites the moves from a step on in algebraic notation. */
async function annotate(first: number) {
  const mine = steps;
  const before = mine[first - 1];
  const played = mine.slice(first).filter(({ mv }) => mv);
  if (!before || !played.length) return;
  const written = await writeMoves(variant, before.fen, played.map(({ mv }) => mv)).catch(() => []);
  if (mine !== steps) return;
  written.forEach((move, index) => {
    const step = played[index];
    if (!step) return;
    Object.assign(step, move);
    if (step.check && step === mine[mine.length - 1] && turn && isHuman(turn)) tellTurn();
    buttons[mine.indexOf(step) - 1]?.firstChild?.replaceWith(step.san);
    if (step !== mine[shown]) return;
    board.markCheck(step.check);
    drawNotes();
  });
}

const nameOf = (color: Color) => steps[steps.length - 1]?.names[color] ?? color;

function beginTurn(color: Color) {
  turn = color;
  calls = 0;
  previews = 0;
  fail("");
  untaken = options.seats?.[color].player.kind === "external";
  if (untaken) {
    timeBar.hidden = true;
    players.stopClock();
  } else {
    startTime(color);
  }
  tellTurn();
  drawNotes();
}

/** Starts the clock of an external agent, which has just received its turn. */
export function takeTurn(color: Color) {
  if (turn !== color || !untaken) return;
  untaken = false;
  startTime(color);
  tellTurn();
}

function startTime(color: Color) {
  const limits = options.seats?.[color].limits;
  players.startClock(color, limits?.turn_seconds ?? null);
  const seconds = isHuman(color) ? null : limits?.turn_seconds;
  timeBar.hidden = !seconds;
  const fill = timeBar.querySelector("i") as HTMLElement;
  fill.getAnimations().forEach((animation) => animation.cancel());
  if (seconds) {
    const easing = matchMedia("(prefers-reduced-motion: reduce)").matches ? "steps(10)" : "linear";
    fill.animate({ transform: ["scaleX(0)", "scaleX(1)"] }, { duration: seconds * 1000, easing, fill: "both" });
  }
}

function tellTurn() {
  if (!options.tellTurns || !turn) return;
  const seat = options.seats?.[turn];
  const check = steps[steps.length - 1]?.check;
  if (isHuman("White") && isHuman("Black")) {
    head = { title: `${turn} to move`, detail: check ? `${turn} is in check.` : "" };
  } else if (isHuman(turn)) {
    head = { title: "Your turn", detail: check ? "You are in check." : "" };
  } else if (untaken) {
    head = { title: `Waiting for ${nameOf(turn)}`, detail: "Its time starts when it asks for the turn." };
  } else {
    const counted = seat && isModel(seat.player.kind);
    head = {
      title: `${nameOf(turn)} is thinking`,
      detail: counted
        ? `${calls} of ${seat.limits.tool_calls} calls, ${previews} of ${seat.limits.simulations} previews`
        : "",
    };
  }
  drawHead();
}

function addNote(event: MatchEvent) {
  if ("ToolCalled" in event) {
    calls += 1;
    if (event.ToolCalled.name === "simulate") previews += 1;
    tellTurn();
  }
  if ("Retrying" in event) wait(event.Retrying.color, event.Retrying.ms);
  else players.answered();
  if (!showsOpenTurn()) return;
  if (thinking.dataset.turn !== "open") {
    drawNotes();
    return;
  }
  const following = thinking.scrollHeight - thinking.scrollTop - thinking.clientHeight < 40;
  const added = note(event, variant, steps[steps.length - 1]?.fen ?? "");
  if (added) thinking.append(added);
  if (following) thinking.scrollTop = thinking.scrollHeight;
}

/** Shows the next move of the match now, or when the chosen pace says. */
function advance() {
  clearTimeout(timer);
  if (!playing) return;
  if (atEnd()) {
    if (!live) playing = following = false;
    drawControls();
    drawHead();
    return;
  }
  const wait = shownAt + delay() - performance.now();
  if (wait > 0) {
    timer = setTimeout(advance, wait);
    return;
  }
  // Without a pace, a board that fell behind goes straight to the last move.
  step(following && !Number(pace.value) ? steps.length - 1 : shown + 1);
  advance();
}

function delay(): number {
  if (following && hasHuman()) return 0;
  const chosen = Number(pace.value);
  if (chosen || following) return chosen;
  return steps[shown + 1]?.ms ?? 1000;
}

function step(wanted: number) {
  const target = Math.max(0, Math.min(wanted, steps.length - 1));
  const forward = target === shown + 1;
  const [before, after] = [steps[shown], steps[target]];
  shown = target;
  shownAt = performance.now();
  draw(forward);
  if (forward && after?.mv) knock(after.taken !== before?.taken);
}

/** Goes to a step because the user asked; the last one goes back to following a live match. */
function go(wanted: number) {
  if (!steps.length) return;
  clearTimeout(timer);
  step(wanted);
  playing = following = live && atEnd();
  drawControls();
  drawHead();
}

function togglePlay() {
  if (playing) {
    clearTimeout(timer);
    playing = following = false;
  } else {
    if (atEnd() && !live) step(0);
    playing = true;
    following = live;
    shownAt = performance.now();
    advance();
  }
  drawControls();
  drawHead();
}

function draw(animate = false) {
  const now = steps[shown];
  if (!now) return;
  board.show(now.fen, now.mv || (steps[shown - 1]?.mv ?? ""), { check: now.check, animate });
  if (atEnd() && asked) board.ask(asked.legal, asked.answer);
  const used = (color: Color) =>
    steps.slice(1, shown + 1).findLast((_, index) => colorOf(index + 1) === color)?.ms ?? null;
  const side = (color: Color) => ({
    name: now.names[color],
    kind: KINDS[options.seats?.[color].player.kind ?? ""],
    taken: now.taken[color],
    ms: used(color),
  });
  players.showGame({ White: side("White"), Black: side("Black") }, now.fen, atEnd());
  drawNotes();
  drawMoves();
  drawHead();
  drawControls();
}

function drawHead() {
  const behind = !atEnd() && (live || following);
  title.textContent = behind ? `Move ${numberOf(Math.max(1, shown))}` : head.title;
  detail.textContent = !behind ? head.detail
    : following ? "The board follows the match at its own pace."
    : "Press Last to go back to the live match.";
}

/** While a player thinks, its notes; while a person does, those of the move just played. */
const showsOpenTurn = () => atEnd() && !!turn && (open.length > 0 || !isHuman(turn));

function drawNotes() {
  const now = steps[shown];
  if (!now) return;
  section.classList.toggle("quiet", !talks);
  const thinks = showsOpenTurn();
  thinking.dataset.turn = thinks ? "open" : "done";
  const index = thinks ? steps.length : shown;
  if (!index) {
    thinking.replaceChildren(make("h2", "", "Start position"));
    return;
  }
  const color = colorOf(index);
  const number = `${numberOf(index)}${color === "White" ? "." : "…"}`;
  const heading = make("h2", "", thinks ? `${number} Thinking` : `${number} ${now.san}`);
  const moved = !thinks && now.mv && board.readFen(steps[shown - 1]?.fen ?? "").get(now.mv.slice(0, 2));
  if (moved) heading.prepend(board.piece(moved));
  if (!thinks && now.ms !== null) heading.append(make("span", "time", players.duration(now.ms)));
  const fen = steps[index - 1]?.fen ?? "";
  const body = thinks ? open.flatMap((event) => note(event, variant, fen) ?? []) : notes(now.notes, variant, fen);
  thinking.replaceChildren(heading, make("p", "by", (steps[index - 1] ?? now).names[color]), ...body);
  if (!thinks && !body.length) thinking.append(make("p", "by", "This player left no notes on this move."));
  thinking.scrollTop = thinks ? thinking.scrollHeight : 0;
}

function drawMoves() {
  // Moves the board has not reached yet would give away how a followed match goes on.
  const wanted = following ? shown : steps.length - 1;
  while (buttons.length < wanted) addMove(buttons.length + 1);
  list.querySelector("[aria-current]")?.removeAttribute("aria-current");
  const current = buttons[shown - 1];
  if (!current) {
    list.scrollTop = 0;
    return;
  }
  current.setAttribute("aria-current", "true");
  // Not scrollIntoView: it would also scroll the page and hide the board on a narrow window.
  const top = current.offsetTop;
  if (top < list.scrollTop || top + current.offsetHeight > list.scrollTop + list.clientHeight) {
    list.scrollTop = top - list.clientHeight / 2;
  }
}

function addMove(index: number) {
  const made = steps[index];
  if (!made) return;
  let row = list.lastElementChild;
  if (!row || colorOf(index) === "White") {
    row = make("li");
    row.append(make("span", "number", `${numberOf(index)}.`));
    if (colorOf(index) === "Black") row.append(make("span", "", "…"));
    list.append(row);
  }
  const button = make("button", "", made.san);
  button.type = "button";
  if (made.ms !== null) button.append(make("small", "", players.duration(made.ms)));
  button.addEventListener("click", () => go(index));
  buttons.push(button);
  row.append(button);
}

function drawControls() {
  playButton.setAttribute("aria-label", playing ? "Pause" : "Play");
  playButton.title = playing ? "Pause" : "Play";
  playButton.classList.toggle("on", playing);
  byId<HTMLButtonElement>("first").disabled = shown === 0;
  byId<HTMLButtonElement>("previous").disabled = shown === 0;
  byId<HTMLButtonElement>("next").disabled = atEnd();
  byId<HTMLButtonElement>("last").disabled = atEnd();
  pace.hidden = playButton.hidden = live && hasHuman();
}

function drawSound() {
  const label = isMuted() ? "Turn sound on" : "Turn sound off";
  soundButton.setAttribute("aria-label", label);
  soundButton.title = label;
  soundButton.classList.toggle("on", isMuted());
}

/** Offers these tabs, the first one open; without them there is only the match. */
export function showTabs(names: string[]) {
  tabList.hidden = !names.length;
  for (const tab of tabs) tab.hidden = !names.includes(tab.dataset.tab ?? "");
  openTab(names[0] ?? "match");
  byId("controls").hidden = !!names.length && !names.includes("match");
}

export const openedTab = () =>
  tabs.find((tab) => tab.getAttribute("aria-selected") === "true")?.dataset.tab ?? "match";

export function openTab(name: string) {
  for (const tab of tabs) {
    const chosen = tab.dataset.tab === name;
    tab.setAttribute("aria-selected", String(chosen));
    tab.tabIndex = chosen ? 0 : -1;
    byId(`${tab.dataset.tab}-panel`).hidden = !chosen;
  }
  if (name === "match") drawMoves();
}

const KEYS: Record<string, () => number> = {
  ArrowLeft: () => shown - 1,
  ArrowRight: () => shown + 1,
  Home: () => 0,
  End: () => steps.length - 1,
};

export function initGame() {
  for (const [id, key] of [
    ["first", "Home"], ["previous", "ArrowLeft"], ["next", "ArrowRight"], ["last", "End"],
  ] as const) {
    byId(id).addEventListener("click", () => go(KEYS[key]?.() ?? shown));
  }
  playButton.addEventListener("click", togglePlay);
  pace.addEventListener("change", advance);
  soundButton.addEventListener("click", () => {
    mute(!isMuted());
    drawSound();
  });
  drawSound();
  for (const tab of tabs) tab.addEventListener("click", () => openTab(tab.dataset.tab ?? ""));
  tabList.addEventListener("keydown", (event) => {
    const offered = tabs.filter((tab) => !tab.hidden);
    const move = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    const next = move && offered.at((offered.indexOf(event.target as HTMLButtonElement) + move) % offered.length);
    if (!next) return;
    event.preventDefault();
    openTab(next.dataset.tab ?? "");
    next.focus();
  });
  document.addEventListener("keydown", (event) => {
    const wanted = KEYS[event.key];
    if (!wanted || section.hidden || event.defaultPrevented) return;
    if (event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
    if ((event.target as HTMLElement).closest("select, input, dialog")) return;
    event.preventDefault();
    go(wanted());
  });
}
