import type { MatchResult } from "./api";
import { other } from "./players";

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
