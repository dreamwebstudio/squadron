# Makes the downloads in dist: Squadron.zip for Windows and two Squadron-Linux files, each with its instructions.
# The Linux ones need two more parts of Rust: rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
# Nothing is uploaded, and no settings go in.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
$dist = Join-Path $root 'dist'
$zip = Join-Path $dist 'Squadron.zip'

# Rust writes the path of its source files into the app. Shorten them, so your Windows name is not in it.
# These flags replace the ones in .cargo\config.toml, so the C++ runtime is asked for again here.
$short = "--remap-path-prefix=$env:USERPROFILE=home", "--remap-path-prefix=$root=squadron"
function New-App([string[]]$flags, [string[]]$more, [string]$made) {
    $env:CARGO_ENCODED_RUSTFLAGS = ($flags + $short) -join [char]31
    Push-Location $root
    & $cargo build --release --locked --features share --target-dir target\share @more | Out-Host
    $built = $LASTEXITCODE
    Pop-Location
    if ($built -ne 0) { throw 'Squadron did not build.' }
    $app = Join-Path $root "target\share\$made"
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($app))
    $me = Split-Path $env:USERPROFILE -Leaf
    foreach ($word in "\$me\", "/$me/", 'vcruntime') {
        if ($text.IndexOf($word, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "The app contains '$word', so it was not packaged." }
    }
    $app
}
$app = New-App @('-C', 'target-feature=+crt-static') @() 'release\squadron.exe'

New-Item -ItemType Directory -Force $dist | Out-Null
$box = Join-Path $dist 'Squadron'
New-Item -ItemType Directory -Force $box | Out-Null
Copy-Item $app (Join-Path $box 'Squadron.exe') -Force
Copy-Item (Join-Path $PSScriptRoot 'Read me first.txt') $box -Force
Compress-Archive -Path (Join-Path $box 'Squadron.exe'), (Join-Path $box 'Read me first.txt') -DestinationPath $zip -Force

# Windows cannot mark a file as a program for Linux, so the list for tar says it.
$have = & (Join-Path $env:USERPROFILE '.cargo\bin\rustup.exe') target list --installed
foreach ($kind in @{ target = 'x86_64-unknown-linux-musl'; name = 'Squadron-Linux' }, @{ target = 'aarch64-unknown-linux-musl'; name = 'Squadron-Linux-ARM' }) {
    if ($have -notcontains $kind.target) { "Skipped $($kind.name): $($kind.target) is not installed."; continue }
    $app = New-App @('-C', 'link-self-contained=yes') @('--target', $kind.target) "$($kind.target)\release\squadron"
    $box = Join-Path $dist $kind.name
    New-Item -ItemType Directory -Force $box | Out-Null
    Copy-Item $app (Join-Path $box 'squadron') -Force
    Copy-Item (Join-Path $PSScriptRoot 'Read me first (Linux).txt') (Join-Path $box 'Read me first.txt') -Force
    $list = Join-Path $root "target\share\$($kind.name).mtree"
    $lines = '#mtree', '/set uid=0 gid=0 uname=root gname=root', 'squadron/squadron type=file mode=0755 contents=squadron', 'squadron/Read\040me\040first.txt type=file mode=0644 contents=Read\040me\040first.txt'
    [IO.File]::WriteAllText($list, ($lines -join "`n") + "`n")
    Push-Location $box
    & "$env:SystemRoot\System32\tar.exe" -czf "$box.tar.gz" "@$list"
    $packed = $LASTEXITCODE
    Pop-Location
    if ($packed -ne 0) { Remove-Item "$box.tar.gz" -ErrorAction SilentlyContinue; throw "$($kind.name) was not packed." }
}
Get-ChildItem $dist -File | ForEach-Object { 'Ready: {0} ({1:n1} MB)' -f $_.FullName, ($_.Length / 1MB) }
