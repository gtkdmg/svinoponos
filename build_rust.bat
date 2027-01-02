@echo off
chcp 65001 >nul
setlocal EnableExtensions DisableDelayedExpansion
rem Обычная сборка или отдельный комплект для проверки: build_rust.bat --test
set "ROOT=%~dp0"
set "LOG=%ROOT%rust_build_log.txt"
set "TESTPKG="
if /i "%~1"=="--test" set "TESTPKG=1"
if not "%~1"=="" if not defined TESTPKG exit /b 2
if not "%~2"=="" exit /b 2
cd /d "%ROOT%rust" || exit /b 1
where cargo >nul 2>nul || set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
if not defined CARGO_TARGET_DIR set "CARGO_TARGET_DIR=%CD%\target"
for %%i in ("%CARGO_TARGET_DIR%") do set "BIN=%%~fi\release"
rem Не переиспользуем данные, снимок или файлы предыдущего запуска.
for %%i in ("%TEMP%\.") do set "CHECKROOT=%%~fi"
set "CHECKNAME=svinoponos-check-%RANDOM%-%RANDOM%-%RANDOM%"
set "CHECK=%CHECKROOT%\%CHECKNAME%"
mkdir "%CHECK%" || exit /b 1
set "SVINOPONOS_HOME=%CHECK%\data"
set "TEMP=%CHECK%"
set "TMP=%CHECK%"
call :build > "%LOG%" 2>&1
set "RESULT=%ERRORLEVEL%"
cd /d "%ROOT%" || exit /b 1
for %%i in ("%CHECK%") do if /i "%%~fi"=="%CHECKROOT%\%CHECKNAME%" rmdir /s /q "%%~fi"
if not "%RESULT%"=="0" (
  echo [FAIL] Сборка остановлена. Подробности в rust_build_log.txt.
  echo [FAIL] Сборка остановлена. >> "%LOG%"
  exit /b 1
)
echo [OK] "%DIST%\%ZIPNAME%"
echo [OK] Готово: "%DIST%\%ZIPNAME%" и "%ZIPNAME%.sha256" >> "%LOG%"
exit /b 0

:build
echo SvinoPonos RUST: сборка %date% %time%
set "VER="
for /f "tokens=2 delims== " %%v in ('findstr /b /c:"version = " Cargo.toml') do if not defined VER set "VER=%%~v"
if not defined VER exit /b 1
set "DIST=%ROOT%dist"
set "PKG=SvinoPonos-%VER%"
set "ZIPNAME=%PKG%-windows-x64.zip"
if defined TESTPKG (
  set "DIST=%ROOT%rust\target"
  set "PKG=PreflightTest-%RANDOM%-%RANDOM%"
)
if defined TESTPKG set "ZIPNAME=%PKG%.zip"
if defined TESTPKG if exist "%DIST%\%PKG%" exit /b 1
if defined TESTPKG if exist "%DIST%\%ZIPNAME%" exit /b 1
if defined TESTPKG if exist "%DIST%\%ZIPNAME%.sha256" exit /b 1
set "STAGE=%CHECK%\%PKG%"
set "SVINOPONOS_MODELS=%STAGE%\models"
set "SVINOPONOS_ORT=%STAGE%\onnxruntime.dll"
set "DLLS=onnxruntime.dll onnxruntime_providers_shared.dll"
set "MODELS=ch_PP-OCRv4_det_infer.onnx ch_PP-OCRv4_rec_infer.onnx"
set "NOTICES=README.txt THIRD-PARTY-NOTICES.txt LICENSE-onnxruntime.txt LICENSE-PaddleOCR-models.txt"
echo ---- комплектация OCR и лицензии
mkdir "%SVINOPONOS_MODELS%" || exit /b 1
for %%f in (%DLLS%) do call :put "ort\%%f" "%STAGE%\%%f" || exit /b 1
for %%f in (%MODELS%) do call :put "models\%%f" "%SVINOPONOS_MODELS%\%%f" || exit /b 1
for %%f in (%NOTICES%) do call :put "release\%%f" "%STAGE%\%%f" || exit /b 1
call :put "..\LICENSE" "%STAGE%\LICENSE.txt" || exit /b 1
if defined TESTPKG call :put "Start-Test.cmd" "%STAGE%\Start-Test.cmd" || exit /b 1

