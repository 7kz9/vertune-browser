# Names published at the installation root; directory groups move as units.
!macro InstalledEntries ACTION
  !insertmacro ${ACTION} "vertune.exe" 1
  !insertmacro ${ACTION} "WebView2Loader.dll" 2
  !insertmacro ${ACTION} "vertune.ico" 4
  !insertmacro ${ACTION} "README.md" 8
  !insertmacro ${ACTION} "LICENSE" 16
  !insertmacro ${ACTION} "Private.cmd" 32
  !insertmacro ${ACTION} "SafeMode.cmd" 64
  !insertmacro ${ACTION} "SmokeTest.ps1" 128
  !insertmacro ${ACTION} "licenses" 256
  !insertmacro ${ACTION} "ExampleExtension" 512
  !insertmacro ${ACTION} "Uninstall.exe" 1024
!macroend

!macro PublishEntry NAME BIT
  # The staging directory resides on the destination volume. MoveFileW never
  # replaces an existing destination, including directories.
  System::Call 'kernel32::MoveFileW(w "$Stage\${NAME}",w "$INSTDIR\${NAME}")i.r0'
  StrCmp $0 0 install_failed
  IntOp $Published $Published | ${BIT}
!macroend

!macro RollBackEntry NAME BIT
  IntOp $0 $Published & ${BIT}
  ${If} $0 <> 0
    System::Call 'kernel32::MoveFileW(w "$INSTDIR\${NAME}",w "$Stage\${NAME}")i.r0'
    ${If} $0 <> 0
      IntOp $Published $Published ^ ${BIT}
    ${EndIf}
  ${EndIf}
!macroend

# RegCreateKeyEx requires the sign-extended HKEY_CURRENT_USER on 64-bit.
# KEY_READ | KEY_WRITE | KEY_WOW64_64KEY = 0x2011f.
!macro OwnNewRegistration KEY OWNERSHIP
  System::Call 'advapi32::RegCreateKeyExW(p -2147483647,w "${KEY}",i 0,p 0,i 0,i 0x2011f,p 0,*p .r1,*i .r2)i.r0'
  StrCmp $0 0 0 install_failed
  System::Call 'advapi32::RegCloseKey(p r1)'
  StrCmp $2 1 0 install_failed # REG_CREATED_NEW_KEY, not REG_OPENED_EXISTING_KEY
  StrCpy ${OWNERSHIP} 1
!macroend

Function RemoveStagingFiles
  ${If} $Stage != ""
    Delete "$Stage\vertune.exe"
    Delete "$Stage\WebView2Loader.dll"
    Delete "$Stage\vertune.ico"
    Delete "$Stage\README.md"
    Delete "$Stage\LICENSE"
    Delete "$Stage\Private.cmd"
    Delete "$Stage\SafeMode.cmd"
    Delete "$Stage\SmokeTest.ps1"
    Delete "$Stage\Uninstall.exe"
    Delete "$Stage\licenses\Lucide.txt"
    Delete "$Stage\licenses\cargo-windows-x64-notices.txt"
    Delete "$Stage\licenses\Microsoft.Web.WebView2-1.0.2592.51-LICENSE.txt"
    Delete "$Stage\licenses\Microsoft.Web.WebView2-1.0.2592.51-NOTICE.txt"
    Delete "$Stage\licenses\AdAway-hosts.txt"
    Delete "$Stage\licenses\AdAway-NOTICE.txt"
    Delete "$Stage\licenses\CC-BY-3.0.txt"
    Delete "$Stage\ExampleExtension\manifest.json"
    Delete "$Stage\ExampleExtension\theme.css"
    RMDir "$Stage\licenses"
    RMDir "$Stage\ExampleExtension"
    RMDir "$Stage"
    StrCpy $Stage ""
  ${EndIf}
FunctionEnd

