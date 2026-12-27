@echo off
title HadUp Switchover - Install VB-Cable ^& Uninstall FxSound
echo.
echo ============================================================
echo   HadUp Final Switchover (Admin Required)
echo   1) Install signed VB-Audio Virtual Cable (system-wide DSP)
echo   2) Uninstall FxSound completely (MSI + leftovers + startup)
echo   3) Add HadUp to Windows Startup (--minimized)
echo   4) Launch HadUp in Enhance Route mode
echo ============================================================
echo.

:: Self-elevate to Admin if needed
net session >nul 2>&1
if %errorlevel% neq 0 (
    echo Requesting Administrator privileges...
    set "SELF_BAT=%~f0"
    powershell -NoProfile -Command "Start-Process -FilePath $env:SELF_BAT -Verb RunAs"
    exit /b
)

echo [1/5] Backing up FxSound preset (if present)...
if exist "%APPDATA%\FxSound\Presets\AirPods Pro FPS.fac" (
    if not exist "%APPDATA%\HadUp\presets" mkdir "%APPDATA%\HadUp\presets"
    copy /y "%APPDATA%\FxSound\Presets\AirPods Pro FPS.fac" "%APPDATA%\HadUp\presets\AirPods Pro FPS.fac" >nul
)

set "ROOT=%~dp0"
if "%ROOT:~-1%"=="\" set "ROOT=%ROOT:~0,-1%"

echo [2/5] Installing signed VB-Cable virtual audio driver...
if exist "%ROOT%\installer\vbcable\VBCABLE_Setup_x64.exe" (
    pushd "%ROOT%\installer\vbcable"
    start /wait "" "VBCABLE_Setup_x64.exe" -i -h
    popd
    echo     VB-Cable installer finished.
) else (
    echo     [WARN] VBCABLE_Setup_x64.exe not found under installer\vbcable\.
    echo     Download from: https://vb-audio.com/Cable/
)

echo [3/5] Stopping and completely uninstalling FxSound...
taskkill /f /im FxSound.exe >nul 2>&1
taskkill /f /im fxmcp.exe >nul 2>&1
taskkill /f /im updater.exe >nul 2>&1
timeout /t 2 /nobreak >nul
msiexec /x {5E5C926D-4257-4A4E-9324-30E5A5720C43} /qn /norestart
timeout /t 3 /nobreak >nul

echo Removing FxSound startup shortcut and leftovers...
del /f /q "%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\FxSound.lnk" >nul 2>&1
del /f /q "%ProgramData%\Microsoft\Windows\Start Menu\Programs\Startup\FxSound.lnk" >nul 2>&1
if exist "C:\Program Files\FxSound LLC" rmdir /s /q "C:\Program Files\FxSound LLC" >nul 2>&1
if exist "%APPDATA%\FxSound" rmdir /s /q "%APPDATA%\FxSound" >nul 2>&1

echo [4/5] Adding HadUp to Windows Startup (minimized)...
powershell -NoProfile -Command "$r = $env:ROOT; $ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut((Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Startup\HadUp.lnk')); $s.TargetPath = Join-Path $r 'target\release\HadUp.exe'; $s.Arguments = '--minimized'; $s.WorkingDirectory = Join-Path $r 'target\release'; $s.IconLocation = Join-Path $r 'assets\hadup.ico'; $s.Save()"

echo [5/5] Launching HadUp ^& verifying switchover...
start "" "%ROOT%\target\release\HadUp.exe" --preset=normal --power=1 --mode=route --minimized
timeout /t 2 /nobreak >nul

echo.
echo ============================================================
echo   SWITCHOVER VERIFICATION
echo ============================================================
powershell -NoProfile -Command "function Chk($n,$ok,$v){$t=if($ok){'[OK]  '}else{'[WARN]'}; Write-Host ($t+' '+$n+': '+$v)}; Chk 'FxSound Folder Gone' (-not (Test-Path 'C:\Program Files\FxSound LLC')) 'C:\Program Files\FxSound LLC'; Chk 'FxSound Startup Gone' (-not (Test-Path (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Startup\FxSound.lnk'))) 'Startup\FxSound.lnk'; Chk 'FxSound Process Gone' (-not (Get-Process FxSound -EA 0)) 'FxSound.exe'; Chk 'HadUp Startup Ready' (Test-Path (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Startup\HadUp.lnk')) 'Startup\HadUp.lnk'; Chk 'HadUp Running' ($null -ne (Get-Process HadUp -EA 0)) 'HadUp.exe'; Chk 'Preset Backup Safe' (Test-Path (Join-Path $env:APPDATA 'HadUp\presets\AirPods Pro FPS.fac')) 'AirPods Pro FPS.fac'; $cab=(Get-PnpDevice -Class AudioEndpoint -EA 0 | Where-Object { $_.FriendlyName -match 'CABLE Input' -and $_.Status -eq 'OK' }); $cabMsg=if($cab){$cab.FriendlyName}else{'Reboot once to activate VB-Cable'}; Chk 'VB-Cable Ready' ($null -ne $cab) $cabMsg"
echo.
echo   FINAL STEP: After reboot (or right now if VB-Cable shows [OK]),
echo   set Windows Sound Output to "CABLE Input (VB-Audio Virtual Cable)".
echo   HadUp automatically routes CABLE Output -> DSP -> your Speakers/AirPods!
echo ============================================================
echo.
pause
