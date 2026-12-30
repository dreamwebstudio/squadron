# Builds the widgets with the compiler that comes with Windows.
# usage: powershell -File widgets/build.ps1 [-Out <the program to make>]
param([string]$Out = "$PSScriptRoot\..\dist\Squadron Widgets.exe")
$ErrorActionPreference = 'Stop'
$net = "$env:SystemRoot\Microsoft.NET\Framework64\v4.0.30319"
$Out = [IO.Path]::GetFullPath($Out)
New-Item -ItemType Directory -Force (Split-Path $Out) | Out-Null
$parts = 'System.dll', 'System.Core.dll', 'System.Drawing.dll', 'System.Windows.Forms.dll', 'System.Web.Extensions.dll', 'System.Xaml.dll', 'WPF\WindowsBase.dll', 'WPF\PresentationCore.dll', 'WPF\PresentationFramework.dll' | ForEach-Object { "/r:$net\$_" }
& "$net\csc.exe" /nologo /target:winexe /platform:anycpu /optimize+ /warn:3 /utf8output "/out:$Out" "/win32icon:$PSScriptRoot\..\art\logo.ico" "/win32manifest:$PSScriptRoot\app.manifest" $parts "$PSScriptRoot\Core.cs" "$PSScriptRoot\Logos.cs" "$PSScriptRoot\Widgets.cs" "$PSScriptRoot\Program.cs"
if ($LASTEXITCODE) { exit 1 }
"$Out, $([math]::Round((Get-Item $Out).Length / 1KB)) KB"
