import { Channel, invoke } from "@tauri-apps/api/core";
import {
  type Color, type MatchEvent, type MatchResult, type SeatConfig, type Variant, stopMatch,
} from "./api";
import * as board from "./board";
import { askFirst, dismiss } from "./confirm";
import { byId, make } from "./dom";
import * as game from "./game";
import { showRecord } from "./library";
import * as nav from "./nav";
import { duration, orient, showNames } from "./players";
import { describeResult, points } from "./result";
import { type SeatForm, seatForm } from "./seat";
import { showPieces, variantPicker } from "./variant";
import "./tournament.css";

interface Entrant { name: string; seat: SeatConfig }

interface Row {
  player: number;
  rank: number;
  points: number;
  played: number;
  wins: number;
  draws: number;
  losses: number;
  illegal_moves: number;
  forfeits: number;
  average_ms: number | null;
}

interface Game { white: number; black: number; result: MatchResult | null }

interface Report {
  id: string;
  variant: Variant;
  players: Entrant[];
  games: Game[];
  table: Row[];
  damaged: number[];
}

type Update =
  | { kind: "report"; report: Report }
  | { kind: "playing"; n: number }
  | { kind: "event"; event: MatchEvent }
  | { kind: "paused"; error: string; loser: Color | null }
  | { kind: "finished" };

interface Listed {
  id: string;
  tournament: { Ok: { variant: string; players: string[]; played: number; total: number } } | { Err: string };
}

const STORAGE = "tournament";
const MIN_PLAYERS = 2;
const MAX_PLAYERS = 12;
const MAX_CROSS_RESULTS = 2;
const home = byId("tournament-home");
const form = byId<HTMLFormElement>("tournament-setup");
const entrantList = byId("entrants");
const addButton = byId<HTMLButtonElement>("add-entrant");
const perPair = byId<HTMLInputElement>("games-per-pair");
const setupError = byId("tournament-setup-error");
const pastError = byId("past-error");
const retryButton = byId("retry-tournament");
const forfeitButton = byId("forfeit-match");
const continueButton = byId("continue-tournament");
const picker = variantPicker((text) => (setupError.textContent = text));

let entrants: { element: HTMLElement; name: HTMLInputElement; seat: SeatForm; remove: HTMLButtonElement }[] = [];
let added = 0;
let report: Report | null = null;
let running = false;
let current = 0;
let viewing = false;

function button(text: string, onClick: () => void, label = text): HTMLButtonElement {
  const made = make("button", "", text);
  made.type = "button";
  made.setAttribute("aria-label", label);
  made.addEventListener("click", onClick);
  return made;
}

function addEntrant(remembered?: Entrant) {
  added += 1;
  const element = make("li", "entrant");
  const name = make("input");
  name.required = true;
  name.maxLength = 40;
  name.spellcheck = false;
  const label = make("label", "", "Name");
  label.append(name);
  const seat = seatForm(`entrant${added}`, "", { human: false });
  if (remembered) {
    name.value = remembered.name;
    seat.fill(remembered.seat);
  }
  const settings = make("details");
  settings.open = !remembered;
  settings.append(make("summary", "", "Settings"), seat.element);
  const remove = button("Remove", () => {
    entrants = entrants.filter((entrant) => entrant.element !== element);
    element.remove();
    renumber();
    addButton.focus();
  });
  element.append(label, remove, settings);
  entrants.push({ element, name, seat, remove });
  entrantList.append(element);
  renumber();
}

function renumber() {
  entrants.forEach(({ name, seat, remove }, index) => {
    const player = `Player ${index + 1}`;
    name.setAttribute("aria-label", `Name of player ${index + 1}`);
    remove.setAttribute("aria-label", `Remove player ${index + 1}`);
    remove.disabled = entrants.length <= MIN_PLAYERS;
    (seat.element.querySelector("legend") as HTMLElement).textContent = player;
  });
  addButton.disabled = entrants.length >= MAX_PLAYERS;
  countMatches();
}

function countMatches() {
  const count = ((entrants.length * (entrants.length - 1)) / 2) * perPair.valueAsNumber;
  byId("tournament-total").textContent =
    perPair.validity.valid ? `${entrants.length} players, ${matches(count)} in total.` : "";
  const fixed = entrants.filter(({ seat }) => {
    const { kind, search } = seat.read().player;
    return kind === "uci" && !("milliseconds" in (search as object));
  });
  byId("repeats").textContent = fixed.length > 1 && perPair.valueAsNumber > 2
    ? "Engines that search by depth or nodes tend to repeat the same match. Search by time to get different ones."
    : "";
}

