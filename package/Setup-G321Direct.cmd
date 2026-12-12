@echo off
setlocal
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -File "%~dp0Setup-G321Direct.ps1" -Action Menu
set "result=%ERRORLEVEL%"
if not "%result%"=="0" echo Setup stopped. PowerShell execution policy applies. If scripts are blocked, use a trusted native installer when available.
pause
exit /b %result%