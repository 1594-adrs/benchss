import "./library.css";
import * as nav from "./nav";

export function initLibrary() {
  nav.register("library", () => {});
}
