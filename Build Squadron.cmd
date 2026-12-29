@echo off
title Building Squadron
cd /d "%~dp0"
set "CARGO=%USERPROFILE%\.cargo\bin\cargo.exe"
rem To put the app somewhere else, such as next to settings made by hand, make a local.cmd with: set "HOME_DIR=C:\some\folder"
set "HOME_DIR=%LOCALAPPDATA%\Programs\Squadron"
if exist "%~dp0local.cmd" call "%~dp0local.cmd"
set "APP=%HOME_DIR%\Squadron.exe"
if not exist "%CARGO%" goto norust
echo Building Squadron. The first time takes a minute or two.
"%CARGO%" build --release --locked
if errorlevel 1 goto failed
taskkill /im "Squadron.exe" /f >nul 2>&1
timeout /t 1 /nobreak >nul
if not exist "%HOME_DIR%" mkdir "%HOME_DIR%"
copy /y "target\release\squadron.exe" "%APP%" >nul
if errorlevel 1 goto failed
powershell -NoProfile -Command "$s = (New-Object -ComObject WScript.Shell).CreateShortcut([Environment]::GetFolderPath('Desktop') + '\Squadron.lnk'); $s.TargetPath = $env:APP; $s.Save()"
rem Build files are large and only needed while building.
"%CARGO%" clean >nul 2>&1
start "" "%APP%"
exit /b 0

:norust
echo Building needs Rust, from https://rustup.rs. To only use Squadron, use the ready-made Squadron.zip instead.
pause
exit /b 1

:failed
echo.
echo Squadron did not build. See the text above.
pause
exit /b 1
