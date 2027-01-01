<p align="center"><img src="art/logo.svg" width="88" alt=""></p>
<h1 align="center">Squadron Observe</h1>
<p align="center">See how your AI agents and your computer work together, and how far you can push them.</p>
<p align="center"><a href="#download">Download</a> &nbsp; <a href="docs/GUIDE.md">Guide</a> &nbsp; <a href="#how-it-works">How it works</a> &nbsp; <a href="#tech-stack">Tech stack</a> &nbsp; <a href="#cicd-pipeline">CI/CD</a> &nbsp; <a href="CONTRIBUTING.md">Contribute</a></p>

![The Overview screen: agents at work in the middle, the projects they work on around them](docs/overview.jpg)

**Push yourself and your computer further, and see what that takes.** Squadron Observe shows how your AI agents and your hardware work together, live. You learn what is really going on, where the limit is, and what to change to get past it.

- **What is going on?** Who is working, on what, how far along, and who waits for you.
- **What does it ask of my computer?** Processor, memory, graphics card, drives and containers, next to the agents that are at work.
- **How far can I go?** Whether there is room for another agent, or you are close to a limit you set.
- **What should I improve?** If memory is full while the processor has little to do, you know which upgrade helps, or which app or habit to change first.

**It shows your agents. It does not manage them.** Squadron is the visual layer between you, your agents and your computer. You keep working with your agents where you always do.

It is small, free and open source, and it runs on your own computer with no account and no sign-in.

Up to version 1.4 its name was just Squadron. This page still says that for short, and so do the files you download.

