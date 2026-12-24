import { invoke } from "@tauri-apps/api/core";
import { type Variant, checkVariant } from "./api";
import * as board from "./board";
import { byId, make } from "./dom";

const SAVED = "saved:";

export interface VariantPicker {
  element: HTMLElement;
  /** Checks the choice and shows its start position on the board. */
  refresh(): Promise<void>;
  /** The chosen variant as JSON, or `null` for standard chess; throws if the choice is not usable. */
  json(): string | null;
}

export interface SavedVariant {
  name: string;
  error: string | null;
}

export const listVariants = () => invoke<SavedVariant[]>("list_variants");
export const readVariant = (name: string) => invoke<string>("read_variant", { name });

/** Teaches the board the new pieces of a variant and explains them, under the board or beside a match. */
export function showPieces(pieces: Variant["pieces"]) {
  board.setPieces(pieces);
  for (const place of document.querySelectorAll(".new-ones")) {
    place.replaceChildren(
      ...pieces.map(({ letter, name, about }) => {
        const entry = make("div");
        const term = make("dt");
        term.append(board.piece(letter.toUpperCase()), `${name} (${letter.toUpperCase()})`);
        entry.append(term, make("dd", "", about));
        return entry;
      }),
    );
  }
  byId("game-pieces").hidden = !pieces.length;
}

export function variantPicker(showError: (text: string) => void): VariantPicker {
  const copy = byId<HTMLTemplateElement>("variant-template").content.cloneNode(true) as DocumentFragment;
  const element = copy.querySelector(".variant") as HTMLElement;
  const choice = element.querySelector("select") as HTMLSelectElement;
  const saved = choice.querySelector("optgroup") as HTMLOptGroupElement;
  const fileLabel = element.querySelector(".variant-file") as HTMLElement;
  const fileInput = fileLabel.querySelector("input") as HTMLInputElement;
  let chosen: string | null = null;
  let latest = 0;

  async function listSaved() {
    const usable = (await listVariants()).filter(({ error }) => !error);
    const wanted = choice.value;
    saved.replaceChildren(...usable.map(({ name }) => new Option(name, SAVED + name)));
    saved.hidden = !usable.length;
    choice.value = wanted;
    if (!choice.value) choice.value = "standard";
  }

  async function wantedJson(): Promise<string | null> {
    if (choice.value.startsWith(SAVED)) return readVariant(choice.value.slice(SAVED.length));
    const file = fileInput.files?.[0];
    return choice.value === "file" && file ? file.text() : null;
  }

  async function refresh() {
    const ticket = ++latest;
    chosen = null;
    showError("");
    fileLabel.hidden = choice.value !== "file";
    try {
      await listSaved();
      const wanted = await wantedJson();
      const { fen, pieces } = await checkVariant(wanted);
      if (ticket !== latest) return;
      chosen = wanted;
      if (!element.checkVisibility()) return;
      showPieces(pieces);
      board.show(fen);
    } catch (reason) {
      if (ticket !== latest) return;
      fileInput.value = "";
      showError(`This variant file cannot be used: ${reason}`);
    }
  }

  function json() {
    if (choice.value !== "standard" && !chosen) {
      throw "Choose a variant file, or switch the rules to standard chess.";
    }
    return chosen;
  }

  choice.addEventListener("change", () => void refresh());
  fileInput.addEventListener("change", () => void refresh());
  return { element, refresh, json };
}
