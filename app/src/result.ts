import type { MatchResult } from "./api";
import { other } from "./players";

/** What White and Black scored; empty if the match has no result. */
export function points(result: MatchResult | null): string[] {
  if (!result || result === "Stopped") return [];
  const winner = "Rules" in result ? result.Rules.winner : other(result.Forfeit.loser);
  if (!winner) return ["½", "½"];
  return winner === "White" ? ["1", "0"] : ["0", "1"];
}

export function moves(plies: number): string {
  const whole = Math.ceil(plies / 2);
  return `${whole} ${whole === 1 ? "move" : "moves"}`;
}

export function describeResult(result: MatchResult): string {
  if (result === "Stopped") return "Match stopped.";
  if ("Rules" in result) {
    const { outcome, winner } = result.Rules;
    return winner ? `${winner} wins by ${outcome}.` : `Draw by ${outcome}.`;
  }
  const { loser, reason } = result.Forfeit;
  const why =
    reason === "NoMove" ? "ended the turn without a move"
    : reason === "ToolCalls" ? "used up its tool calls"
    : reason === "Timeout" ? "ran out of time"
    : reason.PlayerError === "resigned" ? "resigned"
    : `could not play: ${reason.PlayerError}`;
  return `${other(loser)} wins. ${loser} ${why}.`;
}
