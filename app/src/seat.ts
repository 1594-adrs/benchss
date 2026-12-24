import type { SeatConfig } from "./api";
import { byId } from "./dom";

const DEFAULTS: Record<string, [url: string, model: string, key: string]> = {
  anthropic: ["https://api.anthropic.com", "claude-opus-5-6", "ANTHROPIC_API_KEY"],
  open_ai: ["https://api.openai.com/v1", "", "OPENAI_API_KEY"],
  text: ["http://localhost:11434/v1", "", ""],
};

const VARIABLE_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;

type Field = HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement;

function host(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return "";
  }
}

export interface SeatForm {
  element: HTMLFieldSetElement;
  read(): SeatConfig;
  /** Shows the fields of the chosen player; call it after changing values from code. */
  refresh(): void;
}

/** A form for one player. Its fields are named `<prefix>.<field>`, such as `white.kind`. */
export function seatForm(prefix: string, title: string, { human = true } = {}): SeatForm {
  const copy = byId<HTMLTemplateElement>("seat-template").content.cloneNode(true) as DocumentFragment;
  const element = copy.querySelector("fieldset") as HTMLFieldSetElement;
  const legend = element.querySelector("legend") as HTMLElement;
  legend.textContent = title;
  for (const input of element.querySelectorAll<Field>("[name]")) input.name = `${prefix}.${input.name}`;
  const field = (name: string) => element.querySelector(`[name="${prefix}.${name}"]`) as Field;
  if (!human) element.querySelector('option[value="human"]')?.remove();
  let keyChosen = false;

  function refresh() {
    // A key pasted instead of a name must not stay in a hidden field, which is remembered.
    if (!VARIABLE_NAME.test(field("key_variable").value.trim())) field("key_variable").value = "";
    const kind = field("kind").value;
    for (const part of element.querySelectorAll<HTMLFieldSetElement>("[data-kind]")) {
      const used = (part.dataset.kind ?? "").split(" ").includes(kind);
      part.hidden = !used;
      part.disabled = !used;
    }
  }

  function read(): SeatConfig {
    const text = (key: string) => field(key).value.trim();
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
            keep_history: (field("keep_history") as HTMLInputElement).checked,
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

  element.addEventListener("change", ({ target }) => {
    if (target === field("kind")) refresh();
    const defaults = target === field("protocol") && DEFAULTS[field("protocol").value];
    if (defaults) {
      field("base_url").value = defaults[0];
      field("model").value = defaults[1];
      field("key_variable").value = defaults[2];
      keyChosen = false;
    }
    if (target === field("key_variable")) keyChosen = true;
    if (target === field("base_url") && !keyChosen) {
      const [url = "", , key] = DEFAULTS[field("protocol").value] ?? [];
      const moved = host(field("base_url").value) !== host(url);
      if (moved && field("key_variable").value.trim() === key) field("key_variable").value = "";
    }
  });
  refresh();
  return { element, read, refresh };
}
