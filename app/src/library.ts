import type { MatchEvent } from "./api";
import "./library.css";
import * as nav from "./nav";

export function showRecord(events: MatchEvent[], back: () => void): void {
  void [events, back];
}

export function initLibrary() {
  nav.register("library", () => {});
}
