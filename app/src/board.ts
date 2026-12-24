import type { Color } from "./api";
import { byId, make } from "./dom";
import sprite from "./pieces.svg?raw";

const NAMES: Record<string, string> = {
  k: "king", q: "queen", r: "rook", b: "bishop", n: "knight", p: "pawn",
};

const SVG = "http://www.w3.org/2000/svg";
const DRAG_START = 5;
/** Piece size as a share of the board's width, as in the `#board button` rule. */
const PIECE_SIZE = 0.1175;

document.body.append(new DOMParser().parseFromString(sprite, "image/svg+xml").documentElement);

const root = byId("board");
const dialog = byId<HTMLDialogElement>("promotion");

let fen = "";
let bottom: Color = "White";
let last: string[] = [];
let legal: string[] = [];
let selected = "";
let onMove: (mv: string) => void = () => {};
let onSquare: ((square: string) => void) | null = null;
let drag: { id: number; from: string; x: number; y: number; ghost: HTMLElement | null } | null = null;
let dragged = false;
let extraNames: Record<string, string> = {};

export function setPieceNames(names: Record<string, string>) {
  extraNames = names;
}

export function show(newFen: string, move = "") {
  endDrag();
  closePromotion();
  fen = newFen;
  last = move ? [move.slice(0, 2), move.slice(2, 4)] : [];
  legal = [];
  selected = "";
  render();
}

export function ask(moves: string[], answer: (mv: string) => void) {
  endDrag();
  closePromotion();
  onSquare = null;
  legal = moves;
  selected = "";
  onMove = answer;
  render();
}

/** Reports every square the user picks, instead of moves, until the next `ask`. */
export function compose(pick: (square: string) => void) {
  onSquare = pick;
  render();
}

export function orient(color: Color) {
  endDrag();
  bottom = color;
  render();
}

export const orientation = () => bottom;

/** The pieces of a FEN by square, as FEN letters. */
export function readFen(fen: string): Map<string, string> {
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

export function pieceName(symbol: string): string {
  const letter = symbol.toLowerCase();
  return `${symbol === letter ? "black" : "white"} ${NAMES[letter] ?? extraNames[letter] ?? letter}`;
}

export function piece(symbol: string): HTMLElement {
  const letter = symbol.toLowerCase();
  const standard = letter in NAMES;
  const drawing = document.createElementNS(SVG, "svg");
  drawing.setAttribute("viewBox", "0 0 45 45");
  drawing.setAttribute("aria-hidden", "true");
  const shape = document.createElementNS(SVG, "use");
  shape.setAttribute("href", `#piece-${symbol === letter ? "b" : "w"}${standard ? letter : "new"}`);
  drawing.append(shape);
  if (!standard) {
    const mark = document.createElementNS(SVG, "text");
    mark.setAttribute("x", "22.5");
    mark.setAttribute("y", "29");
    mark.textContent = letter.toUpperCase();
    drawing.append(mark);
  }
  const drawn = make("span", `piece ${symbol === letter ? "black" : "white"}`);
  drawn.append(drawing);
  return drawn;
}

function render() {
  const focused = document.activeElement?.closest<HTMLElement>("#board button")?.dataset.square;
  const pieces = readFen(fen);
  const movable = new Set(legal.map((mv) => mv.slice(0, 2)));
  const targets = new Set(
    legal.filter((mv) => selected && mv.startsWith(selected)).map((mv) => mv.slice(2, 4)),
  );
  const files = [..."abcdefgh"];
  const ranks = [..."87654321"];
  if (bottom === "Black") {
    files.reverse();
    ranks.reverse();
  }
  root.classList.toggle("composing", !!onSquare);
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
        button.classList.toggle("left", last[0] === square);
        button.classList.toggle("target", targets.has(square));
        button.classList.toggle("taken", targets.has(square) && !!symbol);
        button.classList.toggle("movable", movable.has(square));
        button.classList.toggle("lifted", !!drag?.ghost && drag.from === square);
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

const squareOf = (element: Element | null) =>
  element?.closest<HTMLElement>("#board button")?.dataset.square ?? "";

root.addEventListener("click", (event) => {
  if (dragged && event.detail) return;
  const square = squareOf(event.target as Element);
  if (!square) return;
  if (onSquare) {
    onSquare(square);
    return;
  }
  if (!legal.length) return;
  const moves = selected ? legal.filter((mv) => mv.startsWith(selected + square)) : [];
  if (moves.length) {
    void choose(moves);
    return;
  }
  const movable = square !== selected && legal.some((mv) => mv.startsWith(square));
  selected = movable ? square : "";
  render();
});

async function choose(moves: string[]) {
  const asked = legal;
  const mv = moves.length === 1 ? moves[0] : await promotion(moves);
  if (!mv || legal !== asked) return;
  legal = [];
  selected = "";
  render();
  onMove(mv);
}

root.addEventListener("pointerdown", (event) => {
  if (!event.isPrimary) return;
  endDrag();
  dragged = false;
  const from = squareOf(event.target as Element);
  if (event.button !== 0 || !from || !legal.some((mv) => mv.startsWith(from))) return;
  drag = { id: event.pointerId, from, x: event.clientX, y: event.clientY, ghost: null };
});

window.addEventListener("pointermove", (event) => {
  if (drag?.id !== event.pointerId) return;
  if (!event.buttons) {
    putBack();
    return;
  }
  if (!drag.ghost) {
    if (Math.hypot(event.clientX - drag.x, event.clientY - drag.y) < DRAG_START) return;
    lift(drag);
  }
  if (drag.ghost) drag.ghost.style.translate = `${event.clientX}px ${event.clientY}px`;
});

window.addEventListener("pointerup", (event) => {
  if (drag?.id !== event.pointerId) return;
  if (!drag.ghost) {
    endDrag();
    return;
  }
  const { from } = drag;
  const square = squareOf(document.elementFromPoint(event.clientX, event.clientY));
  const moves = square ? legal.filter((mv) => mv.startsWith(from + square)) : [];
  if (!moves.length) {
    putBack(square === from);
    return;
  }
  endDrag();
  void choose(moves);
});

window.addEventListener("pointercancel", (event) => {
  if (drag?.id === event.pointerId) putBack();
});

root.addEventListener("contextmenu", (event) => {
  if (drag) event.preventDefault();
});

function lift(started: NonNullable<typeof drag>) {
  // The board takes the pointer because render() removes the button that had it.
  root.setPointerCapture(started.id);
  const ghost = make("div", "dragged");
  ghost.style.fontSize = `${root.clientWidth * PIECE_SIZE}px`;
  ghost.append(piece(readFen(fen).get(started.from) ?? ""));
  document.body.append(ghost);
  started.ghost = ghost;
  dragged = true;
  selected = started.from;
  render();
}

function endDrag() {
  drag?.ghost?.remove();
  drag = null;
  root.querySelector(".lifted")?.classList.remove("lifted");
}

/** Returns the dragged piece to its square, which stays selected if `keep`. */
function putBack(keep = false) {
  const ended = drag;
  if (!ended?.ghost) {
    endDrag();
    return;
  }
  ended.id = NaN;
  if (!keep) selected = "";
  render();
  const home = root.querySelector(`[data-square="${ended.from}"]`)?.getBoundingClientRect();
  if (!home || matchMedia("(prefers-reduced-motion: reduce)").matches) {
    endDrag();
    return;
  }
  const translate = `${home.x + home.width / 2}px ${home.y + home.height / 2}px`;
  ended.ghost.animate({ translate }, { duration: 160, easing: "ease-out" }).onfinish = () => {
    if (drag === ended) endDrag();
  };
}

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