> **Still in the making.** Squadron works today, and there is more to come. Expect things to change, and [tell us](https://github.com/dreamwebstudio/squadron/issues) what would help you.

## What you see

- **Every agent.** What each Claude Code session and ChatGPT (Codex) chat is doing right now, with its helpers around it and the work they hand to each other.
- **How far along they are.** If an agent keeps a checklist, a ring around it fills up as it ticks things off. Squadron never guesses a percentage.
- **When you are needed.** Amber means an agent waits for you. Red means something is wrong.
- **How much of your plan is gone.** The top bar shows Claude and ChatGPT with a ring around each logo. Click one for its weekly and 5 hour limits, and when they start again. They come from what those tools already save on your computer, so looking costs nothing.
- **Your tokens, and what they would cost.** How many your agents used today, in 7 days and in 30 days, with an estimate at the public API prices. Fill in what you pay a month, and see what your plans save you. Counting costs no tokens.
- **Your computer.** Processor, memory, graphics card, drives, fans, and which app is using it all.
- **Each agent's share.** How much processor and memory every agent uses, with the tests, builds and other programs it started.
- **Room for more.** About how many more agents fit, and what runs out first. It counts with what your agents really used, and says nothing until it has measured enough.
- **Your limits.** Choose when to be told: processor, memory, drives, graphics card heat, number of agents or containers, and AI usage. Limits only tell you. Nothing is ever stopped.
- **Desktop widgets, on Windows.** Your agents, usage limits, tokens, computer, drives, Docker and a clock, right on your desktop. Turn them on in Settings.
- **Your projects.** All your project folders in one list, with who is at work in each. Press `Ctrl K` to jump to one.
- **Anything else you connect.** Any script or AI tool can show up as an agent by [sending a small report](docs/GUIDE.md#connect-other-tools).

Gemini, OpenCode and Aider show up while they run, with less detail.

**It only watches.** Squadron reads files your agents write anyway, so watching does not slow them down, use tokens or change how they work.

**What it does not do:** Squadron never starts, stops, prompts or steers an agent, and never answers one for you. There are a few shortcuts for your projects: open one in VS Code, a terminal or its folder, make a new one, and start or stop its Docker containers.

![The Agents screen: one session with three helpers, each with its progress](docs/agents.jpg)

![Eight desktop widgets: clock, agents, computer, drives, what is running, tokens, Claude Code and ChatGPT](docs/widgets.jpg)

![The This PC screen: processor, memory, graphics card, drives, fans, and tokens with their estimated cost](docs/this-pc.jpg)

<sub>The screenshots show made-up projects.</sub>

## Download

| Your computer | Download | Then |
|---|---|---|
| **Windows** 10 or 11, 64-bit | [Squadron.zip](https://github.com/dreamwebstudio/squadron/releases/latest/download/Squadron.zip) | Open the zip and double-click `Squadron`. After that it is in the Start menu as Squadron Observe |
| **Linux**, Intel or AMD | [Squadron-Linux.tar.gz](https://github.com/dreamwebstudio/squadron/releases/latest/download/Squadron-Linux.tar.gz) | Unpack it and run `./squadron` |
| **Linux**, ARM | [Squadron-Linux-ARM.tar.gz](https://github.com/dreamwebstudio/squadron/releases/latest/download/Squadron-Linux-ARM.tar.gz) | Unpack it and run `./squadron` |
| **Mac** (beta), macOS 11 or newer | [Squadron-Mac.zip](https://github.com/dreamwebstudio/squadron/releases/latest/download/Squadron-Mac.zip) | Unzip it, move `Squadron` to Applications and open it |

It installs itself without administrator rights. To update, open a newer download the same way.

**Your computer will warn you the first time**, because the app is not signed with a paid certificate:

- **Windows:** choose **More info**, then **Run anyway**.
- **Mac:** close the warning, then open **System Settings → Privacy & Security** and choose **Open Anyway**.

GitHub builds every download from the code you see here, and each release lists checksums. If you prefer, [build it yourself](CONTRIBUTING.md#build-it).

The Mac version is a beta: it is built and tested automatically on a Mac, but nobody has used it day to day yet. [Tell us](https://github.com/dreamwebstudio/squadron/issues) how it goes.

## The first time

A short setup wizard opens. Pick a look, choose whether agents should keep checklists, and tick the folders that hold your projects.

![The setup wizard, on the step where you pick one of six looks](docs/wizard.jpg)

## Privacy

- Squadron runs on your computer and answers only that computer. Nothing about you, your projects or your agents is sent anywhere.
- It reads the session files that Claude Code and ChatGPT already keep on your computer. It never opens key files, and hides anything that looks like a password or key.
- For your usage limits it reads `~/.claude.json`, where Claude Code saves them. That file also holds account details and settings. Squadron takes only the usage numbers from it, and never shows, saves or sends the rest.
- It changes your agents' files only after you say yes, and shows which ones first.
- The one thing it gets from the internet is its font, from Google Fonts.
- It stops by itself about three minutes after you close the window. While the desktop widgets are on, it keeps running for them.

More in the [guide](docs/GUIDE.md#what-it-reads-and-changes).

## How it works

Squadron is one program with a web page inside it. The program reads, the page draws, and nothing else runs unless you turn on the desktop widgets.

```mermaid
flowchart LR
  A[Claude Code and ChatGPT files] -->|read only| S
  B[Computer, Docker, git] --> S
  C[Other tools] -->|/api/hook| S
  S[Squadron, in Rust] <-->|JSON| W[The window]
```

1. **Start.** Squadron takes port 8199, or the next free one, on `127.0.0.1` only. On Windows it opens a window of its own, with its own top bar. On Linux and Mac, that is a browser window without tabs (Chrome, Chromium, Edge or Brave), or your usual browser if there is none. Starting it again shows the window of the one that already runs.
2. **Read.** It gathers what is described below, each at its own pace.
3. **Draw.** The window asks for the whole picture every 3 seconds while you use it, every 6 when another app is in front and every 30 when it is hidden. The Agents screen asks for its agents every 1.5 seconds.
4. **Stop.** When the window has been closed for three minutes, Squadron ends itself. There is no background service, and nothing starts with your computer until you ask for it: **Start with Windows** is a switch in Settings, and the widgets have one of their own.

### The desktop widgets

They are a second small program for Windows, carried inside `Squadron.exe` and off until you turn them on. All widgets share that one program. It asks Squadron the same question as the window, every 3 seconds, and draws the answer. It reads nothing by itself and never goes online.

- They lie on the desktop, behind your windows. Drag to move, click to open Squadron, and right-click for sizes, on and off, lock and **Start with Windows**.
- A widget that is covered by a window stands still and draws nothing. When none is in sight, they ask only every 20 seconds, and catch up when you look again.
- If Squadron has stopped, they start it again without its window.

### How it follows agents

**Claude Code** writes a transcript of each session to `~/.claude`. Squadron finds which sessions have a running process, then follows the end of those files:

- It reads only what was added since last time, starting with the last 512 KB, so long sessions stay cheap.
- Each tool call becomes a few plain words, such as "Editing checkout.ts" or "Running the tests". File contents, commands, command output and full messages are never shown.
- Helpers (subagents and workflow agents) have their own files. Those give the lines between a session and its helpers, and the tasks and reports that go back and forth.
- An agent is shown as working, waiting for you, stuck, idle or finished, from its last events and how long ago they were.

**ChatGPT (Codex)** writes its chats to `~/.codex/sessions`, from its desktop app, VS Code or a terminal. They are followed the same way.

**Usage limits** come from the copy that Claude Code saves in `~/.claude.json`, and from what ChatGPT writes next to each answer in its chats. Squadron asks no server for them, so a number is as fresh as the last time the tool saved it. The details say when that was. The Claude desktop app does not save its number where other programs can read it, so Squadron says it is not available. Neither file is documented by its maker: if one changes, the limit disappears instead of being guessed.

**Progress** comes from the checklist an agent keeps with its own task tool (`TaskCreate`, `TodoWrite`, `update_plan`). Squadron counts what is ticked off. Without a checklist there is no percentage. 

Many agents make a list by themselves. **Checklists** in Settings can also add [a short note](src/agents.md) that asks them to, and turns on Claude Code's list tool. This is the only part that asks something of an agent, so it is off until you choose it. In 103 Claude Code sessions on one PC, lists were about 0.5% of the text the agents wrote, and 1.4% of their replies did nothing but update a list. The note now asks them to avoid those replies.

**Other tools** send a small JSON report to `/api/hook`. Gemini, OpenCode and Aider are recognized by their process, which shows that they run and what they use.

### How it reads your computer

| What | From | How often |
|---|---|---|
| Processor, memory | The system, through `sysinfo` | Every refresh |
| Programs | The system, through `sysinfo` | About every 5.5 seconds |
| Drives | The system, through `sysinfo` | Every 30 seconds |
| NVIDIA graphics card | `nvidia-smi` | Every 10 seconds |
| Fans, processor temperature | `hwmon` on Linux, LibreHardwareMonitor on Windows if it runs | Every 4 seconds |
| Containers, and their load | The `docker` command | Every 10 and 30 seconds |
| Usage limits | `~/.claude.json` and `~/.codex/sessions` | Every 2 and 10 seconds, only if they changed |
| Tokens, files read and edited | The numbers in `~/.claude/projects` and `~/.codex/sessions` | What is new, every minute. The first count of 30 days runs slowly in the background |
| Project folders | Your chosen folders and their `.git` | Every 20 seconds |

The graphics card, fans and Docker are only read while the window is open.

## Tech stack

| Part | Made with |
|---|---|
| Program | [Rust](https://www.rust-lang.org), 2021 edition. About 7,000 lines, tests included |
| Web server | [`tiny_http`](https://crates.io/crates/tiny_http), one thread per request. No async runtime |
| Computer readings | [`sysinfo`](https://crates.io/crates/sysinfo) |
| Finding numbers fast | [`memchr`](https://crates.io/crates/memchr) |
| JSON | [`serde`](https://crates.io/crates/serde) and [`serde_json`](https://crates.io/crates/serde_json) |
| Window on Windows | The web view that is part of Windows (WebView2), through [`webview2-com`](https://crates.io/crates/webview2-com) and [`windows`](https://crates.io/crates/windows) |
| Page | One HTML file with plain CSS and JavaScript. No framework, no npm, no build step |
| Desktop widgets | C# and WPF, built with the compiler that comes with Windows. No packages |
| Drawing | Canvas 2D for the rings, gauges, stars and lines, and SVG for icons |
| Motion | CSS transitions and `requestAnimationFrame`. It slows down when you look away, and respects your system's reduced motion setting |
| Font | [Archivo](https://fonts.google.com/specimen/Archivo), from Google Fonts |
| Settings | Small JSON files in your own settings folder. No database |
| Other programs it asks | `docker`, `git`, `nvidia-smi`, only if you have them |
| Builds and releases | GitHub Actions on Windows, Linux and Mac |

Those seven libraries are the only ones it names itself. With everything they need, the lock file lists 65. The page is built into the program, so the whole Windows app is one file of about 1.8 MB, widgets included.

**The file for each system**

| System | Built for | Notes |
|---|---|---|
| Windows | `x86_64-pc-windows-msvc` | Microsoft's C++ runtime is built in |
| Linux | `x86_64` and `aarch64-unknown-linux-musl` | Fully static, so it does not depend on your distribution |
| Mac | `aarch64` and `x86_64-apple-darwin` | Both in one app, for macOS 11 or newer |

Release builds are made small: optimized for size, with link-time optimization, no debug symbols, and `panic = "abort"`.

### Its addresses

The window uses these. All of them need the token, except the page itself, which needs a one-time key.

| Address | What it is for |
|---|---|
| `GET /` | The window |
| `GET /api/state` | Everything on screen: computer, agents, projects, containers, limits |
| `GET /api/team` | Only the agents |
| `GET /api/tokens` | Tokens and their estimated cost for today, 7 days and 30 days |
| `POST /api/open` | Open a project in VS Code, a terminal or its folder |
| `POST /api/docker`, `/api/new` | Start or stop containers, make a new project |
| `POST /api/size`, `/api/trees` | Measure a project, check its extra git worktrees |
| `POST /api/settings`, `/api/group`, `/api/setup` | Save your choices |
| `POST /api/widgets`, `/api/startup` | Turn the desktop widgets, or starting with Windows, on or off |
| `GET` and `POST /api/connect` | See and set up the note for your agents |

Other tools use `GET /hook` (instructions) and `/api/hook` (send a report, or read a short summary), without a token. Web pages are refused there.

### Security

- It listens on `127.0.0.1` only, and checks the host name of every request, which stops DNS rebinding.
- The window opens with a key that works once. The page then carries a token that is new each run, kept where only that window can read it.
- Anything that looks like a password, key or token is hidden before it reaches the window.
- Programs start by their full path, and git runs without the hooks, filters and monitors that a project may name.

[SECURITY.md](SECURITY.md) has the details, and how to report a problem.

## CI/CD pipeline

Every step from a change to a download runs on GitHub Actions, in [one workflow file](.github/workflows/build.yml). Nobody uploads a download by hand, so what you get is built from the code you see.

```mermaid
flowchart LR
  P[Push or pull request] --> W[Windows: test, package, try]
  P --> M[Mac: test, package, try]
  W --> L[Linux: try and test, Intel and ARM]
  L --> Q{Version tag?}
  M --> Q
  Q -->|yes| R[Release with checksums]
  Q -->|no| E[Done]
```

**When it runs:** on every push to `main`, every pull request, every version tag such as `v1.0.1`, and by hand from the Actions tab. A newer push to the same branch replaces the run before it. A release is never cut short.

| Job | Runs on | What it does |
|---|---|---|
| `windows-and-linux` | Windows | Runs the tests. Builds the Windows app and both Linux apps, and packs them. Tries the Windows download |
| `try-linux` | Ubuntu, Intel and ARM | Tries each Linux download on its own kind of processor. Runs the tests there |
| `mac` | macOS | Runs the tests. Builds one app for Apple and Intel processors, gives it a basic signature, packs it and tries it |
| `release` | Ubuntu | Only for a version tag, and only if every job above passed. Collects the downloads, writes `SHA256SUMS.txt` and publishes the release |

**Continuous integration: is the change good?**

- The tests cover how agents are read, how checklists are counted, that secrets stay hidden, settings, installing, and that a project cannot make Squadron run its programs.
- `--locked` makes every build use exactly the library versions in `Cargo.lock`.
- The packaging stops if the builder's user name is found inside the app.

**Trying it like a new person.** The packed download itself is opened in an empty user folder. The check then goes through the first start: setup opens, projects are found and listed, an agent is set up, the window opens with its key and only once, and strangers are refused. On Windows the widgets are turned on and drawn too, and **Start with Windows** is switched on. On Windows and Linux it also installs and removes itself. These are [`share/try.ps1`](share/try.ps1) and [`share/try.sh`](share/try.sh).

**Continuous delivery: getting it to you.**

1. The version goes up in `Cargo.toml`, and a tag with that number is pushed.
2. All jobs run again for exactly that code.
3. The release appears with `Squadron.zip`, `Squadron-Linux.tar.gz`, `Squadron-Linux-ARM.tar.gz`, `Squadron-Mac.zip` and `SHA256SUMS.txt`.
4. The download links on this page always point to the newest release. Squadron does not update itself: open a newer download to update.

**Keeping the pipeline safe.** Jobs may only read the code. Only the release job may write, and it has no keys besides the short-lived one GitHub gives each run. Pull requests from others run without any secrets, because there are none. GitHub reports known problems in the libraries.

**What it does not cover yet.** The apps are not signed with a paid certificate, and nobody clicks through the window on a Mac or a Linux desktop. Those are good places to [help](CONTRIBUTING.md).

**On your own computer:** `cargo test` runs the tests, `cargo run --release` builds and opens it, and `Package Squadron.cmd` makes the Windows and Linux downloads. [CONTRIBUTING.md](CONTRIBUTING.md) lists what each source file does.

## Contribute

Ideas, bug reports and code are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md), or [open an issue](https://github.com/dreamwebstudio/squadron/issues).

## License

[MIT](LICENSE). Made by DreamWeb Studio. Use it, change it and share it, as long as the license stays with it.

Squadron is an independent project. It is not made or endorsed by Anthropic, OpenAI, Google or Docker. Their names and logos belong to them.
