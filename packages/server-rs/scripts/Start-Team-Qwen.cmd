@echo off
setlocal
set "BLOODCODE_PROFILE=%LOCALAPPDATA%\BloodCode-Team-Qwen"
set "OPENCODE_NATIVE_LOCAL_MODEL=qwen3.5-9b"
set "CONFIGDIR=%BLOODCODE_PROFILE%\config\bloodcode"
if exist "%CONFIGDIR%\bloodcode.json" goto launch
if exist "%BLOODCODE_PROFILE%\config\opencode\opencode.json" goto launch
if not exist "%CONFIGDIR%" mkdir "%CONFIGDIR%"
if not exist "%CONFIGDIR%" goto failed
copy /-Y "%~dp0qwen.example.json" "%CONFIGDIR%\bloodcode.json" <nul >nul
if not exist "%CONFIGDIR%\bloodcode.json" goto failed
:launch
start "" "%~dp0BloodCode.exe"
exit /b 0
:failed
echo Cannot initialize the BloodCode-Team-Qwen profile in "%CONFIGDIR%".
pause
exit /b 1
