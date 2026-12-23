import "./editor.css";
import { invoke } from "@tauri-apps/api/core";
import { checkVariant } from "./api";
import * as board from "./board";
import { byId, make } from "./dom";
import * as nav from "./nav";
import { showNames } from "./players";
import { listVariants, readVariant, showPieces } from "./variant";

interface Piece {
  letter: string;
  name: string;
  betza: string;
  description: string | null;
}

interface Placed {
  piece: Piece;
  white: boolean;
}

interface VariantJson {
  name: string;
  pieces: Piece[];
  start_fen: string;
  promotion: string[];
}

const EXAMPLES: [betza: string, text: string][] = [
  ["BN", "Bishop or knight (archbishop)"],
  ["RN", "Rook or knight (chancellor)"],
  ["QN", "Queen or knight (amazon)"],
  ["K", "One square in any direction"],
  ["W", "One square straight"],
  ["F", "One square diagonally"],
  ["D", "Jumps two squares straight"],
  ["A", "Jumps two squares diagonally"],
  ["C", "Long knight jump, 3 and 1 (camel)"],
  ["Z", "Long knight jump, 3 and 2 (zebra)"],
  ["R3", "Rook, up to three squares"],
  ["NN", "Knight jumps repeated in a line"],
  ["nN", "Knight that can be blocked (horse)"],
  ["fRbB", "Rook forward, bishop backward"],
  ["mRcB", "Moves like a rook, captures like a bishop"],
  ["mRcpR", "Rook that captures over a piece (cannon)"],
  ["gRgB", "Jumps over a piece, lands behind it (grasshopper)"],
];
const STANDARD: Piece[] = [..."kqrbnp"].map((letter) => ({ letter, name: "", betza: "", description: null }));
const NEW_LETTERS = [..."abcdefghijklmnopqrstuvwxyz"].filter((letter) => !"kqrbnp".includes(letter));
const WHITE_PAWN: Placed = { piece: STANDARD.at(-1) as Piece, white: true };
const NO_COUNTERS = "- 0 1";

const form = byId<HTMLFormElement>("draft");
const nameInput = form.elements.namedItem("name") as HTMLInputElement;
const side = form.elements.namedItem("side") as HTMLSelectElement;
const castling = [...form.querySelectorAll<HTMLInputElement>('[name="castling"]')];
const cards = byId("new-pieces");
const addButton = byId<HTMLButtonElement>("add-piece");
const saveButton = byId<HTMLButtonElement>("save-variant");
const error = byId("draft-error");
const saved = byId("draft-saved");
const dialog = byId<HTMLDialogElement>("confirm");

let pieces: Piece[] = [];
let squares = new Map<string, Placed>();
let promotion: Piece[] = [];
let brush: Placed | null = WHITE_PAWN;
let counters = NO_COUNTERS;
let loaded = false;
let unsaved = false;
let latest = 0;

const symbol = ({ piece, white }: Placed) => (white ? piece.letter.toUpperCase() : piece.letter);

function fen(): string {
  const rows = [..."87654321"].map((rank) => {
    const row = [..."abcdefgh"].map((file) => {
      const placed = squares.get(file + rank);
      return placed ? symbol(placed) : "1";
    });
    return row.join("").replace(/1+/g, (empty) => String(empty.length));
  });
  const rights = castling.filter(({ checked }) => checked).map(({ value }) => value).join("");
  return `${rows.join("/")} ${side.value} ${rights || "-"} ${counters}`;
}

function toJson(): string {
  const variant: VariantJson = {
    name: nameInput.value,
    pieces,
    start_fen: fen(),
    promotion: promotion.map(({ letter }) => letter),
  };
  return JSON.stringify(variant);
}

async function check() {
  const ticket = ++latest;
  let problem = "";
  try {
    await checkVariant(toJson());
  } catch (reason) {
    problem = String(reason);
  }
  if (ticket !== latest) return;
  error.textContent = problem;
  saveButton.disabled = !!problem;
}

function changed() {
  unsaved = true;
  saved.textContent = "";
  board.show(fen());
  void check();
}

function place(square: string) {
  if (brush) squares.set(square, brush);
  else squares.delete(square);
  counters = NO_COUNTERS;
  changed();
}

function brushChoice(choice: Placed | null, content: HTMLElement, label: string): HTMLElement {
  const radio = make("input");
  radio.type = "radio";
  radio.name = "brush";
  radio.checked = choice?.piece === brush?.piece && choice?.white === brush?.white;
  radio.setAttribute("aria-label", label);
  radio.addEventListener("change", () => (brush = choice));
  const choiceLabel = make("label");
  choiceLabel.title = label;
  choiceLabel.append(radio, content);
  return choiceLabel;
}

