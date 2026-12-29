# Security

Please report a security problem privately: open the [Security tab](https://github.com/dreamwebstudio/squadron/security) and choose **Report a vulnerability**. Do not open a public issue for it.

Say what someone could do with it and how to repeat it. Only the newest release gets fixes.

## What Squadron guards against

- It listens on `127.0.0.1` only, so other computers cannot reach it.
- It checks the host name of every request, and everything the window can do needs a token that is new each run. Other websites cannot read it.
- Other tools can only send a report or read a short summary at `/api/hook`. Web pages are refused there, and reports are shown, never run.
- What looks like a password or key is hidden before it reaches the window.

Other programs that run as you on the same computer are trusted, as they can already read the same files.
