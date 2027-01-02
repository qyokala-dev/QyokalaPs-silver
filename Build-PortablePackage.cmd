@echo off
setlocal
cd /d "%~dp0"
if exist "%USERPROFILE%\.cargo\bin\cargo.exe" set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"

powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\Build-PortablePackage.ps1" %*
if errorlevel 1 (
  echo.
  echo Package build FAILED. Read the error message above.
  pause
  exit /b 1
)

echo.
echo ============================================================
echo Package build SUCCEEDED.
echo   Folder: %~dp0dist\SilverPalace-Portable
echo   Zip:    %~dp0dist\SilverPalace-Portable.zip
echo.
echo Copy the folder or extract the zip anywhere, edit config.json
echo (game_directory / launcher_path / keyring_path), then double-click
echo QyokalaLauncher.exe inside the package to start playing.
echo ============================================================
pause
exit /b 0
