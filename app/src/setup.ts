import type { MatchConfig, SavedMatch } from "./api";
import { piece } from "./board";
import { byId } from "./dom";
import { seatForm } from "./seat";
import { variantPicker } from "./variant";

const STORAGE = "setup";
const form = byId<HTMLFormElement>("setup");
const error = byId("setup-error");
const variant = variantPicker((text) => (error.textContent = text));
const white = seatForm("white", "White");
const black = seatForm("black", "Black");
const title = form.querySelector("h1") as HTMLElement;
const button = byId<HTMLButtonElement>("start");
let resuming = false;

const action = () => (resuming ? "Resume match" : "Start match");

function remember() {
  const values: Record<string, string | boolean> = {};
  for (const element of form.elements) {
    const input = element as HTMLInputElement;
    if (input.type === "radio" && !input.checked) continue;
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
  white.refresh();
  black.refresh();
}

/** Opens the form for a new match, or to choose who goes on with a saved one, whose rules are set. */
export function showSetup(saved: SavedMatch | null) {
  const resume = !!saved;
  // The players of a resumed match do not replace those of the next new one.
  if (resuming && !resume) recall();
  resuming = resume;
  if (saved?.seats) {
    white.fill(saved.seats.white);
    black.fill(saved.seats.black);
  }
  title.textContent = resume ? "Resume match" : "New match";
  button.textContent = action();
  variant.element.hidden = resume;
  error.textContent = "";
  if (!resume) void variant.refresh();
  white.refresh();
  black.refresh();
}

export function initSetup(start: (config: MatchConfig) => Promise<void>) {
  form.querySelector(".rules")?.replaceWith(variant.element);
  form.querySelector(".seats")?.append(white.element, black.element);
  white.element.querySelector("legend")?.prepend(piece("K"));
  black.element.querySelector("legend")?.prepend(piece("k"));
  recall();
  form.addEventListener("input", () => (error.textContent = ""));
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    button.disabled = true;
    button.textContent = "Starting players";
    error.textContent = "";
    try {
      const config = { variant_json: resuming ? null : variant.json(), white: white.read(), black: black.read() };
      await start(config);
      // Only now is it sure that no key was pasted instead of the name of its variable.
      if (!resuming) remember();
    } catch (reason) {
      error.textContent = String(reason);
    } finally {
      button.disabled = false;
      button.textContent = action();
    }
  });
}
