@echo off
rem Signe l'installeur pose dans Telechargements : cree Almanach-Setup.exe.minisig a cote de lui.
cd /d "%~dp0"
set "SETUP=%USERPROFILE%\Downloads\Almanach-Setup.exe"
if not exist "%SETUP%" (
    echo Introuvable : %SETUP%
    pause
    exit /b 1
)
set "VERSION="
for /f "usebackq delims=" %%v in (`powershell -NoProfile -Command "(Get-Item -LiteralPath $env:SETUP).VersionInfo.ProductVersion.Trim()"`) do set "VERSION=%%v"
if not defined VERSION (
    echo Version illisible : rien n'a ete signe.
    pause
    exit /b 1
)
echo Signature de la version %VERSION%.
minisign.exe -S -s almanach.key -m "%SETUP%" -t "almanach-setup version:%VERSION%"
pause
