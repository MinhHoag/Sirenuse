@echo off
rem Builds Sirenuse if needed and launches it detached.
rem Usage: "Start Sirenuse.cmd" [--release ^| --debug] [app args...]   (default: --release)
setlocal EnableExtensions
cd /d "%~dp0"

set "PROFILE=release"
set "APPARGS="

:parse
if "%~1"=="" goto build
if /i "%~1"=="--release" (
    set "PROFILE=release"
) else if /i "%~1"=="--debug" (
    set "PROFILE=debug"
) else (
    set APPARGS=%APPARGS% %1
)
shift
goto parse

:build
if exist "target\%PROFILE%\sirenuse.exe" goto launch
set "CARGOFLAG="
if "%PROFILE%"=="release" set "CARGOFLAG=--release"
where cargo >nul 2>&1
if errorlevel 1 (
    if exist "target\%PROFILE%\sirenuse.exe" goto launch
    echo cargo was not found and no built sirenuse.exe exists.
    pause
    exit /b 1
)
cargo build %CARGOFLAG% --bin sirenuse --quiet
if errorlevel 1 (
    echo Build failed.
    pause
    exit /b 1
)

:launch
if not "%APPARGS%"=="" (
    "%~dp0target\%PROFILE%\sirenuse.exe"%APPARGS%
    goto cli_done
)
start "" "%~dp0target\%PROFILE%\sirenuse.exe"%APPARGS%
exit /b 0

:cli_done
exit /b %errorlevel%
