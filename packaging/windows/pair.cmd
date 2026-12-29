@echo off
rem Breeze Core's own commands for the Start menu: `pair.cmd` finds air
rem conditioners, `pair.cmd diag` checks that all is well. What the server knows
rem is for administrators only, so this asks to be one.
setlocal
set "WHAT=%*"
if "%WHAT%"=="" set "WHAT=pair"
fltmc >nul 2>&1
if errorlevel 1 (
    powershell -NoProfile -Command "Start-Process -Verb RunAs -FilePath '%~f0' -ArgumentList '%WHAT%'"
    exit /b
)
"%~dp0breeze-core.exe" %WHAT%
echo.
pause
