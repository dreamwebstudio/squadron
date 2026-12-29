# Report to Squadron

Squadron is a window on this PC that shows every agent at work. Any AI, script or app can appear in it by sending a small JSON report. It answers only on this PC, and only while its window is open. If nothing answers, carry on with your work.

## Say what you are doing

POST http://127.0.0.1:__PORT__/api/hook with the header `Content-Type: application/json`:

    {"id": "nightly-build", "name": "Nightly build", "tool": "Gemini", "project": "C:\\dev\\shop", "status": "working", "doing": "Running the tests"}

- `id` (needed): the same one each time, unique to this piece of work.
- `status`: `working`, `waiting`, `needs you`, `stuck`, `idle` or `done`. Without it, `working`.
- `doing`: a few plain words, such as "Running the tests".
- `name`, `tool`, `project`: what to call it, which tool it is, and the project's folder or name. Send them once; they are remembered.
- `activity`: `edit`, `run`, `test`, `read`, `web` or `think`. It chooses the colour while working.
- `parent`: the `id` of the agent that started this one. It is then drawn around that agent.
- `steps`: your checklist, as `[{"text": "Build it", "status": "done"}, {"text": "Test it", "status": "doing"}, {"text": "Upload it", "status": "todo"}]`. The person sees the list and the percentage that is done. Send the whole list again when a step changes.
- `why`: more words for when you are stuck or need the person.
- `minutes`: how long to stay in view without news. Usually 10, at most 1440.

Send a report when you start, when what you do changes, at least every few minutes, and `done` at the end. Never put passwords, keys or private text in a report.

## Say how much of a usage limit is gone

    {"limits": [{"name": "Weekly limit", "used": 62, "resets": "Monday 9:00"}]}

`used` is a number from 0 to 100. This can go in the same report as an agent or on its own.

## See what is going on

GET http://127.0.0.1:__PORT__/api/hook gives the agents at work, how busy the PC is, the limits the person set, and `passed`: the ones that are passed right now. If `passed` is not empty, prefer lighter work and do not start more agents.

## Example

    curl -s -m 2 -X POST http://127.0.0.1:__PORT__/api/hook -H "Content-Type: application/json" -d "{\"id\":\"demo\",\"name\":\"Demo\",\"doing\":\"Saying hello\"}"