/** Shows the pieces again wherever they are offered, after one is added, removed or renamed. */
function offerPieces() {
  const all = [...STANDARD, ...pieces];
  showPieces([]);
  board.setPieceNames(Object.fromEntries(pieces.map(({ letter, name }) => [letter, name])));
  const sides = [true, false].map((white) => {
    const row = make("div");
    row.append(...all.map((piece) => {
      const letter = symbol({ piece, white });
      return brushChoice({ piece, white }, board.piece(letter), board.pieceName(letter));
    }));
    return row;
  });
  sides[1]?.append(brushChoice(null, make("span", "erase", "Erase"), "erase"));
  byId("tray").querySelector(".brushes")?.replaceChildren(...sides);

  const legend = byId("promotes").querySelector("legend") as HTMLElement;
  const choices = all.filter(({ letter }) => letter !== "k" && letter !== "p").map((piece) => {
    const box = make("input");
    box.type = "checkbox";
    box.checked = promotion.includes(piece);
    box.addEventListener("change", () => {
      promotion = box.checked ? [...promotion, piece] : promotion.filter((other) => other !== piece);
      changed();
    });
    const label = make("label", "check");
    label.append(box, board.pieceName(piece.letter).replace("black ", ""));
    return label;
  });
  byId("promotes").replaceChildren(legend, ...choices);

  const used = new Set(pieces.map(({ letter }) => letter));
  cards.querySelectorAll<HTMLSelectElement>('[data-field="letter"]').forEach((select) => {
    for (const option of select.options) option.disabled = !option.selected && used.has(option.value);
  });
  addButton.disabled = used.size === NEW_LETTERS.length;
}

function drawReach(target: HTMLElement, reached: string[]) {
  target.replaceChildren(
    ...[..."87654321"].flatMap((rank, row) =>
      [..."abcdefgh"].map((file, column) => {
        const square = file + rank;
        const kind = square === "d4" ? " from" : reached.includes(square) ? " reached" : "";
        return make("span", ((row + column) % 2 ? "dark" : "light") + kind);
      }),
    ),
  );
  target.setAttribute(
    "aria-label",
    reached.length ? `From d4 it moves to ${reached.join(", ")}` : "From d4 it has no moves",
  );
}

function card(piece: Piece): HTMLElement {
  const copy = byId<HTMLTemplateElement>("piece-template").content.cloneNode(true) as DocumentFragment;
  const element = copy.querySelector("fieldset") as HTMLFieldSetElement;
  const field = (name: keyof Piece) =>
    element.querySelector(`[data-field="${name}"]`) as HTMLInputElement | HTMLSelectElement;
  const examples = element.querySelector(".examples") as HTMLSelectElement;
  const problem = element.querySelector(".error") as HTMLElement;
  const caption = element.querySelector("figcaption") as HTMLElement;
  const reach = element.querySelector(".reach") as HTMLElement;
  let latestReach = 0;

  async function showReach() {
    const ticket = ++latestReach;
    let reached: string[] = [];
    let reason = "";
    try {
      reached = await invoke<string[]>("piece_reach", { betza: piece.betza });
    } catch (thrown) {
      reason = String(thrown);
    }
    if (ticket !== latestReach) return;
    problem.textContent = reason;
    caption.textContent = reached.length || reason ? "From d4, empty board" : "No moves on an empty board";
    drawReach(reach, reached);
  }

  function setBetza(betza: string) {
    piece.betza = betza;
    examples.value = EXAMPLES.some(([example]) => example === betza) ? betza : "";
    void showReach();
  }

  (field("letter") as HTMLSelectElement).append(...NEW_LETTERS.map((letter) => new Option(letter.toUpperCase(), letter)));
  examples.append(...EXAMPLES.map(([betza, text]) => new Option(`${text}: ${betza}`, betza)));
  field("letter").value = piece.letter;
  field("name").value = piece.name;
  field("betza").value = piece.betza;
  field("description").value = piece.description ?? "";
  element.setAttribute("aria-label", "New piece");
  setBetza(piece.betza);

  field("letter").addEventListener("change", () => {
    piece.letter = field("letter").value;
    offerPieces();
    changed();
  });
  field("name").addEventListener("input", () => {
    piece.name = field("name").value;
    offerPieces();
    changed();
  });
  field("betza").addEventListener("input", () => {
    setBetza(field("betza").value);
    changed();
  });
  examples.addEventListener("change", () => {
    if (!examples.value) return;
    field("betza").value = examples.value;
    setBetza(examples.value);
    changed();
  });
  field("description").addEventListener("input", () => {
    piece.description = field("description").value || null;
    changed();
  });
  element.querySelector(".remove")?.addEventListener("click", () => {
    pieces = pieces.filter((other) => other !== piece);
    promotion = promotion.filter((other) => other !== piece);
    for (const [square, placed] of squares) if (placed.piece === piece) squares.delete(square);
    if (brush?.piece === piece) brush = WHITE_PAWN;
    counters = NO_COUNTERS;
    element.remove();
    offerPieces();
    changed();
    addButton.focus();
  });
  return element;
}

