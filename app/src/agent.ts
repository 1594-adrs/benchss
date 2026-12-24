import { invoke } from "@tauri-apps/api/core";
import { byId } from "./dom";

interface Connection {
  url: string;
  port: number;
  token: string;
  connected: boolean;
}

/** What the user gives to the agent to make it play; also in the setup of a saved match. */
const MESSAGE =
  "Play a chess match with the benchss tools. Call wait_for_turn, study the position, play with move, and repeat until the match is over. If your context is getting full, compact it and go on: wait_for_turn always gives you the rules and the current position. Use only the benchss tools and your own judgment: losing is fine.";

const key = (token: string) => `Authorization: Bearer ${token}`;

const AGENTS: Record<string, { how: string; text(connection: Connection): string }> = {
  opencode: {
    how: "Save this as opencode.json in an empty folder, then open OpenCode there.",
    text: ({ url, token }) => JSON.stringify({
      $schema: "https://opencode.ai/config.json",
      mcp: { benchss: { type: "remote", url, headers: { Authorization: `Bearer ${token}` }, oauth: false } },
    }, null, 2),
  },
  claude_code: {
    how: "Run this in an empty folder, then open Claude Code there.",
    text: ({ url, token }) => `claude mcp add --transport http benchss ${url} --header "${key(token)}"`,
  },
  antigravity: {
    how: "Run this once, then open Antigravity in an empty folder. Not tested in a full match yet.",
    text: ({ url, token }) => `agy mcp add --type http --header "${key(token)}" benchss ${url}`,
  },
  codex: {
    how: "Add this to .codex/config.toml in your user folder, then open Codex in an empty folder. Not tested in a full match yet.",
    text: ({ url, token }) =>
      `[mcp_servers.benchss]\nurl = "${url}"\nhttp_headers = { Authorization = "Bearer ${token}" }`,
  },
  other: {
    how: "Any agent that connects to MCP servers over HTTP can play. Give it this address and header.",
    text: ({ url, token }) => `${url}\n${key(token)}`,
  },
};

const POLL = 3000;

async function copy(button: HTMLButtonElement, text: string) {
  const label = button.dataset.label ?? (button.dataset.label = button.textContent ?? "");
  await navigator.clipboard.writeText(text).then(
    () => (button.textContent = "Copied"),
    () => (button.textContent = "Select the text and copy it"),
  );
  setTimeout(() => (button.textContent = label), 2000);
}

/** A button of the match in progress, for an agent that stopped. */
export function initMessageButton() {
  const button = byId<HTMLButtonElement>("copy-message");
  button.addEventListener("click", () => void copy(button, MESSAGE));
}

/** Fills the part of a player's form that connects an external agent; call the result when it shows or hides. */
export function agentGuide(element: HTMLElement, isShown: () => boolean): () => void {
  const find = <T extends HTMLElement>(name: string) => element.querySelector(`.${name}`) as T;
  const choice = find<HTMLSelectElement>("agent-choice");
  const port = find<HTMLInputElement>("agent-port");
  const state = find("agent-state");
  let connection: Connection | null = null;
  let timer = 0;
  find("agent-message").textContent = MESSAGE;

  function draw() {
    const agent = AGENTS[choice.value];
    if (!agent) return;
    find("agent-how").textContent = agent.how;
    find("agent-setup").textContent = connection ? agent.text(connection) : "";
  }

  function tell(text: string, connected = false) {
    // It is a live region: writing the same text again would be read again.
    if (state.textContent !== text) state.textContent = text;
    state.classList.toggle("connected", connected);
  }

  async function ask(moveTo: number | null = null) {
    clearTimeout(timer);
    if (!isShown()) return;
    try {
      connection = await invoke<Connection>("external_agent", { port: moveTo });
      if (document.activeElement !== port) port.value = String(connection.port);
      draw();
      tell(connection.connected ? "Your agent is connected." : "Your agent has not called yet.", connection.connected);
    } catch (reason) {
      tell(String(reason));
      if (moveTo) return;
    }
    clearTimeout(timer);
    timer = setTimeout(() => void ask(), POLL);
  }

  choice.addEventListener("change", draw);
  port.addEventListener("change", () => {
    if (port.checkValidity() && port.value) void ask(Number(port.value));
  });
  find("copy-setup").addEventListener("click", ({ currentTarget }) =>
    void copy(currentTarget as HTMLButtonElement, find("agent-setup").textContent ?? ""));
  find("copy-message").addEventListener("click", ({ currentTarget }) =>
    void copy(currentTarget as HTMLButtonElement, MESSAGE));
  return () => void ask();
}
