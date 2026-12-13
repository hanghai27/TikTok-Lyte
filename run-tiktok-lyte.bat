@echo off
rem Version-agnostic launcher — finds the bundled TikTok-Lyte executable
rem regardless of which release version it is, so the launcher never goes
rem stale on a version bump.
setlocal
set "EXE="
for %%f in ("%~dp0TikTok-Lyte*.exe") do set "EXE=%%f"
if defined EXE (
  start "" "%EXE%"
) else (
  echo TikTok-Lyte executable not found next to this launcher.
  pause
)
