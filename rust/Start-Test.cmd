@echo off
setlocal
cd /d "%~dp0" || exit /b 1
set "SVINOPONOS_HOME=%~dp0data"
set "SVINOPONOS_MODELS=%~dp0models"
set "SVINOPONOS_ORT=%~dp0onnxruntime.dll"
start "" /D "%~dp0." "%~dp0svinoponos.exe" --home "%SVINOPONOS_HOME%" %*
