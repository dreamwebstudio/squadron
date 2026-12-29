# Security

Please report a security problem privately: open the [Security tab](https://github.com/dreamwebstudio/squadron/security) and choose **Report a vulnerability**. Do not open a public issue for it.

Say what someone could do with it and how to repeat it. Only the newest release gets fixes.

## What Squadron guards against

- It listens on `127.0.0.1` only, so other computers cannot reach it.
- It checks the host name of every request, and everything the window can do needs a token that is new each run. Other websites cannot read it.
- The window itself opens with a key that works once. So another person who is signed in to the same computer cannot open it. The token is in `running.txt` in the settings folder, which only you can read. On a Mac, someone signed in at the same moment could see the key in the list of running programs and be quicker than your browser. Linux and Windows do not have that gap.
- Other tools can only send a report or read a short summary at `/api/hook`. Web pages are refused there, and reports are shown, never run. The summary has the names and folders of your agents, and other people signed in to the same computer could read it.
- It opens VS Code and the terminal by their full path, so a project cannot put a program of its own in their place. When it checks a project with git, programs named in that project's git settings are not run.
- What looks like a password or key is hidden before it reaches the window.

Other programs that run as you on the same computer are trusted, as they can already read the same files.
