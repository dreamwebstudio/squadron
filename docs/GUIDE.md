# Guide

Squadron Observe, or Squadron for short, shows your agents, your projects and your computer. It does not manage your agents: you keep working with them where you always do.

## The setup wizard

It opens the first time, and again whenever you choose **Setup wizard** in Settings.

1. **Pick a look.** The whole window changes as you choose.
2. **Show progress too?** Choose **Just watch**, and nothing about your agents changes. For a percentage they have to keep a checklist, which costs them [a little extra](../README.md#how-it-follows-agents). If you want that, copy the text and paste it into Claude Code, ChatGPT or another agent, which then sets itself up. **Set up without pasting** makes the same change after it shows which files and you say yes.
3. **Choose your project folders.** Tick the ones you want and name their groups. Every folder inside becomes a project. Folders that sound like copies or archives are listed but not ticked.

After you turn on checklists, agents that were already open may need a new session.

## Screens

- **Overview:** the first screen. The core in the middle counts the agents at work. Only projects where something is happening stand beside it. Light blue means at work, light green means finished, amber means one needs you, and red means something is serious, such as a passed limit. Point at a project for its agents and buttons, or click it to open it. CPU and memory are the curved gauges at the sides, with their numbers in the top corners. The bars around the core are the last five minutes of CPU, with now at the top. The strip along the bottom has the graphics card, drives, Docker and the latest hand-off.
- **Projects:** one table of every project, with those that need you or are running first. Choose a column heading to sort. Choosing a project slides its details in from the right.
- **Agents:** each Claude session and ChatGPT chat with its helpers around it, what they are doing, and a line that lights up when they hand work over. Choosing an agent, or the hand-offs button, slides a panel in. That panel has a second tab with the agents that finished lately. The arrows, or the left and right keys, slide to the next project. The movement slows down when the CPU is busy or another app is in front, and stops when the window is hidden. Opening Squadron again closes the older window.
- **Progress:** the ring around an agent fills up as it ticks off its checklist, with the percentage next to it. Choosing the agent shows the whole list: done, busy with, still to do. An agent without a list that gave work to helpers shows how many of them have finished. With neither, there is no percentage, because Squadron never guesses one. Other tools can send their steps with `/hook`.
- **Usage limits:** the ring around each logo in the top bar shows how much of that plan is used, from the limit that is closest to full. Click it for every limit, when it starts again and how old the number is. Claude Code saves a new number only every few minutes, so it can run behind a little. The Claude numbers belong to the account Claude Code is signed in to. The Claude desktop app can use another account and does not share its number, so it says "not available".
- **This PC:** the processor (one ray for each thread), memory (a ring of dots, the biggest app brightest) and graphics card, then CPU history, drives and fans, and a table of what is using the CPU and the memory, with a list for agents and one for Docker. The bottom bar leaves out what the open screen already shows.
- **An agent's share:** processor and memory of its session, with every program it started. Helpers run inside their session, so they count together with it. ChatGPT's chats share one program, so they have one number. Programs that start and end within a few seconds can be missed. Work inside Docker or WSL is not included, because Windows does not say who asked for it.
- **Room for more:** the free processor and memory up to your limits in Settings (95% and 90% if they are off), divided by what an agent here uses in a heavy minute. Nine out of ten minutes at work were lighter. It starts after 15 minutes of agent work, and looks back over the last 24 hours of it. It is an estimate: a very large build can need more, and the limits of your AI plan are not counted.
- **Settings:** six themes (Graphite is the first one you see), the limits to be warned about, and **Checklists**. Limits only warn; nothing is ever stopped. CPU counts as the average of the last minute. On Windows, **Start with Windows** opens Squadron after you sign in, behind what you are doing. It is off until you turn it on, and Task Manager lists it too.

- **Desktop widgets (Windows):** the switch in Settings puts them on your desktop, behind your windows. Drag to move them; they stick to edges and to each other. A click opens Squadron. A right click hides one, changes the size, locks them, keeps them in front, or starts them with Windows. They show the same numbers as the window, and use its theme. **What's running** lists the apps and Docker containers that use the most processor or memory. Where a number is missing, Windows does not say it.

The slim menu holds the four screens, the projects you pin with the star, and Settings at the bottom. Stopping a project's containers asks once more.

`Ctrl K` finds a project or runs an action.

## Connect other tools

Any AI, script or app on this PC can show up as an agent. Tell it: *Read http://127.0.0.1:8199/hook and report your work to Squadron while you work.* That page explains everything, and its text is in [`src/hook.md`](../src/hook.md).

- `POST /api/hook` takes a report: an agent and what it is doing, how much of a usage limit is gone, or both.
- `GET /api/hook` gives the agents at work, how busy the PC is, and which limits are passed.
- It answers only this PC and only while the window is open. Web pages are refused. Reports are only shown, never run, and are forgotten when Squadron closes.

## What it reads and changes

- **Agents:** it reads the session files that Claude Code keeps in `.claude` and ChatGPT (Codex) in `.codex`, both in your home folder. It never opens key files, and hides anything that looks like a password or key.
- **Usage limits:** from `.claude.json` in your home folder it takes only the usage numbers. The account details and settings in that file are never shown, saved or sent.
- **Tokens:** from the same session files it takes the token counts, the time, the name of the model, and how often an agent read or edited a file. Squadron keeps the totals in `tokens.json` in its settings folder. The cost is an estimate: the tokens times the public API prices of Anthropic and OpenAI, which are built into Squadron, so a newer model has no price until an update. Web searches and other extras are not in it. ChatGPT does not say which files it read.
- **Whose program it is:** Claude Code gives its process number (`CLAUDE_PID`) to everything it starts. Squadron looks for that one number in the environment of programs that started after the agent, and keeps nothing else from it.
- **Changes for agents:** only after you choose **Set up without pasting** and confirm it. It adds [this note](../src/agents.md) to Claude Code's `CLAUDE.md` and ChatGPT's `AGENTS.md`, and turns on `CLAUDE_CODE_ENABLE_TODO_TOOLS` in Claude Code's `settings.json`.
- **Projects:** it lists your folders and asks git and Docker about them. It never changes your files. **New project**, in the search, makes a new folder.
- **Fans and temperatures:** an NVIDIA card through `nvidia-smi`. Linux shares the other fans by itself. Windows does not, so there they appear only while [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) runs with its web server on (port 8085). A Mac does not share them.
- **Font:** Archivo, from Google Fonts. Offline, one of your own fonts is used.

## Where settings live

Squadron uses the first of these that applies:

1. The folder in `SQUADRON_DIR`.
2. The folder that holds the app, if it has a `groups.json`.
3. `%APPDATA%\Squadron`, on Linux `~/.config/squadron`, on a Mac `~/Library/Application Support/Squadron`.

- `groups.json`: the folders and their groups. The Folders screen writes it and keeps the last version as `groups.previous.json`.
- `choices.json`: projects you moved to another group, and the ports given to new projects.
- `settings.json`: the theme and limits from the Settings screen, and whether the setup has been seen.
- `widgets.json`: which desktop widgets are on, and where.
- `measured.json`: the processor and memory of agents at work, as plain numbers for each minute. Names and projects are not in it.

**Settings made by hand:** a folder with a `projects.json` or a `dev.ps1`, such as `C:\work`, works too. `projects.json` lists the Docker projects, `dev.ps1` starts and stops them and makes new projects, and you edit `groups.json` yourself. The Folders button is hidden, so nothing there is overwritten.

## If something is missing

- **Docker:** its buttons and numbers stay hidden. If it is installed but closed, Squadron says so and never opens it.
- **NVIDIA card:** the graphics card area is hidden.
- **Claude Code:** the Agents screen says what it can show. Other coding agents still appear while they run.
- **The web view of Windows** (WebView2, part of Windows 11 and most Windows 10): without it, Squadron opens in an Edge window. On Linux and Mac it uses Chrome, Chromium, Edge or Brave. Without any of those, it opens in your usual browser.
- **VS Code or Git:** a message says so when you use a button that needs it.

Without a `projects.json`, a project gets Docker buttons when its folder has a compose file or its containers were started from it. The first time, start it yourself with `docker compose up -d`.

## Remove it

- **Windows:** open Settings, then Apps, and uninstall Squadron Observe.
- **Linux:** run `squadron --uninstall`.
- **Mac:** move Squadron to the Trash. Its settings are in `~/Library/Application Support/Squadron`. If you turned on checklists, take out the part between `<!-- Squadron -->` and `<!-- /Squadron -->` in `~/.claude/CLAUDE.md` and `~/.codex/AGENTS.md`.

On Windows and Linux this also removes the settings and the notes for your agents, and it no longer starts with Windows. Claude Code's list tool stays on. To turn it off, take `CLAUDE_CODE_ENABLE_TODO_TOOLS` out of `~/.claude/settings.json`.
