# Contribute to Squadron Observe

Thank you for helping. Bug reports, ideas, translations of confusing words into plain ones, and code are all welcome.

## Report a bug or share an idea

[Open an issue](https://github.com/dreamwebstudio/squadron/issues). For a bug, say which system you use, what you did and what happened. A screenshot helps, but check that it shows no private project names first.

For a security problem, see [SECURITY.md](SECURITY.md) instead.

## Build it

You need [Rust](https://rustup.rs) 1.82 or newer. Then:

    cargo run --release

It opens like the real app. To run it next to a Squadron you already use, set `SQUADRON_PORT` to another port, such as 8299, and `SQUADRON_DIR` to an empty folder. `SQUADRON_NO_WINDOW=1` starts it without a window.

On Windows, `Build Squadron.cmd` builds it and puts it in your own programs folder.

## Send a change

1. Fork the repository and make a branch.
2. Make one change at a time, and run `cargo test`.
3. Open a pull request that says what changes for the person using it. Add a screenshot if it can be seen.

GitHub then builds and tests it on Windows, Linux and Mac. For something big, open an issue first, so nobody does work for nothing.

## How it is made

Squadron is one small Rust program with a web page inside. It opens that page in a window of its own and answers it on `127.0.0.1`.

| File | What it does |
|---|---|
| `src/main.rs` | The server, and who may talk to it |
| `src/page.html` | The whole window: screens, drawing and the setup wizard |
| `src/sessions.rs`, `src/chatgpt.rs` | Follow Claude Code and ChatGPT |
| `src/words.rs` | Turn what an agent does into plain words, and hide secrets |
| `src/plan.rs` | Checklists and percentages |
| `src/hook.rs`, `src/hook.md` | Reports from other tools |
| `src/projects.rs`, `src/setup.rs` | Find and list projects |
| `src/docker.rs`, `src/system.rs`, `src/sensors.rs` | Containers, the computer, temperatures and fans |
| `src/connect.rs`, `src/agents.md` | Set up agents |
| `widgets/`, `src/widgets.rs` | The desktop widgets for Windows, and turning them on and off. `widgets/build.ps1` builds them alone |
| `src/desktop.rs`, `src/install.rs`, `src/startup.rs` | What differs between Windows, Linux and Mac, installing, and starting with Windows |
| `src/partner.rs` | Works together with Squadron Build, a second app that is still in the making. Without that app on the computer it does nothing |

Things to keep:

- **Small and quick.** Few dependencies, no framework, and little work while nothing happens.
- **Private.** Nothing leaves the computer. Only the window may use `/api`, with its token.
- **Honest.** Show what is known, and never a made-up number.
- **A view, not a manager.** Squadron shows agents. It does not start, stop, prompt or steer them.
- **Plain words.** Someone who has never seen a terminal should understand every label.
- **Calm looks.** Flat, few colors. Light blue is at work, light green is finished, amber needs you, red is a problem.

## Make a release

Set the version in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, and push a tag such as `v1.0.1`. GitHub builds the downloads, tests them and publishes the release. `Package Squadron.cmd` makes the Windows and Linux downloads on your own PC.

By sending a change you agree that it is shared under the [MIT license](LICENSE).