echo ---- сборка
cargo --version || exit /b 1
set "RUSTFLAGS=--remap-path-prefix=%USERPROFILE%=~"
echo ---- обязательные тесты
cargo test --release --locked || exit /b 1
echo ---- обязательные тесты OCR с моделями из комплекта
cargo test --release --locked --test screen -- --ignored || exit /b 1
if exist "tests\data\navigation\" (
  echo ---- проверка навигации на локальных фрагментах карты
  cargo test --release --locked --test locate -- --ignored || exit /b 1
)
rem cargo test может подменить exe в target сборкой с тестовыми зависимостями.
echo ---- сборка обычных исполняемых файлов после тестов
cargo build --release --locked || exit /b 1
call :put "%BIN%\svinoponos.exe" "%STAGE%\svinoponos.exe" || exit /b 1
echo ---- проверка на базе точек, без чтения экрана
"%BIN%\svinoponos-core.exe" plan data\bundled\markers_merged.csv 0.3 || exit /b 1
for %%t in (1 2) do "%BIN%\svinoponos-ocr.exe" --check tests\data\reward_strip.png %%t || exit /b 1
"%BIN%\svinoponos-locate.exe" data\bundled\map --check ..\docs\test_screenshot.png || exit /b 1
echo ---- проверка отрисовки окна
"%STAGE%\svinoponos.exe" --screenshot "%CHECK%\ui.png" --size 1600x940 || exit /b 1
call :require "%CHECK%\ui.png" || exit /b 1

echo ---- упаковка и проверка содержимого архива
set "ZIP=%CHECK%\%ZIPNAME%"
tar -a -c -f "%ZIP%" -C "%CHECK%" "%PKG%" || exit /b 1
mkdir "%CHECK%\unpacked" || exit /b 1
tar -x -f "%ZIP%" -C "%CHECK%\unpacked" || exit /b 1
for %%f in (svinoponos.exe %DLLS% %NOTICES% LICENSE.txt) do fc /b "%STAGE%\%%f" "%CHECK%\unpacked\%PKG%\%%f" >nul || exit /b 1
for %%f in (%MODELS%) do fc /b "%SVINOPONOS_MODELS%\%%f" "%CHECK%\unpacked\%PKG%\models\%%f" >nul || exit /b 1
if defined TESTPKG fc /b "%STAGE%\Start-Test.cmd" "%CHECK%\unpacked\%PKG%\Start-Test.cmd" >nul || exit /b 1
powershell.exe -NoProfile -NonInteractive -Command "$ErrorActionPreference='Stop'; $ctx=[Security.Cryptography.SHA256]::Create(); $f=[IO.File]::OpenRead($env:ZIP); try { $h=[BitConverter]::ToString($ctx.ComputeHash($f)).Replace('-','').ToLowerInvariant() } finally { $f.Dispose(); $ctx.Dispose() }; [IO.File]::WriteAllText($env:ZIP+'.sha256', $h+'  '+$env:ZIPNAME+[char]10)" || exit /b 1
if not exist "%DIST%\" mkdir "%DIST%" || exit /b 1
if defined TESTPKG (
  tar -x -f "%ZIP%" -C "%DIST%" || exit /b 1
) else (
  if not exist "%ROOT%rust_bin\models\" mkdir "%ROOT%rust_bin\models" || exit /b 1
  for %%f in (svinoponos svinoponos-core svinoponos-ocr svinoponos-probe svinoponos-locate svinoponos-live) do call :put "%BIN%\%%f.exe" "%ROOT%rust_bin\%%f.exe" || exit /b 1
  for %%f in (%DLLS%) do call :put "%STAGE%\%%f" "%ROOT%rust_bin\%%f" || exit /b 1
  for %%f in (%MODELS%) do call :put "%SVINOPONOS_MODELS%\%%f" "%ROOT%rust_bin\models\%%f" || exit /b 1
  call :put "%CHECK%\ui.png" "%ROOT%rust_ui_shot.png" || exit /b 1
)
call :put "%ZIP%" "%DIST%\%ZIPNAME%" || exit /b 1
call :put "%ZIP%.sha256" "%DIST%\%ZIPNAME%.sha256" || exit /b 1
exit /b 0

:put
call :require "%~1" || exit /b 1
copy /b /y "%~1" "%~2" >nul || exit /b 1
fc /b "%~1" "%~2" >nul || exit /b 1
exit /b 0

:require
if exist "%~1" if not exist "%~1\" if not "%~z1"=="0" exit /b 0
echo [FAIL] Нет обязательного файла или он пуст: "%~1"
exit /b 1
