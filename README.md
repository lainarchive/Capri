# Capri

Capri is a local workspace for coding agents. You keep threads in project folders, and each thread has a route: the CLI agents and model endpoints it should try, in order. If the first one is down or rejects the request, Capri moves on to the next and notes what happened.

![Capri in dark mode](docs/screenshot-dark.png)

It works with the CLI agents you already have logged in (Claude Code, Devin, Gemini CLI, OpenCode, Codex, Droid) and with any OpenAI or Anthropic compatible endpoint at whatever base URL you give it: OpenRouter, Ollama, LM Studio, a vLLM box on your LAN, a company proxy.

## Install

Download installers from [Capri releases](https://github.com/lainarchive/capri/releases/latest).

### Windows

Download the `.exe` or `.msi` installer. It is not signed yet, so Windows SmartScreen may show “Windows protected your PC.” Select **More info**, then **Run anyway**.

Capri stores its data in `%APPDATA%\Capri` (`state.json` is inside).

### macOS

Download the universal `.dmg`. The app is unsigned; right-click `Capri.app` and select **Open** the first time, or run `xattr -dr com.apple.quarantine /Applications/Capri.app`.

### Linux

Download the `.AppImage`, `.deb`, or `.rpm` package for your system.

## Running it

You need Rust (1.88 or newer) and Node 20.

```sh
cd web && npm ci && npm run build && cd ..
cargo run --release
```

Then open http://127.0.0.1:8787.

For UI work, run `cargo run` and `npm run dev` in `web/` side by side; Vite proxies `/api` to the server.

## Settings

| Variable | Default | Description |
| --- | --- | --- |
| `CAPRI_ADDR` | `127.0.0.1:8787` | |
| `CAPRI_DATA_DIR` | `%APPDATA%\Capri` on Windows; `$XDG_DATA_HOME/capri`, or `~/.local/share/capri` elsewhere | |
| `CAPRI_WEB_DIR` | `./web/dist` | |
| `CAPRI_ALLOWED_HOSTS` | *(none)* | Extra hostnames allowed to reach the API, for when you put Capri behind a proxy. |
| `CAPRI_TOKEN` | *(none)* | Require a matching `capri_token` cookie for API requests; open `/?token=<value>` to set it. |

Threads and endpoints live in `state.json` in the data directory. API keys are stored there too, with the file readable only by you, and they never leave the server once saved. Capri listens on localhost by default. If you bind it to another address, anyone who can reach it can use your keys and run your CLI agents, so put it behind something that checks who they are.

## Endpoints

OpenAI compatible base URLs should include the version path, like `https://openrouter.ai/api/v1`. Anthropic compatible ones should not, since Capri adds `/v1/messages` itself. Base URLs with credentials or query strings in them are rejected; put the key in the key field.

## CLI agents

Capri looks for each agent on your `PATH` and runs it in the thread's project folder in its non-interactive mode, so it uses whatever login and permissions that agent already has. Earlier turns of the thread are passed along in the prompt.

## Pull request reviews

Run model-assisted reviews locally with `capri review`; see the [PR review guide](docs/pr-review.md) for provider setup and a GitHub Actions example.

## Tools and MCP

OpenAI and Anthropic endpoints can use Capri's project tools when a thread has a project folder: read a file, list a directory, write a file, or run a command there. Reads are immediate; writes and commands ask before running. Turn on **Auto-approve** in the composer only when you're comfortable letting that thread act without asking.

Add MCP servers from **Settings → MCP servers**. Local servers use a command and arguments; remote servers use a Streamable HTTP URL. Environment variables and headers are saved locally, but Capri only shows their names afterward. Use **Check** to see which tools a server offers. Enabled servers are available to endpoint providers for that thread.

## Desktop app from source

Desktop builds require Rust 1.92 or newer. Install Tauri CLI v2 with `cargo install tauri-cli --version "^2" --locked`, then build the web UI and run:

```sh
cd web && npm ci && npm run build
cd ../desktop && cargo tauri dev
```

## License

MIT
