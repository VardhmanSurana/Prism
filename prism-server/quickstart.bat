@echo off
setlocal enabledelayedexpansion
REM Prism Server -- one-command setup for Windows. Double-click this file;
REM no typing required unless you want to change something. If Docker
REM Desktop isn't installed, it tells you where to get it and stops -- it
REM does not try to install Docker itself.
REM
REM Every setting below is optional. Press Enter at any prompt to skip it
REM and keep the safe default.

cd /d "%~dp0"

where docker >nul 2>nul
if errorlevel 1 (
    echo Docker Desktop isn't installed or isn't running.
    echo Get it from https://www.docker.com/products/docker-desktop/ and open it once, then run this again.
    pause
    exit /b 1
)

docker compose version >nul 2>nul
if errorlevel 1 (
    echo Docker is installed but Docker Compose isn't available. Make sure Docker Desktop is up to date.
    pause
    exit /b 1
)

set FIRST_RUN=0
if not exist ".env" (
    copy /y ".env.example" ".env" >nul
    set FIRST_RUN=1
    echo Created .env - nothing in it needed to be filled in.
)

if "%FIRST_RUN%"=="1" (
    echo.
    set /p REVIEW="Want to configure any settings now? Press Enter to skip all of them and use the safe defaults, or type Y to go through them one at a time: "
    if /i "!REVIEW!"=="Y" (
        echo.
        echo For each one: press Enter to skip it (keep the default), or type a value.
        echo.
        call :prompt_var PRISM_PORT "8269" "Which port should Prism use on this machine?"
        call :prompt_var PRISM_SETUP_TOKEN "auto-generated, shown after startup" "Set your own setup code (8+ characters) instead of a random one?"
        call :prompt_var PRISM_ADMIN_USERNAME "none - claim the account in the browser instead" "Create the administrator account on boot - username?"
        call :prompt_var PRISM_ADMIN_PASSWORD "none" "Administrator password (only used if you set a username above; visible as you type)?"
        call :prompt_var API_KEY "none - not required for the web UI" "An API key for scripts/integrations?"
        call :prompt_var GPU_MODE "cpu" "GPU acceleration? Type cuda for an NVIDIA GPU (needs nvidia-container-toolkit), or skip for CPU-only"
        call :prompt_var RUST_LOG "info" "Log verbosity (error/warn/info/debug/trace)?"
        echo.
    )
)

echo Starting Prism Server...
docker compose up -d

set PORT=8269
for /f "tokens=2 delims==" %%p in ('findstr /b "PRISM_PORT=" .env') do set PORT=%%p
if "%PORT%"=="" set PORT=8269

echo Waiting for Prism to come up...
set READY=0
for /l %%i in (1,1,60) do (
    curl -fsS "http://localhost:%PORT%/health" >nul 2>nul
    if not errorlevel 1 (
        set READY=1
        goto :ready
    )
    timeout /t 1 /nobreak >nul
)
:ready

echo.
if "%READY%"=="1" (
    echo Prism is ready.
) else (
    echo Prism is taking longer than expected. Check: docker compose logs -f
)
echo Open: http://localhost:%PORT%
echo.

for /f "delims=" %%c in ('docker compose exec -T prism-server type \data\db\setup-code.txt 2^>nul') do set CODE=%%c
if not "%CODE%"=="" (
    echo Setup code: %CODE%
    echo ^(only needed if you open Prism from a device other than this PC^)
)

echo.
echo Everything Prism stores lives in Docker volumes and survives closing this window.
echo To upgrade later, run this file again after: docker compose pull
echo To change a setting later without re-running this: edit .env, then docker compose up -d.
echo.
pause
exit /b 0

:prompt_var
REM %1=key  %2=default description (quoted)  %3=question (quoted)
set "VALUE="
set /p VALUE="%~3 [Enter to skip, default: %~2]: "
if not "%VALUE%"=="" (
    findstr /v /b "%~1=" .env > .env.tmp
    move /y .env.tmp .env >nul
    echo %~1=%VALUE%>>.env
)
exit /b 0