function remember(players: Entrant[]) {
  localStorage.setItem(STORAGE, JSON.stringify({ players, games: perPair.value }));
}

function recall() {
  try {
    const { players, games } = JSON.parse(localStorage.getItem(STORAGE) ?? "{}");
    if (games) perPair.value = games;
    for (const player of players ?? []) addEntrant(player);
  } catch {
    localStorage.removeItem(STORAGE);
  }
  while (entrants.length < MIN_PLAYERS) addEntrant();
}

const matches = (count: number) => (count === 1 ? "1 match" : `${count} matches`);

function total(value: number): string {
  const whole = Math.floor(value);
  return value === whole ? String(whole) : `${whole || ""}½`;
}

const playerName = (index: number) => report?.players[index]?.name ?? "";

/** What a player scored in a game; empty if it has no result. */
function scored(game: Game, player: number): string {
  return points(game.result)[game.white === player ? 0 : 1] ?? "";
}

function crossResult({ game, n }: { game: Game; n: number }, player: number): HTMLElement {
  const mark = scored(game, player);
  const forfeit = game.result && game.result !== "Stopped" && "Forfeit" in game.result;
  const rival = playerName(game.white === player ? game.black : game.white);
  const made = running ? make("span", "", mark) : button(mark, () => void openMatch(n), `${mark} against ${rival}, open match ${n}`);
  made.classList.add("result");
  made.classList.toggle("won", mark === "1");
  made.classList.toggle("forfeit", !!forfeit);
  made.title = game.result ? describeResult(game.result) : "";
  return made;
}

/** The results of a player against each other one, in the order of the table. */
function crossing(player: number): HTMLElement[] {
  if (!report) return [];
  const { games, table } = report;
  return table.map(({ player: rival }) => {
    const cell = make("td", "cross");
    if (rival === player) {
      cell.classList.add("self");
      return cell;
    }
    const met = games.map((game, index) => ({ game, n: index + 1 })).filter(({ game }) =>
      (game.white === player && game.black === rival) || (game.white === rival && game.black === player));
    const done = met.filter(({ game }) => game.result);
    if (met.length <= MAX_CROSS_RESULTS) {
      cell.append(...done.map((each) => crossResult(each, player)));
    } else if (done.length) {
      const value = { "1": 1, "½": 0.5 } as Record<string, number>;
      cell.textContent = total(done.reduce((sum, { game }) => sum + (value[scored(game, player)] ?? 0), 0));
      cell.title = `of ${done.length} against ${playerName(rival)}`;
    }
    if (running && met.some(({ n }) => n === current)) cell.append(make("span", "live", "•"));
    return cell;
  });
}

function crossHeads(): HTMLElement[] {
  return (report?.table ?? []).map(({ player }, index) => {
    const head = make("th", "cross");
    head.scope = "col";
    const place = make("abbr", "", String(index + 1));
    place.title = playerName(player);
    head.append(place);
    return head;
  });
}

function standing(row: Row): HTMLElement {
  const line = make("tr");
  const now = running && report?.games[current - 1];
  line.classList.toggle("playing", !!now && [now.white, now.black].includes(row.player));
  const name = make("th", "", playerName(row.player));
  name.scope = "row";
  const { rank, played, wins, draws, losses, illegal_moves, forfeits } = row;
  line.append(make("td", "", String(rank)), name, make("td", "points", total(row.points)), ...crossing(row.player));
  for (const value of [played, wins, draws, losses, illegal_moves, forfeits, row.average_ms === null ? "–" : duration(row.average_ms)]) {
    line.append(make("td", "", String(value)));
  }
  return line;
}

function pairing(game: Game, n: number): HTMLElement {
  const item = make("li");
  const playable = game.result && !running;
  const line = playable ? button("", () => void openMatch(n)) : make("div");
  line.classList.add("pairing");
  const now = running && n === current;
  if (now) line.setAttribute("aria-current", "true");
  const score = game.result ? points(game.result).join("–") : now ? "now" : "–";
  line.append(
    make("span", "number", String(n)),
    make("span", "white", playerName(game.white)),
    make("span", "score", score),
    make("span", "black", playerName(game.black)),
  );
  if (game.result) line.append(make("span", "ending", describeResult(game.result)));
  line.removeAttribute("aria-label");
  item.append(line);
  return item;
}

