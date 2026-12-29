#!/bin/sh
# Opens a packaged Squadron as a new person would, asks it everything the window asks first, and closes it.
# usage: sh share/try.sh <the program>
set -e
app=$1
export HOME="$(mktemp -d)/new person" SQUADRON_PORT=8297 SQUADRON_NO_WINDOW=1
unset XDG_CONFIG_HOME XDG_DATA_HOME CLAUDE_CONFIG_DIR CODEX_HOME
mkdir -p "$HOME/.claude/projects" "$HOME/projects/shop/.git" "$HOME/projects/blog/.git"
echo "# Mine" > "$HOME/.claude/CLAUDE.md"
at=http://127.0.0.1:$SQUADRON_PORT
"$app"
for i in 1 2 3 4 5 6 7 8 9 10; do curl -fs $at/hook > /dev/null && break; sleep 1; done
if [ "$(uname)" = Darwin ]; then file="$HOME/Library/Application Support/Squadron/running.txt"; else file="$HOME/.config/squadron/running.txt"; fi
ls -l "$file" | grep -q '^-rw-------' && echo "keeps its token to this person"
token=$(cut -d' ' -f2 "$file")
ask() { curl -fsS -m 60 -H "X-Squadron: $token" "$@"; }
ask $at/api/state | grep -q '"setup":true' && echo "opens with the setup wizard"
ask $at/api/setup | grep -q shop && echo "finds the projects"
ask -d '{}' $at/api/connect > /dev/null && grep -q "Keep a checklist" "$HOME/.claude/CLAUDE.md" && echo "sets up Claude Code"
ask -d "{\"groups\":[{\"name\":\"Projects\",\"inside\":[\"$HOME/projects\"],\"folders\":[]}]}" $at/api/setup > /dev/null
ask $at/api/state | grep -q '"name":"blog"' && echo "lists the projects"
key=$(ask $at/api/key | cut -d'"' -f4)
page() { curl -s -L -c "$HOME/jar" -b "$HOME/jar" "$1" | grep -c "const TOKEN" || true; }
test "$(page $at/)" = 0 && test "$(page "$at/?key=$key")" = 1 && test "$(page $at/)" = 1 && echo "opens its window with a key"
rm "$HOME/jar" && test "$(page "$at/?key=$key")" = 0 && echo "takes each key once"
test "$(curl -s -o /dev/null -w '%{http_code}' $at/api/state)" = 403 && echo "refuses anyone without the token"
test "$(curl -s -o /dev/null -w '%{http_code}' -H 'Host: example.com' $at/)" = 403 && echo "refuses other host names"
if [ "$(uname)" = Linux ]; then
  test -x "$HOME/.local/bin/squadron" && echo "installs itself"
  "$HOME/.local/bin/squadron" --uninstall --quiet
  test ! -e "$HOME/.local/bin/squadron" && test "$(cat "$HOME/.claude/CLAUDE.md")" = "# Mine" && echo "removes itself"
else
  pkill -x squadron
fi
echo "All good."
