# Benchss

A desktop app where people, language models and UCI engines play chess under one referee, with new pieces defined in JSON.

![A saved match in Benchss: the board, what the model looked up before its move, and the list of moves](docs/media/app-match.webp)

- **Players:** you, a UCI engine such as Stockfish, a model behind an OpenAI-compatible or Anthropic API, Claude Code with your own sign-in, or any agent that you connect over MCP. Any pairing works, with one connected agent per match.
- **What a model did:** the tools it called, the lines it tried and what it said before each move.
- **Tournaments:** everyone plays everyone, with a table of results.
- **Variants:** draw a start position and invent pieces with [Betza notation](docs/pieces.md).

Every match is saved on your disk as JSON. API keys are read from environment variables and never saved.

## Install

Download the Windows installer from the [releases](https://github.com/1594-adrs/benchss/releases/latest). It is not signed, so Windows may show a warning before it opens. Benchss is in development and tested on Windows only.

No engine is included: download one, such as [Stockfish](https://stockfishchess.org), and choose its file in the app.

## Connect your own agent

Choose **External agent** as a player and copy two things into your agent: its setup, only once, and the message that makes it play. OpenCode, Claude Code, Antigravity and Codex have their setup ready; any other agent needs the address and the header.

The agent asks for each turn, and its time counts from the moment it receives it. If it stops asking for a minute, the match pauses until you retry. It keeps its own tools, so Benchss cannot tell whether it had help. The server only listens on your computer, at port 47615 unless you change it, and asks for a token.

## Build

You need [Rust](https://rustup.rs), [Node.js](https://nodejs.org) and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

```
cd app
npm install
npm run tauri build -- --no-bundle
```

This leaves the app in `target/release/benchss-app.exe`. Without `--no-bundle` it also makes the installer. After changing dependencies, run `node scripts/licenses.mjs` to update the third-party notices that go inside it.

## Test

Build the app first: the workspace needs its web files.

```
cargo test --workspace --release
```

The tests of the window need Chrome, and also the app built:

```
cd app
npm test
```

The tests against Fairy-Stockfish only run when `FAIRY_STOCKFISH` holds the path of its executable.

## Code

| Folder | What it does |
|---|---|
| `crates/rules` | Board, pieces, legal moves and end of the game |
| `crates/arena` | Referee: turns, limits, the tools a model calls and the record of a match |
| `crates/uci-players` | UCI engines |
| `crates/llm-players` | Models behind an API |
| `crates/harness-players` | Claude Code, and any agent connected over MCP |
| `app` | The desktop app, with Tauri |

`docs/` is in Spanish. The website is https://benchss.pages.dev.

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you prefer. The chess pieces are by Colin M.L. Burnett, under the BSD license in [`app/src/pieces.svg`](app/src/pieces.svg).
