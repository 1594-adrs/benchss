import { type Variant, checkVariant } from "./api";
import * as board from "./board";
import { byId, make } from "./dom";

export interface VariantPicker {
  element: HTMLElement;
  /** Checks the choice and shows its start position on the board. */
  refresh(): Promise<void>;
  /** The chosen variant as JSON, or `null` for standard chess; throws if the choice is not usable. */
  json(): string | null;
}

/** Shows the new pieces of a variant under the board and teaches the board their names. */
export function showPieces(pieces: Variant["pieces"]) {
  board.setPieceNames(Object.fromEntries(pieces.map(({ letter, name }) => [letter, name])));
  byId("pieces").replaceChildren(
    ...pieces.map(({ letter, name, about }) => {
      const entry = make("div");
      const term = make("dt");
      term.append(board.piece(letter.toUpperCase()), name);
      entry.append(term, make("dd", "", about));
      return entry;
    }),
  );
}

export function variantPicker(showError: (text: string) => void): VariantPicker {
  const copy = byId<HTMLTemplateElement>("variant-template").content.cloneNode(true) as DocumentFragment;
  const element = copy.querySelector(".variant") as HTMLElement;
  const choice = element.querySelector("select") as HTMLSelectElement;
  const fileLabel = element.querySelector(".variant-file") as HTMLElement;
  const fileInput = fileLabel.querySelector("input") as HTMLInputElement;
  let chosen: string | null = null;

  async function refresh() {
    fileLabel.hidden = choice.value === "standard";
    const file = fileInput.files?.[0];
    showError("");
    try {
      const wanted = choice.value === "file" && file ? await file.text() : null;
      const { fen, pieces } = await checkVariant(wanted);
      chosen = wanted;
      showPieces(pieces);
      board.show(fen);
    } catch (reason) {
      chosen = null;
      fileInput.value = "";
      showError(`This variant file cannot be used: ${reason}`);
    }
  }

  function json() {
    if (choice.value === "file" && !chosen) {
      throw "Choose a variant file, or switch the rules to standard chess.";
    }
    return chosen;
  }

  choice.addEventListener("change", () => void refresh());
  fileInput.addEventListener("change", () => void refresh());
  return { element, refresh, json };
}
