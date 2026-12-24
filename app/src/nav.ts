import * as board from "./board";
import * as game from "./game";

const tabs = [...document.querySelectorAll<HTMLButtonElement>("[data-open]")];
const views = [...document.querySelectorAll<HTMLElement>("[data-view]")];
const shows: Record<string, () => void> = {};
let current = "";
let locked = false;

/** Sets what a section does each time it opens; it must fill the board and the names around it. */
export function register(name: string, show: () => void) {
  shows[name] = show;
}

export function open(name: string) {
  current = name;
  for (const view of views) view.hidden = view.dataset.view !== name;
  for (const tab of tabs) {
    if (tab.dataset.open === name) tab.setAttribute("aria-current", "page");
    else tab.removeAttribute("aria-current");
  }
  game.close();
  board.closePromotion();
  board.ask([], () => {});
  shows[name]?.();
}

/** Keeps the user in the current section while a match or a tournament runs. */
export function lock(on: boolean) {
  locked = on;
  for (const tab of tabs) tab.disabled = on && tab.dataset.open !== current;
}

for (const tab of tabs) {
  tab.addEventListener("click", () => {
    if (!locked) open(tab.dataset.open ?? "");
  });
}
