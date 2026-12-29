<p align="center"><img src="art/logo.svg" width="88" alt=""></p>
<h1 align="center">Squadron</h1>
<p align="center">See your AI coding agents, your projects and your computer in one window.</p>
<p align="center"><a href="#download">Download</a> &nbsp; <a href="docs/GUIDE.md">Guide</a> &nbsp; <a href="CONTRIBUTING.md">Contribute</a></p>

![The Overview screen: agents at work in the middle, the projects they work on around them](docs/overview.jpg)

When several AI agents work for you at once, it is hard to know who is doing what, who is finished and who is waiting for an answer. Squadron shows it at a glance. It is small, free and open source, and it runs on your own computer with no account and no sign-in.

## What it does

- **Follow every agent.** See what each Claude Code session and ChatGPT (Codex) chat is doing right now, with its helpers around it and the work they hand to each other.
- **See how far along they are.** A ring around each agent fills up as it ticks off its checklist. Squadron never guesses a percentage.
- **Know when you are needed.** Amber means an agent waits for you. Red means something is wrong.
- **Find any project.** All your project folders in one list, with buttons for VS Code, a terminal and the folder. Press `Ctrl K` to jump to one.
- **Start and stop Docker.** Per project, with the load of each container.
- **Watch your computer.** Processor, memory, graphics card, drives, fans, and which app is using it all.
- **Connect anything else.** Any script or AI tool can show up as an agent by [sending a small report](docs/GUIDE.md#connect-other-tools).

Gemini, OpenCode and Aider show up while they run, with less detail. Squadron follows agents. It does not start, stop or steer them.

![The Agents screen: one session with three helpers, each with its progress](docs/agents.jpg)

![The This PC screen: processor, memory, graphics card, drives and fans](docs/this-pc.jpg)

<sub>The screenshots show made-up projects.</sub>

## Download

| Your computer | Download | Then |
|---|---|---|
| **Windows** 10 or 11, 64-bit | [Squadron.zip](https://github.com/dreamwebstudio/squadron/releases/latest/download/Squadron.zip) | Open the zip and double-click `Squadron` |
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

A short setup wizard opens. Pick a look, set up your agents, and tick the folders that hold your projects.

![The setup wizard, on the step where you pick one of six looks](docs/wizard.jpg)

## Privacy

- Squadron runs on your computer and answers only that computer. Nothing about you, your projects or your agents is sent anywhere.
- It reads the session files that Claude Code and ChatGPT already keep on your computer. It never opens key files, and hides anything that looks like a password or key.
- It changes your agents' files only after you say yes, and shows which ones first.
- The one thing it gets from the internet is its font, from Google Fonts.
- It stops by itself about three minutes after you close the window.

More in the [guide](docs/GUIDE.md#what-it-reads-and-changes).

## Contribute

Ideas, bug reports and code are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md), or [open an issue](https://github.com/dreamwebstudio/squadron/issues).

## License

[MIT](LICENSE). Made by DreamWeb Studio. Use it, change it and share it, as long as the license stays with it.

Squadron is an independent project. It is not made or endorsed by Anthropic, OpenAI, Google or Docker.
