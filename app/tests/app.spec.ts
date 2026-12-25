import { type Page, expect, test } from "@playwright/test";

const START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const AFTER_E4 = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
const AFTER_E5 = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";
const STARTED = { Started: { variant_json: "{}", start_fen: START, white: "Ann", black: "Bot" } };
const SAVED = {
  file: "1798000000000.json",
  summary: { white: "Ann", black: "Bot", variant: "standard", result: null, plies: 2 },
};
const RECORD = {
  events: [
    STARTED,
    { TurnStarted: { color: "White", ply: 0 } },
    { Moved: { color: "White", mv: "e2e4", fen: AFTER_E4, ms: 1200 } },
    { TurnStarted: { color: "Black", ply: 1 } },
    { Said: { color: "Black", text: "I mirror it." } },
    { Moved: { color: "Black", mv: "e7e5", fen: AFTER_E5, ms: 3400 } },
  ],
};

/** Opens the app with a stand-in for its Rust side, which answers each command with a fixed value. */
async function open(page: Page) {
  await page.clock.install();
  await page.addInitScript((answers) => {
    const callbacks: ((message: unknown) => void)[] = [];
    const calls: unknown[] = [];
    let sent = 0;
    let channel = 0;
    Object.assign(window, {
      calls,
      send: (message: unknown) => callbacks[channel]?.({ index: sent++, message }),
      __TAURI_INTERNALS__: {
        transformCallback: (callback: (message: unknown) => void) => callbacks.push(callback) - 1,
        unregisterCallback() {},
        async invoke(command: string, args: Record<string, unknown>) {
          calls.push([command, args]);
          if (command === "start_match") channel = (args.messages as { id: number }).id;
          if (command === "notation") return (args.moves as string[]).map((mv) => ({ san: mv.slice(2), check: false }));
          return answers[command] ?? null;
        },
      },
    });
  }, {
    check_variant: { name: "standard", fen: START, pieces: [] },
    list_variants: [],
    list_tournaments: [],
    list_matches: [SAVED],
    open_match: RECORD,
  } as Record<string, unknown>);
  await page.goto("/");
}

const send = (page: Page, message: unknown) =>
  page.evaluate((sent) => (window as unknown as { send(message: unknown): void }).send(sent), message);
const event = (page: Page, sent: unknown) => send(page, { kind: "event", event: sent });

async function start(page: Page, white: string, black: string) {
  for (const [side, kind] of [["white", white], ["black", black]]) {
    await page.locator(`[name="${side}.kind"][value="${kind}"]`).check({ force: true });
  }
  await page.locator("#start").click();
  await expect(page.locator("#game")).toBeVisible();
  await event(page, STARTED);
  await event(page, { TurnStarted: { color: "White", ply: 0 } });
}

test("a person plays a match to its end", async ({ page }) => {
  await open(page);
  await start(page, "human", "llm");
  await send(page, { kind: "your_turn", color: "White", legal: ["e2e3", "e2e4"] });
  await expect(page.locator("#status")).toHaveText("Your turn");
  await page.locator('[data-square="e2"]').click();
  await page.locator('[data-square="e4"]').click();
  const calls = await page.evaluate(() => (window as unknown as { calls: unknown[] }).calls);
  expect(calls).toContainEqual(["play_move", { color: "White", mv: "e2e4" }]);

  await event(page, { Moved: { color: "White", mv: "e2e4", fen: AFTER_E4, ms: 1200 } });
  await event(page, { TurnStarted: { color: "Black", ply: 1 } });
  await expect(page.locator("#status")).toHaveText("Bot is thinking");
  await event(page, { Ended: { result: { Forfeit: { loser: "Black", reason: "Timeout" } } } });
  await expect(page.locator("#status")).toHaveText("White wins. Black ran out of time");
  await send(page, { kind: "saved", path: "C:\\matches\\1.json" });
  await expect(page.locator("#detail")).toHaveText("1 move. Saved.");
});

test("a failed request does not run the clock of a model", async ({ page }) => {
  await open(page);
  await start(page, "llm", "human");
  const clock = page.locator(".clock.on");
  await page.clock.runFor(10_000);
  await expect(clock).toHaveText("0:10 of 2:00");
  await event(page, { Said: { color: "White", text: "Let me look." } });
  await page.clock.runFor(30_000);
  await expect(clock).toHaveText("0:40 of 2:00");

  // The bar follows the real time, not that of the test.
  const bar = page.locator("#turn-time i");
  await bar.evaluate((fill) => fill.getAnimations().forEach((animation) => (animation.currentTime = 40_000)));
  const retrying = { Retrying: { color: "White", error: "502", ms: 4000 } };
  await event(page, retrying);
  const spent = await bar.evaluate((fill) => Number(fill.getAnimations()[0]?.currentTime));
  expect(spent).toBeGreaterThan(9000);
  expect(spent).toBeLessThan(15_000);
  await page.clock.runFor(4000);
  await expect(clock).toHaveText("0:10 of 2:00");
  await page.clock.runFor(20_000);
  await event(page, retrying);
  await page.clock.runFor(9000);
  await expect(clock).toHaveText("0:15 of 2:00");
});

test("only the wait of Claude Code is taken off its clock", async ({ page }) => {
  await open(page);
  await start(page, "claude_code", "human");
  await page.clock.runFor(10_000);
  await event(page, { Retrying: { color: "White", error: "529 overloaded", ms: 4000 } });
  await page.clock.runFor(9000);
  await expect(page.locator(".clock.on")).toHaveText("0:15 of 2:00");
});

test("a saved match is read move by move", async ({ page }) => {
  await open(page);
  await page.locator('[data-open="library"]').click();
  await page.locator(`[data-file="${SAVED.file}"]`).click();
  await expect(page.locator("#status")).toHaveText("Ann against Bot");
  await expect(page.locator("#moves button")).toHaveText([/^e4/, /^e5/]);
  await expect(page.locator("#thinking")).toContainText("I mirror it.");
  await page.keyboard.press("ArrowLeft");
  await expect(page.locator('[data-square="e7"]')).toHaveAttribute("aria-label", "e7, black pawn");
  await page.keyboard.press("Home");
  await expect(page.locator('[data-square="e2"]')).toHaveAttribute("aria-label", "e2, white pawn");
});
