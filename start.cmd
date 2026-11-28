@echo off
rem ALFRED - one-click start. Builds on first run, then opens the workbench
rem with two demo agents (Python + Node.js) already connected.
setlocal
cd /d "%~dp0"

if not exist "alfred.exe" (
  echo First run: building ALFRED. This takes a few minutes, only once.
  cargo build --release
  if errorlevel 1 goto :failed
  if exist "target\release\alfred.exe" copy /Y "target\release\alfred.exe" "alfred.exe" >nul
  if exist "%USERPROFILE%\.alfred-build\target\release\alfred.exe" copy /Y "%USERPROFILE%\.alfred-build\target\release\alfred.exe" "alfred.exe" >nul
)
if not exist "alfred.exe" (
  echo Could not find the built alfred.exe.
  goto :failed
)

echo Starting ALFRED and two demo agents ...
powershell -NoProfile -ExecutionPolicy Bypass -File "scripts\run_hackathon_demo.ps1" -KeepPeers
if errorlevel 1 goto :failed

start "" "http://127.0.0.1:4173/"
echo.
echo ALFRED is open at http://127.0.0.1:4173/  - close this window whenever you like.
echo Two agents are already connected: Python Policy Peer and Node.js Code Peer.
echo In the app: click "Demo" to watch one agent hand work to another.
timeout /t 8 >nul
exit /b 0

:failed
echo.
echo Something went wrong above. The full manual steps are in README.md.
pause
exit /b 1