function render() {
  if (!report) return;
  const { games, players, table, damaged } = report;
  const played = games.filter((game) => game.result).length;
  const now = running && games[current - 1];
  if (!viewing) {
    viewing = true;
    game.show();
    game.showTabs(["standings", "schedule"]);
  }
  const broken = damaged.length
    ? ` Damaged files: ${damaged.map((n) => `match ${n}`).join(", ")}. Continuing plays them again.`
    : "";
  game.say(
    now ? `Match ${current} of ${games.length}`
      : played === games.length ? "Tournament finished"
      : `${played} of ${matches(games.length)} played`,
    (now ? `${playerName(now.white)} against ${playerName(now.black)}.` : `Rules: ${report.variant.name}.`) + broken,
  );
  byId("stop-tournament").hidden = !running;
  continueButton.hidden = running || played === games.length;
  byId("close-tournament").hidden = running;
  document.querySelectorAll(".standings thead .cross").forEach((head) => head.remove());
  byId("points-head").after(...crossHeads());
  byId("standings").replaceChildren(...table.map(standing));
  const perRound = (players.length * (players.length - 1)) / 2;
  const rounds: HTMLElement[] = [];
  for (let start = 0; start < games.length; start += perRound) {
    const list = make("ol");
    list.append(...games.slice(start, start + perRound).map((each, index) => pairing(each, start + index + 1)));
    rounds.push(make("h2", "", `Round ${start / perRound + 1}`), list);
  }
  byId("pairings").replaceChildren(...rounds);
}

function resume() {
  retryButton.hidden = true;
  forfeitButton.hidden = true;
  game.fail("");
}

/** Shows a failure; `loser` is the player that can forfeit the match because of it. */
function pause(message: string, retry: string, loser: Color | null) {
  game.fail(message);
  retryButton.textContent = retry;
  retryButton.hidden = false;
  forfeitButton.hidden = !loser;
  if (loser) forfeitButton.title = `${seated(loser)?.name} loses this match and the tournament goes on`;
}

function seated(color: Color): Entrant | undefined {
  const game = report?.games[current - 1];
  return game && report?.players[color === "White" ? game.white : game.black];
}

function onEvent(event: MatchEvent) {
  if ("TurnStarted" in event) {
    resume();
  }
  game.record(event);
  if ("Paused" in event) {
    const { color, error } = event.Paused;
    pause(`${seated(color)?.name} failed: ${error}`, "Retry turn", color);
  }
}

function onUpdate(update: Update) {
  switch (update.kind) {
    case "report":
      report = update.report;
      running = true;
      render();
      break;
    case "playing":
      showMatch(update.n);
      break;
    case "event":
      onEvent(update.event);
      break;
    case "paused":
      pause(update.error, "Try again", update.loser);
      break;
    case "finished":
      running = false;
      dismiss();
      current = 0;
      resume();
      nav.lock(false);
      showReport();
  }
}

function showMatch(n: number) {
  // The reader stays in the tab where they are when the next match starts.
  const tab = current ? game.openedTab() : "match";
  current = n;
  const [white, black] = [seated("White"), seated("Black")];
  if (!white || !black) return;
  viewing = true;
  resume();
  game.show({
    live: true,
    seats: { White: white.seat, Black: black.seat },
    names: { White: white.name, Black: black.name },
  });
  game.showTabs(["match", "standings", "schedule"]);
  game.openTab(tab);
  render();
}

/** Starts or continues a tournament; from its first update, everything on screen follows the channel. */
async function run(command: string, args: Record<string, unknown>, failed: HTMLElement): Promise<boolean> {
  const section = byId("tournament");
  failed.textContent = "";
  section.inert = true;
  nav.lock(true);
  orient("White");
  try {
    await invoke(command, { ...args, updates: new Channel<Update>(onUpdate) });
    return true;
  } catch (reason) {
    nav.lock(false);
    failed.textContent = String(reason);
    return false;
  } finally {
    section.inert = false;
  }
}

