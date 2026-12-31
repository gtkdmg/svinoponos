@echo off
setlocal
set "BIN=%~dp0rust_bin"
set "SVINOPONOS_HOME=%BIN%\data"
set "SVINOPONOS_MODELS=%BIN%\models"
set "SVINOPONOS_ORT=%BIN%\onnxruntime.dll"
start "" /D "%BIN%" "%BIN%\svinoponos.exe" --home "%SVINOPONOS_HOME%"
endlocal
