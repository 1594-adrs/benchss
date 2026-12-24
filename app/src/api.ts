import { Channel, invoke } from "@tauri-apps/api/core";

export type Color = "White" | "Black";

export type MatchResult =
  | { Rules: { outcome: string; winner: Color | null } }
  | { Forfeit: { loser: Color; reason: "NoMove" | "ToolCalls" | "Timeout" | { PlayerError: string } } }
  | "Stopped";

export type MatchEvent =
  | { Started: { start_fen: string; white: string; black: string } }
  | { TurnStarted: { color: Color; ply: number } }
  | { ToolCalled: { color: Color; name: string; args: string; result: string } }
  | { Said: { color: Color; text: string } }
  | { Moved: { color: Color; mv: string; fen: string; ms: number | null } }
  | { Paused: { color: Color; error: string } }
  | { Resumed: { white: string; black: string } }
  | { Ended: { result: MatchResult } };

export type Message =
  | { kind: "event"; event: MatchEvent }
  | { kind: "your_turn"; color: Color; legal: string[] }
  | { kind: "saved"; path: string }
  | { kind: "unsaved"; message: string }
  | { kind: "failed"; message: string };

export interface SeatConfig {
  player: { kind: string } & Record<string, unknown>;
  limits: { tool_calls: number; simulations: number; turn_seconds: number | null };
}

export interface MatchConfig {
  variant_json: string | null;
  white: SeatConfig;
  black: SeatConfig;
}

export interface Variant {
  name: string;
  fen: string;
  pieces: { letter: string; name: string; about: string }[];
}

export const checkVariant = (json: string | null) => invoke<Variant>("check_variant", { json });

export function startMatch(config: MatchConfig, onMessage: (message: Message) => void) {
  return invoke<void>("start_match", { config, messages: new Channel(onMessage) });
}

export const playMove = (color: Color, mv: string) => invoke<void>("play_move", { color, mv });
export const resign = (color: Color) => invoke<void>("resign", { color });
export const stopMatch = () => invoke<void>("stop_match");