async function open(id: string) {
  pastError.textContent = "";
  try {
    const opened = await invoke<Report>("open_tournament", { id });
    if (!home.offsetParent) return;
    report = opened;
    showReport();
  } catch (reason) {
    pastError.textContent = String(reason);
  }
}

async function openMatch(n: number) {
  game.fail("");
  try {
    const { events } = await invoke<{ events: MatchEvent[] }>("tournament_match", { id: report?.id, n });
    if (running || !viewing) return;
    const played = report?.games[n - 1];
    const names = played && { white: playerName(played.white), black: playerName(played.black) };
    const named = events.map((event) =>
      "Started" in event ? { Started: { ...event.Started, ...names } } : event);
    showRecord(named, () => nav.open("tournament"));
  } catch (reason) {
    game.fail(`Match ${n} cannot be opened: ${reason}`);
  }
}

function past({ id, tournament }: Listed): HTMLElement {
  const item = make("li");
  const date = new Date(Number(id)).toLocaleString("en", { dateStyle: "medium", timeStyle: "short" });
  item.append(make("h3", "", date));
  if ("Err" in tournament) {
    item.append(make("p", "error", `This tournament cannot be read: ${tournament.Err}`));
    return item;
  }
  const { variant, players, played, total } = tournament.Ok;
  item.append(
    make("p", "", players.join(", ")),
    make("p", "progress", `${variant}, ${played} of ${matches(total)} played`),
  );
  const actions = make("div", "actions");
  actions.append(button("Open", () => void open(id), `Open the tournament of ${date}`));
  if (played < total) {
    actions.append(button("Continue", () => void run("continue_tournament", { id }, pastError),
      `Continue the tournament of ${date}`));
  }
  item.append(actions);
  return item;
}

async function list() {
  try {
    const listed = await invoke<Listed[]>("list_tournaments");
    byId("past").hidden = !listed.length;
    byId("past-list").replaceChildren(...listed.map(past));
  } catch (reason) {
    byId("past").hidden = false;
    pastError.textContent = `Earlier tournaments cannot be listed: ${reason}`;
  }
}

function showReport() {
  if (!report) return;
  viewing = false;
  resume();
  render();
  showNames();
  showPieces(report.variant.pieces);
  board.show(report.variant.fen);
}

function showHome() {
  report = null;
  viewing = false;
  game.close();
  pastError.textContent = "";
  showNames();
  void picker.refresh();
  void list();
}

async function start() {
  const startButton = byId<HTMLButtonElement>("start-tournament");
  startButton.disabled = true;
  startButton.textContent = "Checking players";
  try {
    const config = {
      variant_json: picker.json(),
      players: entrants.map(({ name, seat }) => ({ name: name.value.trim(), seat: seat.read() })),
      games_per_pair: perPair.valueAsNumber,
    };
    // Only then is it sure that no key was pasted instead of the name of its variable.
    if (await run("start_tournament", { config }, setupError)) remember(config.players);
  } catch (reason) {
    setupError.textContent = String(reason);
  } finally {
    startButton.disabled = false;
    startButton.textContent = "Start tournament";
  }
}

export function initTournament() {
  form.querySelector(".rules")?.replaceWith(picker.element);
  recall();
  addButton.addEventListener("click", () => {
    for (const settings of entrantList.querySelectorAll<HTMLDetailsElement>(".entrant > details")) settings.open = false;
    addEntrant();
    entrants.at(-1)?.name.focus();
  });
  form.addEventListener("input", () => {
    setupError.textContent = "";
    countMatches();
  });
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    void start();
  });
  for (const [answer, command] of [[retryButton, "retry_tournament"], [forfeitButton, "forfeit_match"]] as const) {
    answer.addEventListener("click", () => {
      retryButton.hidden = true;
      forfeitButton.hidden = true;
      void invoke(command);
    });
  }
  byId("stop-tournament").addEventListener("click", async () => {
    const lost = "Stop the tournament? The match in progress is lost. You can continue later with the rest.";
    if (await askFirst(lost, "Stop tournament")) void stopMatch();
  });
  continueButton.addEventListener("click", () => {
    void run("continue_tournament", { id: report?.id }, byId("game-error"));
  });
  byId("close-tournament").addEventListener("click", showHome);
  nav.register("tournament", () => (report ? showReport() : showHome()));
}
