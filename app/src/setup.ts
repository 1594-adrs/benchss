import type { MatchConfig } from "./api";
import { byId } from "./dom";
import { seatForm } from "./seat";
import { variantPicker } from "./variant";

const STORAGE = "setup";
const form = byId<HTMLFormElement>("setup");
const error = byId("setup-error");
const variant = variantPicker((text) => (error.textContent = text));
const white = seatForm("white", "White");
const black = seatForm("black", "Black");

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
    const input = form.elements.namedItem(name) as HTMLInputElement | null;
    if (!input) continue;
    if (typeof value === "boolean") input.checked = value;
    else input.value = value;
  }
}

export const showSetup = () => void variant.refresh();

export function initSetup(start: (config: MatchConfig) => Promise<void>) {
  form.querySelector(".rules")?.replaceWith(variant.element);
  form.querySelector(".seats")?.replaceWith(white.element, black.element);
  recall();
  white.refresh();
  black.refresh();
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const button = byId<HTMLButtonElement>("start");
    button.disabled = true;
    button.textContent = "Starting players";
    error.textContent = "";
    try {
      const config = { variant_json: variant.json(), white: white.read(), black: black.read() };
      remember();
      await start(config);
    } catch (reason) {
      error.textContent = String(reason);
    } finally {
      button.disabled = false;
      button.textContent = "Start match";
    }
  });
}
