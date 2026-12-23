import type { Color } from "./api";
import { byId, make } from "./dom";

const GLYPHS: Record<string, string> = { k: "♚", q: "♛", r: "♜", b: "♝", n: "♞", p: "♟" };
const NAMES: Record<string, string> = {
  k: "king", q: "queen", r: "rook", b: "bishop", n: "knight", p: "pawn",
};
const TEXT_STYLE = "\uFE0E";

const root = byId("board");
const dialog = byId<HTMLDialogElement>("promotion");

let fen = "";
let bottom: Color = "White";
let last: string[] = [];
let legal: string[] = [];
let selected = "";
let onMove: (mv: string) => void = () => {};
let extraNames: Record<string, string> = {};

export function setPieceNames(names: Record<string, string>) {
  extraNames = names;
}

export function show(newFen: string, move = "") {
  fen = newFen;
  last = move ? [move.slice(0, 2), move.slice(2, 4)] : [];
  legal = [];
  selected = "";
  render();
}

export function ask(moves: string[], answer: (mv: string) => void) {
  legal = moves;
  selected = "";
  onMove = answer;
  render();
}

export function orient(color: Color) {
  bottom = color;
  render();
}

export const orientation = () => bottom;

function piecesByField(): Map<string, string> {
  const pieces = new Map<string, string>();
  (fen.split(" ")[0] ?? "").split("/").forEach((row, index) => {
    let file = 0;
    for (const symbol of row) {
      if (/\d/.test(symbol)) {
        file += Number(symbol);
      } else {
        pieces.set("abcdefgh".charAt(file) + (8 - index), symbol);
        file += 1;
      }
    }
  });
  return pieces;
}

function pieceName(symbol: string): string {
  const letter = symbol.toLowerCase();
  return `${symbol === letter ? "black" : "white"} ${NAMES[letter] ?? extraNames[letter] ?? letter}`;
}

export function piece(symbol: string): HTMLElement {
  const letter = symbol.toLowerCase();
  const glyph = GLYPHS[letter];
  const side = symbol === letter ? "black" : "white";
  return make(
    "span",
    `piece ${side}${glyph ? "" : " token"}`,
    glyph ? glyph + TEXT_STYLE : letter.toUpperCase(),
  );
}

function render() {
  const focused = document.activeElement?.closest<HTMLElement>("#board button")?.dataset.square;
  const pieces = piecesByField();
  const targets = new Set(
    legal.filter((mv) => selected && mv.startsWith(selected)).map((mv) => mv.slice(2, 4)),
  );
  const files = [..."abcdefgh"];
  const ranks = [..."87654321"];
  if (bottom === "Black") {
    files.reverse();
    ranks.reverse();
  }
  root.replaceChildren(
    ...ranks.flatMap((rank, row) =>
      files.map((file, column) => {
        const square = file + rank;
        const symbol = pieces.get(square);
        const button = make("button", (row + column) % 2 ? "dark" : "light");
        button.type = "button";
        button.dataset.square = square;
        const label = [square, symbol ? pieceName(symbol) : "empty"];
        if (targets.has(square)) label.push("legal move");
        button.setAttribute("aria-label", label.join(", "));
        button.classList.toggle("last", last.includes(square));
        button.classList.toggle("target", targets.has(square));
        button.classList.toggle("taken", targets.has(square) && !!symbol);
        if (legal.length) button.setAttribute("aria-pressed", String(square === selected));
        if (column === 0) button.append(make("span", "rank", rank));
        if (row === 7) button.append(make("span", "file", file));
        if (symbol) button.append(piece(symbol));
        return button;
      }),
    ),
  );
  if (focused) root.querySelector<HTMLElement>(`[data-square="${focused}"]`)?.focus();
}

root.addEventListener("click", async (event) => {
  const square = (event.target as HTMLElement).closest<HTMLElement>("button")?.dataset.square;
  if (!square || !legal.length) return;
  const moves = selected ? legal.filter((mv) => mv.startsWith(selected + square)) : [];
  if (!moves.length) {
    const movable = square !== selected && legal.some((mv) => mv.startsWith(square));
    selected = movable ? square : "";
    render();
    return;
  }
  const mv = moves.length === 1 ? moves[0] : await promotion(moves);
  if (!mv || !legal.includes(mv)) return;
  legal = [];
  selected = "";
  render();
  onMove(mv);
});

function promotion(moves: string[]): Promise<string> {
  const white = moves[0]?.charAt(3) === "8";
  const choices = moves.map((mv) => {
    const letter = mv.charAt(4);
    const symbol = white ? letter.toUpperCase() : letter;
    const button = make("button");
    button.value = mv;
    button.setAttribute("aria-label", NAMES[letter] ?? extraNames[letter] ?? letter);
    button.append(piece(symbol));
    return button;
  });
  dialog.querySelector(".choices")?.replaceChildren(...choices);
  dialog.returnValue = "";
  dialog.showModal();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue), { once: true });
  });
}

export function closePromotion() {
  if (dialog.open) dialog.close("");
}
