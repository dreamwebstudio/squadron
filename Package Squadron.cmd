@echo off
title Packaging Squadron
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0share\package.ps1"
if errorlevel 1 echo. & echo The package was not made. See the text above.
if not defined SQUADRON_NO_PAUSE pause
