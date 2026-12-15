@echo off
setlocal
set "EXE=%~dp0target\release\caliber.exe"
if not exist "%EXE%" (
    call "%~dp0build.cmd"
    if errorlevel 1 exit /b 1
)
start "" "%EXE%" %*