Function RollBackSetup
  StrCmp $Committed 1 done
  SetOutPath "$TEMP"
  ${If} $Stage != ""
    !insertmacro InstalledEntries RollBackEntry
    Call RemoveStagingFiles
  ${EndIf}
  ${If} $OwnAppKey == 1
    DeleteRegValue HKCU "${APPKEY}" "InstallDir"
    DeleteRegKey /ifempty HKCU "${APPKEY}"
    StrCpy $OwnAppKey 0
  ${EndIf}
  ${If} $OwnUnKey == 1
    DeleteRegValue HKCU "${UNKEY}" "DisplayName"
    DeleteRegValue HKCU "${UNKEY}" "DisplayVersion"
    DeleteRegValue HKCU "${UNKEY}" "DisplayIcon"
    DeleteRegValue HKCU "${UNKEY}" "InstallLocation"
    DeleteRegValue HKCU "${UNKEY}" "UninstallString"
    DeleteRegValue HKCU "${UNKEY}" "QuietUninstallString"
    DeleteRegValue HKCU "${UNKEY}" "NoModify"
    DeleteRegValue HKCU "${UNKEY}" "NoRepair"
    DeleteRegKey /ifempty HKCU "${UNKEY}"
    StrCpy $OwnUnKey 0
  ${EndIf}
  ${If} $MadeFolder == 1
    RMDir "$INSTDIR"
    StrCpy $MadeFolder 0
  ${EndIf}
done:
FunctionEnd

Function .onInstFailed
  Call RollBackSetup
FunctionEnd

!macro CheckKnownShortcut VERSION
  ${If} $LinkOwner != 1
    ReadRegStr $6 HKCU "Software\Vertune\Installer\${VERSION}" "InstallDir"
    ${If} $6 != ""
    ${AndIf} $LinkPath == "$6\vertune.exe"
      ReadRegStr $7 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Vertune.Browser.${VERSION}" "InstallLocation"
      ${If} $7 == $6
        StrCpy $0 $6
        Call SafePath
        ${If} $1 == 1
        ${AndIf} ${FileExists} "$6\vertune.exe"
        ${AndIf} ${FileExists} "$6\Uninstall.exe"
          StrCpy $LinkOwner 1
        ${EndIf}
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

Function InspectPreviousShortcut
  StrCpy $LinkOwner 0
  Call ReadStartTarget
  StrCmp $4 "" unknown
  StrCpy $LinkPath $4
  !insertmacro CheckKnownShortcut "0.5.9"
  !insertmacro CheckKnownShortcut "0.5.8"
  !insertmacro CheckKnownShortcut "0.5.7"
  !insertmacro CheckKnownShortcut "0.5.6"
  !insertmacro CheckKnownShortcut "0.5.5"
  !insertmacro CheckKnownShortcut "0.5.4"
unknown:
FunctionEnd

Function InstallStartShortcut
  StrCpy $SetupStatus "$(StartUnavailable)"
  # Write on the Start menu volume first. Only the completed shortcut is moved.
  System::Call 'kernel32::GetTempFileNameW(w "$SMPROGRAMS",w "VRT",i 0,w .r0)i.r1'
  StrCmp $1 0 done
  StrCpy $ShortcutTemp $0
  StrCpy $ShortcutScratch ""
  IfFileExists "$ShortcutTemp.lnk" cleanup
  StrCpy $ShortcutScratch "$ShortcutTemp.lnk"
  ClearErrors
  CreateShortCut "$ShortcutScratch" "$INSTDIR\vertune.exe" "" "$INSTDIR\vertune.ico" 0
  IfErrors cleanup
  IfFileExists "${STARTAPP}" check_existing new_link
check_existing:
  Call InspectPreviousShortcut
  StrCmp $LinkOwner 1 0 cleanup
  # A failed MoveFileEx leaves the recognized older shortcut in place.
  System::Call 'kernel32::MoveFileExW(w "$ShortcutScratch",w "${STARTAPP}",i 1)i.r0'
  Goto result
new_link:
  System::Call 'kernel32::MoveFileW(w "$ShortcutScratch",w "${STARTAPP}")i.r0'
result:
  ${If} $0 <> 0
    StrCpy $SetupStatus "$(StartReady)"
  ${EndIf}
cleanup:
  ${If} $ShortcutScratch != ""
    Delete "$ShortcutScratch"
  ${EndIf}
  Delete "$ShortcutTemp"
done:
FunctionEnd