function addPiece() {
  const letter = NEW_LETTERS.find((free) => !pieces.some((piece) => piece.letter === free));
  if (!letter) return;
  const piece: Piece = { letter, name: `Piece ${letter.toUpperCase()}`, betza: "BN", description: null };
  pieces.push(piece);
  brush = { piece, white: true };
  const added = card(piece);
  cards.append(added);
  offerPieces();
  changed();
  added.querySelector<HTMLInputElement>('[data-field="name"]')?.select();
}

function load(variant: VariantJson) {
  const [, toMove = "w", rights = "-", ...rest] = variant.start_fen.split(" ");
  pieces = variant.pieces;
  const byLetter = new Map([...STANDARD, ...pieces].map((piece) => [piece.letter, piece]));
  squares = new Map();
  for (const [square, letter] of board.readFen(variant.start_fen)) {
    const piece = byLetter.get(letter.toLowerCase());
    if (piece) squares.set(square, { piece, white: letter !== letter.toLowerCase() });
  }
  promotion = variant.promotion.flatMap((letter) => byLetter.get(letter) ?? []);
  brush = WHITE_PAWN;
  counters = rest.join(" ");
  nameInput.value = variant.name;
  side.value = toMove;
  for (const box of castling) box.checked = rights.includes(box.value);
  cards.replaceChildren(...pieces.map(card));
  offerPieces();
  changed();
  unsaved = false;
}

async function startNew() {
  const { fen: start_fen } = await checkVariant(null);
  load({ name: "my-variant", pieces: [], start_fen, promotion: ["q", "r", "b", "n"] });
}

function askFirst(text: string, action: string): Promise<boolean> {
  byId("confirm-text").textContent = text;
  (dialog.querySelector(".primary") as HTMLElement).textContent = action;
  dialog.returnValue = "";
  dialog.showModal();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "yes"), { once: true });
  });
}

const mayDiscard = async () =>
  !unsaved || askFirst(`Discard the unsaved changes to "${nameInput.value}"?`, "Discard changes");

/** Runs what a button asked for and shows why it failed, if it did. */
async function attempt(action: () => Promise<void>) {
  try {
    await action();
  } catch (reason) {
    error.textContent = String(reason);
  }
}

async function edit(name: string) {
  if (await mayDiscard()) load(JSON.parse(await readVariant(name)));
}

async function remove(name: string) {
  if (!(await askFirst(`Delete the saved variant "${name}"? This cannot be undone.`, "Delete variant"))) return;
  await invoke("delete_variant", { name });
  if (name === nameInput.value) unsaved = true;
  await listSaved();
  byId("new-variant").focus();
}

async function listSaved() {
  const variants = await listVariants();
  const entries = variants.map(({ name, error: problem }) => {
    const entry = make("li");
    const editButton = make("button", "", "Edit");
    const deleteButton = make("button", "", "Delete");
    editButton.disabled = !!problem;
    for (const button of [editButton, deleteButton]) {
      button.type = "button";
      button.setAttribute("aria-label", `${button.textContent} ${name}`);
    }
    editButton.addEventListener("click", () => void attempt(() => edit(name)));
    deleteButton.addEventListener("click", () => void attempt(() => remove(name)));
    entry.append(make("span", "name", name), editButton, deleteButton);
    if (problem) entry.append(make("p", "error", `This file cannot be used: ${problem}`));
    return entry;
  });
  byId("saved-variants").replaceChildren(
    ...(entries.length ? entries : [make("li", "hint", "No saved variants yet.")]),
  );
}

async function save() {
  const json = toJson();
  const name = nameInput.value;
  let path = await invoke<string | null>("save_variant", { json, overwrite: false });
  if (!path) {
    if (!(await askFirst(`Replace the saved variant "${name}"?`, "Replace variant"))) return;
    path = await invoke<string | null>("save_variant", { json, overwrite: true });
  }
  if (json === toJson()) unsaved = false;
  saved.textContent = `Saved in ${path}. Choose it under Rules to play it.`;
  await listSaved();
}

function show() {
  showNames();
  board.compose(place);
  if (loaded) {
    offerPieces();
    board.show(fen());
  } else {
    loaded = true;
    void attempt(startNew);
  }
  void attempt(listSaved);
}

export function initEditor() {
  nameInput.addEventListener("input", changed);
  side.addEventListener("change", () => {
    counters = NO_COUNTERS;
    changed();
  });
  for (const box of castling) box.addEventListener("change", changed);
  addButton.addEventListener("click", addPiece);
  byId("new-variant").addEventListener("click", () =>
    void attempt(async () => {
      if (await mayDiscard()) await startNew();
    }));
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    void attempt(save);
  });
  nav.register("editor", show);
}
