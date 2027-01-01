# The same check as try.sh, for Windows: opens the download as a new person would, asks it everything the window asks
# first, and removes it. It installs for real, so GitHub runs it on a computer of its own.
# usage: share/try.ps1 <Squadron.zip>
param([Parameter(Mandatory)][string]$zip)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'This installs and removes Squadron for real, so it only runs on GitHub.' }
$new = Join-Path ([IO.Path]::GetTempPath()) "new person $PID"
$env:USERPROFILE = "$new\home"; $env:APPDATA = "$new\roaming"; $env:LOCALAPPDATA = "$new\local"
$env:SQUADRON_PORT = '8297'; $env:SQUADRON_NO_WINDOW = '1'; $env:SQUADRON_LINKS = "$new\links"
foreach ($name in 'SQUADRON_DIR', 'CLAUDE_CONFIG_DIR', 'CODEX_HOME') { Remove-Item "Env:$name" -ErrorAction SilentlyContinue }
$note = "$new\home\.claude\CLAUDE.md"
foreach ($folder in 'home\.claude\projects', 'home\projects\shop\.git', 'home\projects\blog\.git', 'roaming', 'local', 'links') { New-Item -ItemType Directory -Force "$new\$folder" | Out-Null }
[IO.File]::WriteAllText($note, "# Mine`n")
$at = "http://127.0.0.1:$env:SQUADRON_PORT"
function Test-That([bool]$fine, [string]$what) { if (-not $fine) { throw "It does not do this: $what" }; $what }
function Get-Code([string[]]$ask) { & curl.exe -s -o NUL -w '%{http_code}' @ask }
function Send-Ask([string]$path, $body) {
    $more = if ($null -ne $body) { @{ Method = 'Post'; ContentType = 'application/json'; Body = [Text.Encoding]::UTF8.GetBytes((ConvertTo-Json $body -Depth 6)) } } else { @{} }
    Invoke-RestMethod "$at$path" -Headers @{ 'X-Squadron' = $script:token } -TimeoutSec 60 @more
}

Expand-Archive $zip "$new\download"
Start-Process (Get-ChildItem "$new\download" -Recurse -Filter Squadron.exe)[0].FullName
foreach ($i in 1..40) { if ((Get-Code "$at/hook") -eq '200') { break }; Start-Sleep -Milliseconds 500 }
$file = "$env:APPDATA\Squadron\running.txt"
$script:token = ([IO.File]::ReadAllText($file) -split ' ')[1]
$rules = @((Get-Acl $file).Access)
$rules | ForEach-Object { "  may open it: $($_.IdentityReference) $($_.FileSystemRights)" }
Test-That ($rules.Count -eq 1 -and -not $rules[0].IsInherited) 'keeps its token to this person'
Test-That (Send-Ask '/api/state').setup 'opens with the setup wizard'
Test-That ((ConvertTo-Json (Send-Ask '/api/setup') -Depth 8) -match 'shop') 'finds the projects'
$null = Send-Ask '/api/connect' @{}
Test-That ([IO.File]::ReadAllText($note) -match 'Keep a checklist') 'sets up Claude Code'
$null = Send-Ask '/api/setup' @{ groups = @(@{ name = 'Projects'; inside = @("$new\home\projects"); folders = @() }) }
Test-That ((Send-Ask '/api/state').projects.name -contains 'blog') 'lists the projects'
$key = (Send-Ask '/api/key').key
Test-That ((Get-Code "$at/") -eq '403' -and (Get-Code "$at/?key=$key") -eq '200') 'opens its window with a key'
Test-That ((Get-Code "$at/?key=$key") -eq '403') 'takes each key once'
Test-That ((Get-Code "$at/api/state") -eq '403') 'refuses anyone without the token'
Test-That ((Get-Code '-H', 'Host: example.com', "$at/") -eq '403') 'refuses other host names'
$app = "$env:LOCALAPPDATA\Programs\Squadron\Squadron.exe"
Test-That (Test-Path $app) 'installs itself'
$widgets = Join-Path (Split-Path $app) 'Squadron Widgets.exe'
Test-That ((Send-Ask '/api/state').widgets -eq $false -and -not (Test-Path $widgets)) 'leaves the desktop widgets off'
Test-That (Send-Ask '/api/widgets' @{ on = $true }).on 'turns the widgets on'
Start-Process $widgets -ArgumentList '--pictures', "`"$new\pictures`"", 'demo' -Wait
Test-That (@(Get-ChildItem "$new\pictures" -Filter *.png | Where-Object Length -gt 2000).Count -eq 8) 'draws every widget'
# A new computer may not have this list yet.
$starts = { (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue)."Squadron Observe $env:SQUADRON_PORT" }
Test-That (-not (Send-Ask '/api/state').startup -and -not (& $starts)) 'does not start with Windows by itself'
Test-That ((Send-Ask '/api/startup' @{ on = $true }).on -and (& $starts) -eq "`"$app`" --along") 'starts with Windows when asked to'
Start-Process $app -ArgumentList '--uninstall', '--quiet' -Wait
foreach ($i in 1..30) { if (-not (Test-Path $app)) { break }; Start-Sleep -Milliseconds 500 }
Test-That (-not (Test-Path $app) -and -not (Test-Path $widgets) -and -not (Test-Path $file) -and -not (& $starts) -and [IO.File]::ReadAllText($note).Trim() -eq '# Mine') 'removes itself'
'All good.'
