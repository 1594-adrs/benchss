import { byId } from "./dom";

const dialog = byId<HTMLDialogElement>("confirm");

export function askFirst(text: string, action: string): Promise<boolean> {
  byId("confirm-text").textContent = text;
  (dialog.querySelector(".primary") as HTMLElement).textContent = action;
  dialog.returnValue = "";
  dialog.showModal();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "yes"), { once: true });
  });
}

/** Closes a question that no longer matters, as if the user had said no. */
export const dismiss = () => dialog.close("");
