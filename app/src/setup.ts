import { type MatchConfig, type SeatConfig, type Variant, checkVariant } from "./api";
import * as board from "./board";
import { byId, make } from "./dom";

const STORAGE = "setup";
const DEFAULTS: Record<string, [url: string, model: string, key: string]> = {
  anthropic: ["https://api.anthropic.com", "claude-opus-5-6", "ANTHROPIC_API_KEY"],
  open_ai: ["https://api.openai.com/v1", "", "OPENAI_API_KEY"],
  text: ["http://localhost:11434/v1", "", ""],
};

const form = byId<HTMLFormElement>("setup");
const error = byId("setup-error");
const variant = byId<HTMLSelectElement>("variant");
const variantFile = byId("variant-file");
const fileInput = variantFile.querySelector("input") as HTMLInputElement;
let variantJson: string | null = null;

type Field = HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement;
const field = (name: string) => form.elements.namedItem(name) as Field;

function showKinds() {
  for (const seat of ["white", "black"]) {
    const kind = field(`${seat}.kind`).value;
    for (const part of form.querySelectorAll<HTMLFieldSetElement>(
      `[data-seat="${seat}"] [data-kind]`,
    )) {
      const used = (part.dataset.kind ?? "").split(" ").includes(kind);
      part.hidden = !used;
      part.disabled = !used;
    }
  }
}

export async function showVariant(): Promise<void> {
  variantFile.hidden = variant.value === "standard";
  const file = fileInput.files?.[0];
  error.textContent = "";
  try {
    const wanted = variant.value === "file" && file ? await file.text() : null;
    const checked = await checkVariant(wanted);
    variantJson = wanted;
    describe(checked);
  } catch (reason) {
    variantJson = null;
    fileInput.value = "";
    error.textContent = `This variant file cannot be used: ${reason}`;
  }
}

function describe({ fen, pieces }: Variant) {
  board.setPieceNames(Object.fromEntries(pieces.map(({ letter, name }) => [letter, name])));
  board.show(fen);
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

function seat(name: string): SeatConfig {
  const text = (key: string) => field(`${name}.${key}`).value.trim();
  const number = (key: string) => Number(text(key));
  const optional = (key: string) => text(key) || null;
  const kind = text("kind");
  const limits = {
    tool_calls: number("tool_calls") || 1,
    simulations: number("simulations"),
    turn_seconds: kind === "human" ? null : number("turn_seconds") || null,
  };
  switch (kind) {
    case "uci": {
      const options = text("options").split("\n").filter((line) => line.trim()).map((line) => {
        const [option = "", ...value] = line.split("=");
        return [option.trim(), value.join("=").trim()];
      });
      const search = { [text("search")]: number("amount") };
      return { player: { kind, path: text("path"), options, search }, limits };
    }
    case "llm":
      return {
        player: {
          kind,
          protocol: text("protocol"),
          base_url: text("base_url"),
          model: text("model"),
          key_variable: optional("key_variable"),
          effort: optional("effort"),
          keep_history: (field(`${name}.keep_history`) as HTMLInputElement).checked,
        },
        limits,
      };
    case "claude_code":
      return {
        player: { kind, model: optional("claude_model"), effort: optional("effort") },
        limits,
      };
    default:
      return { player: { kind }, limits };
  }
}

function remember() {
  const values: Record<string, string | boolean> = {};
  for (const element of form.elements) {
    const input = element as HTMLInputElement;
    if (input.name) values[input.name] = input.type === "checkbox" ? input.checked : input.value;
  }
  localStorage.setItem(STORAGE, JSON.stringify(values));
}

function recall() {
  let values: Record<string, string | boolean> = {};
  try {
    values = JSON.parse(localStorage.getItem(STORAGE) ?? "{}");
  } catch {
    localStorage.removeItem(STORAGE);
  }
  for (const [name, value] of Object.entries(values)) {
    const input = field(name) as HTMLInputElement | null;
    if (!input) continue;
    if (typeof value === "boolean") input.checked = value;
    else input.value = value;
  }
}

export function initSetup(start: (config: MatchConfig) => Promise<void>) {
  recall();
  showKinds();
  void showVariant();
  variant.addEventListener("change", () => void showVariant());
  fileInput.addEventListener("change", () => void showVariant());
  form.addEventListener("change", ({ target }) => {
    const { name, value } = target as Field;
    if (name.endsWith(".kind")) showKinds();
    const defaults = name.endsWith(".protocol") && DEFAULTS[value];
    if (defaults) {
      const prefix = name.replace("protocol", "");
      field(`${prefix}base_url`).value = defaults[0];
      field(`${prefix}model`).value = defaults[1];
      field(`${prefix}key_variable`).value = defaults[2];
    }
  });
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (variant.value === "file" && !variantJson) {
      error.textContent = "Choose a variant file, or switch the rules to standard chess.";
      return;
    }
    const button = byId<HTMLButtonElement>("start");
    button.disabled = true;
    button.textContent = "Starting players";
    error.textContent = "";
    try {
      remember();
      await start({ variant_json: variantJson, white: seat("white"), black: seat("black") });
    } catch (reason) {
      error.textContent = String(reason);
    } finally {
      button.disabled = false;
      button.textContent = "Start match";
    }
  });
}
