@echo off
rem Cree la cle de signature des mises a jour, une seule fois. Placer minisign.exe a cote de ce fichier.
cd /d "%~dp0"
if exist almanach.key (
    echo Une cle existe deja ici : rien n'a ete fait.
    pause
    exit /b 1
)
echo Choisis un mot de passe long et enregistre-le dans ton gestionnaire.
echo Rien ne s'affiche pendant la saisie, c'est normal.
minisign.exe -G -p almanach.pub -s almanach.key
pause