Section "Vertune"
  # Re-check when committing, including /S and command-line /D.
  Call ConfirmDirectory
  StrCpy $Published 0
  StrCpy $MadeFolder 0
  StrCpy $OwnAppKey 0
  StrCpy $OwnUnKey 0
  StrCpy $Committed 0
  StrCpy $Stage ""
  System::Call 'kernel32::GetFileAttributesW(w "$INSTDIR")i.r0'
  IntCmp $0 -1 create_folder existing_folder existing_folder
create_folder:
  ${GetParent} "$INSTDIR" $0
  ClearErrors
  SetOutPath "$0"
  IfErrors install_failed
  System::Call 'kernel32::CreateDirectoryW(w "$INSTDIR",p 0)i.r0'
  StrCmp $0 0 install_failed
  StrCpy $MadeFolder 1
existing_folder:
  StrCpy $0 $INSTDIR
  Call SafePath
  StrCmp $1 1 0 install_failed

  # GetTempFileNameW reserves a private leaf on the destination volume. Replace
  # the marker with a directory; if creation fails, that leaf is not ours.
  System::Call 'kernel32::GetTempFileNameW(w "$INSTDIR",w "VRT",i 0,w .r0)i.r1'
  StrCmp $1 0 install_failed
  StrCpy $6 $0
  System::Call 'kernel32::DeleteFileW(w r6)i.r0'
  StrCmp $0 0 install_failed
  System::Call 'kernel32::CreateDirectoryW(w r6,p 0)i.r0'
  StrCmp $0 0 install_failed
  StrCpy $Stage $6
  SetOverwrite off
  ClearErrors
  SetOutPath "$Stage"
  IfErrors install_failed
  File "${PAYLOAD}/vertune.exe"
  File "${PAYLOAD}/WebView2Loader.dll"
  File "${PAYLOAD}/vertune.ico"
  File "${PAYLOAD}/README.md"
  File "${PAYLOAD}/LICENSE"
  File "${PAYLOAD}/Private.cmd"
  File "${PAYLOAD}/SafeMode.cmd"
  File "${PAYLOAD}/SmokeTest.ps1"
  IfErrors install_failed
  SetOutPath "$Stage\licenses"
  IfErrors install_failed
  File "${PAYLOAD}/licenses/Lucide.txt"
  File "${PAYLOAD}/licenses/cargo-windows-x64-notices.txt"
  File "${PAYLOAD}/licenses/Microsoft.Web.WebView2-1.0.2592.51-LICENSE.txt"
  File "${PAYLOAD}/licenses/Microsoft.Web.WebView2-1.0.2592.51-NOTICE.txt"
  File "${PAYLOAD}/licenses/AdAway-hosts.txt"
  File "${PAYLOAD}/licenses/AdAway-NOTICE.txt"
  File "${PAYLOAD}/licenses/CC-BY-3.0.txt"
  IfErrors install_failed
  SetOutPath "$Stage\ExampleExtension"
  IfErrors install_failed
  File "${PAYLOAD}/ExampleExtension/manifest.json"
  File "${PAYLOAD}/ExampleExtension/theme.css"
  IfErrors install_failed
  SetOutPath "$INSTDIR"
  IfErrors install_failed
  WriteUninstaller "$Stage\Uninstall.exe"
  IfErrors install_failed

  StrCpy $0 $Stage
  Call SafePath
  StrCmp $1 1 0 install_failed
  !insertmacro InstalledEntries PublishEntry
  !insertmacro OwnNewRegistration "${APPKEY}" $OwnAppKey
  !insertmacro OwnNewRegistration "${UNKEY}" $OwnUnKey
  ClearErrors
  WriteRegStr HKCU "${APPKEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "DisplayName" "${PRODUCT} (x64)"
  WriteRegStr HKCU "${UNKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNKEY}" "DisplayIcon" "$INSTDIR\vertune.ico"
  WriteRegStr HKCU "${UNKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNKEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNKEY}" "NoRepair" 1
  IfErrors install_failed
  StrCpy $Committed 1
  Call RemoveStagingFiles
  Call InstallStartShortcut
  SetErrorLevel 0
  Goto install_done
install_failed:
  Call RollBackSetup
  MessageBox MB_OK|MB_ICONSTOP "$(InstallFailed)" /SD IDOK
  SetErrorLevel 3
  Abort
install_done:
SectionEnd
