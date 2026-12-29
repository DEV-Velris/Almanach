; Installeur Almanach (NSIS), sans droits administrateur. Construit par tools/build_installer.sh, qui passe
; VERSION, EXE, MODZIP, ICON et OUTFILE. Le mod est posé par l'application elle-même (app/src/modinstall.rs).
; /UPDATE : mise à jour lancée par l'application (voir app/src/update.rs).
; Installation silencieuse (/S) : aucune question ; si Almanach tourne, abandon (code 2) ; si le jeu tourne, mod non posé.
Unicode true
!include MUI2.nsh
!include LogicLib.nsh
!include Sections.nsh
!include FileFunc.nsh

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Almanach"
!define APP_ID "Almanach.Desktop"

Name "Almanach"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\Almanach"
RequestExecutionLevel user
SetCompressor /SOLID lzma

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Almanach"
VIAddVersionKey "CompanyName" "DEV-Velris"
VIAddVersionKey "FileDescription" "Almanach Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "GPL-3.0"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\almanach.exe"

; /UPDATE (lancé par l'application) : ni choix ni page de fin, l'application et le mod sont mis à jour puis Almanach est relancé
Var IsUpdate
; première installation : la langue choisie dans l'installeur devient celle de l'application
Var SetAppLang

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipOnUpdate
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipOnUpdate
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_COMPONENTS
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "French"
!insertmacro MUI_LANGUAGE "Polish"
!insertmacro MUI_RESERVEFILE_LANGDLL

LangString SecApp ${LANG_ENGLISH} "Almanach application"
LangString SecApp ${LANG_FRENCH} "Application Almanach"
LangString SecApp ${LANG_POLISH} "Aplikacja Almanach"
LangString SecMod ${LANG_ENGLISH} "FS25 mod (required to read your game)"
LangString SecMod ${LANG_FRENCH} "Mod FS25 (nécessaire pour lire la partie)"
LangString SecMod ${LANG_POLISH} "Mod do FS25 (wymagany do odczytu gry)"
LangString SecData ${LANG_ENGLISH} "History and settings"
LangString SecData ${LANG_FRENCH} "Historique et réglages"
LangString SecData ${LANG_POLISH} "Historia i ustawienia"
LangString CloseApp ${LANG_ENGLISH} "Almanach is running. Close it, then click Retry."
LangString CloseApp ${LANG_FRENCH} "Almanach est ouvert. Ferme-le, puis clique sur Réessayer."
LangString CloseApp ${LANG_POLISH} "Almanach jest uruchomiony. Zamknij go, a potem kliknij Ponów próbę."
LangString CloseGame ${LANG_ENGLISH} "Farming Simulator 25 is running. Close it, then click Retry. Cancel leaves the mod as it is."
LangString CloseGame ${LANG_FRENCH} "Farming Simulator 25 est ouvert. Ferme-le, puis clique sur Réessayer. Annuler laisse le mod en l'état."
LangString CloseGame ${LANG_POLISH} "Farming Simulator 25 jest uruchomiony. Zamknij go, a potem kliknij Ponów próbę. Anuluj pozostawia mod bez zmian."
LangString ModNoGame ${LANG_ENGLISH} "The mod was not installed: no Farming Simulator 25 folder in your Documents. Start the game once, then run this setup again."
LangString ModNoGame ${LANG_FRENCH} "Le mod n'a pas été installé : aucun dossier Farming Simulator 25 dans tes Documents. Lance le jeu une fois, puis relance cet installeur."
LangString ModNoGame ${LANG_POLISH} "Mod nie został zainstalowany: w folderze Dokumenty nie ma folderu Farming Simulator 25. Uruchom raz grę, a potem ponownie włącz ten instalator."
LangString ModFailed ${LANG_ENGLISH} "The mod could not be copied. It is in $INSTDIR: copy FS25_Almanach.zip into your mods folder, without unzipping it."
LangString ModFailed ${LANG_FRENCH} "Le mod n'a pas pu être copié. Il est dans $INSTDIR : copie FS25_Almanach.zip dans ton dossier mods, sans le décompresser."
LangString ModFailed ${LANG_POLISH} "Nie udało się skopiować moda. Znajduje się w $INSTDIR: skopiuj FS25_Almanach.zip do folderu mods, bez rozpakowywania."
LangString ModKept ${LANG_ENGLISH} "The mod could not be removed. Delete FS25_Almanach.zip from your mods folder."
LangString ModKept ${LANG_FRENCH} "Le mod n'a pas pu être retiré. Supprime FS25_Almanach.zip de ton dossier mods."
LangString ModKept ${LANG_POLISH} "Nie udało się usunąć moda. Usuń FS25_Almanach.zip z folderu mods."

; $0 = 0 si le processus tourne. Chemins complets : cmd.exe cherche d'abord dans le dossier courant (souvent Téléchargements).
; Les guillemets autour de toute la commande sont retirés par « cmd /c ».
!macro IsRunning image
  nsExec::ExecToStack '"$SYSDIR\cmd.exe" /c ""$SYSDIR\tasklist.exe" /FO CSV /NH | "$SYSDIR\find.exe" /I "${image}""'
  Pop $0
  Pop $1
!macroend

; Attend la fermeture du jeu. $2 = 1 si on peut toucher au mod, 0 si le joueur annule (ou installation silencieuse).
!macro WaitForGame prefix
  Function ${prefix}WaitForGame
    StrCpy $2 1
    ${Do}
      !insertmacro IsRunning "FarmingSimulator2025Game.exe"
      ${IfThen} $0 != 0 ${|} ${ExitDo} ${|}
      ${If} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(CloseGame)" /SD IDCANCEL IDCANCEL`
        StrCpy $2 0
        ${ExitDo}
      ${EndIf}
    ${Loop}
  FunctionEnd
!macroend
!insertmacro WaitForGame ""
!insertmacro WaitForGame "un."

!macro WaitForApp prefix
  Function ${prefix}WaitForApp
    ${Do}
      !insertmacro IsRunning "almanach.exe"
      ${IfThen} $0 != 0 ${|} ${ExitDo} ${|}
      ${If} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(CloseApp)" /SD IDCANCEL IDCANCEL`
        SetErrorLevel 2
        Quit
      ${EndIf}
    ${Loop}
  FunctionEnd
!macroend
!insertmacro WaitForApp ""
!insertmacro WaitForApp "un."

Function SkipOnUpdate
  ${If} $IsUpdate = 1
    Abort
  ${EndIf}
FunctionEnd

Function .onInit
  StrCpy $IsUpdate 0
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/UPDATE" $1
  ${IfNot} ${Errors}
    StrCpy $IsUpdate 1
    SetAutoClose true
  ${EndIf}
  ; choix de la langue (celle de Windows est proposée) : seulement à la première installation. Ensuite les réglages de
  ; l'application font foi ; en mise à jour ou en silencieux, aucune question
  StrCpy $SetAppLang 0
  ${If} $IsUpdate = 0
  ${AndIfNot} ${Silent}
  ${AndIfNot} ${FileExists} "$APPDATA\Almanach\settings.json"
    !insertmacro MUI_LANGDLL_DISPLAY
    StrCpy $SetAppLang 1
  ${EndIf}
FunctionEnd

; En mise à jour, l'application et le mod avancent ensemble : jeu ouvert et abandon = rien ne change, Almanach est relancé.
; Et l'application qui a lancé l'installeur a quelques secondes pour finir de se fermer.
Function PrepareUpdate
  ${If} $IsUpdate = 1
    StrCpy $3 0
    ${Do}
      !insertmacro IsRunning "almanach.exe"
      ${IfThen} $0 != 0 ${|} ${ExitDo} ${|}
      Sleep 500
      IntOp $3 $3 + 1
    ${LoopUntil} $3 >= 40
    Call WaitForGame
    ${If} $2 = 0
      IfFileExists "$INSTDIR\almanach.exe" 0 +2
        Exec '"$INSTDIR\almanach.exe"'
      Quit
    ${EndIf}
  ${EndIf}
FunctionEnd

Function .onInstSuccess
  ${If} $IsUpdate = 1
    Exec '"$INSTDIR\almanach.exe"'
  ${EndIf}
FunctionEnd

Section "$(SecApp)" SEC_APP
  SectionIn RO
  Call PrepareUpdate
  Call WaitForApp
  SetOutPath "$INSTDIR"
  File "/oname=almanach.exe" "${EXE}"
  File "/oname=FS25_Almanach.zip" "${MODZIP}"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  ${If} $SetAppLang = 1
    ${If} $LANGUAGE = ${LANG_FRENCH}
      ExecWait '"$INSTDIR\almanach.exe" --set-lang fr'
    ${ElseIf} $LANGUAGE = ${LANG_POLISH}
      ExecWait '"$INSTDIR\almanach.exe" --set-lang pl'
    ${Else}
      ExecWait '"$INSTDIR\almanach.exe" --set-lang en'
    ${EndIf}
  ${EndIf}
  CreateShortcut "$SMPROGRAMS\Almanach.lnk" "$INSTDIR\almanach.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Almanach"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "DEV-Velris"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\almanach.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "$(SecMod)" SEC_MOD
  Call WaitForGame
  ${If} $2 = 1
    ClearErrors
    ExecWait '"$INSTDIR\almanach.exe" --install-mod "$INSTDIR\FS25_Almanach.zip" "$DOCUMENTS"' $0
    ${If} ${Errors}
      StrCpy $0 4
    ${EndIf}
    ${If} $0 = 3
      MessageBox MB_OK|MB_ICONINFORMATION "$(ModNoGame)" /SD IDOK
    ${ElseIf} $0 != 0
      MessageBox MB_OK|MB_ICONEXCLAMATION "$(ModFailed)" /SD IDOK
    ${EndIf}
  ${EndIf}
SectionEnd

; L'ordre compte : le mod est retiré par l'application, avant qu'elle ne soit supprimée.
Section "un.$(SecMod)" UNSEC_MOD
  Call un.WaitForApp
  Call un.WaitForGame
  ${If} $2 = 1
    ClearErrors
    ExecWait '"$INSTDIR\almanach.exe" --remove-mod "$DOCUMENTS"' $0
    ${If} ${Errors}
    ${OrIf} $0 = 4
      MessageBox MB_OK|MB_ICONEXCLAMATION "$(ModKept)" /SD IDOK
    ${EndIf}
  ${EndIf}
SectionEnd

Section "un.$(SecApp)" UNSEC_APP
  SectionIn RO
  Call un.WaitForApp
  Delete "$INSTDIR\almanach.exe"
  Delete "$INSTDIR\FS25_Almanach.zip"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Almanach.lnk"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  ; identité des notifications, enregistrée par l'application
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\${APP_ID}"
SectionEnd

; décoché : on garde l'historique par défaut
Section /o "un.$(SecData)" UNSEC_DATA
  RMDir /r "$APPDATA\Almanach"
SectionEnd
