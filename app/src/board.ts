import type { Color } from "./api";
import { byId, make } from "./dom";
import sprite from "./pieces.svg?raw";

const NAMES: Record<string, string> = {
  k: "king", q: "queen", r: "rook", b: "bishop", n: "knight", p: "pawn",
};

const SVG = "http://www.w3.org/2000/svg";
const DRAG_START = 5;
const GLIDE_MS = 180;
/** Piece size as a share of the board's width, as in the `#board button` rule. */
const PIECE_SIZE = 0.1175;
/** Standard pieces that can share a drawing, in the order they are drawn. */
const BASES = "QRBKN";

document.body.append(new DOMParser().parseFromString(sprite, "image/svg+xml").documentElement);

const root = byId("board");
const dialog = byId<HTMLDialogElement>("promotion");

let fen = "";
let bottom: Color = "White";
let last: string[] = [];
let check = false;
let gliding: { from: string; to: string; start: number }[] = [];
/** The move the user has just made by dragging, which needs no animation. */
let dropped = "";
let legal: string[] = [];
let selected = "";
let onMove: (mv: string) => void = () => {};
let onSquare: ((square: string) => void) | null = null;
let drag: { id: number; from: string; x: number; y: number; ghost: HTMLElement | null } | null = null;
let dragged = false;
/** The new pieces of the variant; `shape` has the standard pieces that draw it, if any. */
let extra: Record<string, { name: string; shape: string }> = {};

/** Teaches the board the new pieces. Two standard movements together, such as BN, are drawn as those pieces. */
export function setPieces(pieces: { letter: string; name: string; betza: string }[]) {
  extra = {};
  const used = new Set<string>();
  for (const { letter, name, betza } of pieces) {
    const drawable = /^([KQRBN])(?!\1)[KQRBN]$|^NN$/.test(betza);
    const shape = [...betza].sort((a, b) => BASES.indexOf(a) - BASES.indexOf(b)).join("").toLowerCase();
    extra[letter] = { name, shape: drawable && !used.has(shape) ? shape : "" };
    used.add(shape);
  }
}

export function show(newFen: string, move = "", { check: checked = false, animate = false } = {}) {
  endDrag();
  closePromotion();
  fen = newFen;
  last = move ? [move.slice(0, 2), move.slice(2, 4)] : [];
  legal = [];
  selected = "";
  check = checked;
  gliding = [];
  if (animate && move && move.slice(0, 4) !== dropped) glide(move);
  dropped = "";
  render();
}

/** Marks the king of the side to move. */
export function markCheck(on: boolean) {
  check = on;
  root.querySelector(".check")?.classList.remove("check");
  const king = on && checkedKing(readFen(fen));
  if (king) root.querySelector(`[data-square="${king}"]`)?.classList.add("check");
}

function checkedKing(pieces: Map<string, string>): string | undefined {
  const symbol = fen.split(" ")[1] === "b" ? "k" : "K";
  return [...pieces].find(([, piece]) => piece === symbol)?.[0];
}

function glide(move: string) {
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const [from, to] = [move.slice(0, 2), move.slice(2, 4)];
  const start = performance.now();
  gliding.push({ from, to, start });
  const castles = readFen(fen).get(to)?.toLowerCase() === "k" && ["e1g1", "e1c1", "e8g8", "e8c8"].includes(from + to);
  if (!castles) return;
  const rank = to.charAt(1);
  const [corner, beside] = to.startsWith("g") ? ["h", "f"] : ["a", "d"];
  gliding.push({ from: corner + rank, to: beside + rank, start });
}

/** Continues the animations on the squares that render() has just replaced. */
function resumeGliding() {
  const now = performance.now();
  gliding = gliding.filter(({ start }) => now - start < GLIDE_MS);
  for (const { from, to, start } of gliding) {
    const [origin, target] = [from, to].map((square) => root.querySelector<HTMLElement>(`[data-square="${square}"]`));
    const moved = target?.querySelector(".piece");
    if (!origin || !target || !moved) continue;
    const [a, b] = [origin.getBoundingClientRect(), target.getBoundingClientRect()];
    target.style.zIndex = "2";
    const animation = moved.animate(
      { translate: [`${a.x - b.x}px ${a.y - b.y}px`, "0 0"] },
      { duration: GLIDE_MS, easing: "cubic-bezier(0.2, 0.7, 0.3, 1)" },
    );
    animation.currentTime = now - start;
    animation.onfinish = () => (target.style.zIndex = "");
  }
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
  return `${symbol === letter ? "black" : "white"} ${NAMES[letter] ?? extra[letter]?.name ?? letter}`;
}

export function piece(symbol: string): HTMLElement {
  const letter = symbol.toLowerCase();
  const side = symbol === letter ? "b" : "w";
  const shape = letter in NAMES ? letter : extra[letter]?.shape ?? "";
  const drawing = document.createElementNS(SVG, "svg");
  drawing.setAttribute("viewBox", "0 0 45 45");
  drawing.setAttribute("aria-hidden", "true");
  const use = (name: string, transform = "") => {
    const drawn = document.createElementNS(SVG, "use");
    drawn.setAttribute("href", `#piece-${side}${name}`);
    drawn.setAttribute("width", "45");
    drawn.setAttribute("height", "45");
    if (transform) drawn.setAttribute("transform", transform);
    drawing.append(drawn);
  };
  if (shape === "nn") {
    use("n", "rotate(180 22.5 22.5)");
  } else if (shape.length === 2) {
    use(shape.charAt(0), "translate(-3.5 -3) scale(0.74)");
    use(shape.charAt(1), "translate(13.5 13) scale(0.74)");
  } else if (shape) {
    use(shape);
  } else {
    use("new");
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
  const king = check && checkedKing(pieces);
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
        button.classList.toggle("check", square === king);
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
  resumeGliding();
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
  dropped = from + square;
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
    button.setAttribute("aria-label", NAMES[letter] ?? extra[letter]?.name ?? letter);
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
