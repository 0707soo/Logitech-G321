@echo off
setlocal
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -File "%~dp0Setup-G321.ps1" -Action Menu
set "result=%ERRORLEVEL%"
pause
exit /b %result%