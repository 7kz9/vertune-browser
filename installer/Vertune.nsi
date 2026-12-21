Unicode true
Target amd64-unicode
!include "LogicLib.nsh"
!include "x64.nsh"
!include "FileFunc.nsh"
!include "WinMessages.nsh"
!include "MUI2.nsh"

!ifndef PAYLOAD
  !error "Provide the verified portable payload directory"
!endif
!ifndef OUTPUT
  !error "Provide output EXE path"
!endif

!define PRODUCT "Vertune 0.6.10"
!define VERSION "0.6.10"
!define APPKEY "Software\Vertune\Installer\0.6.10"
!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Vertune.Browser.0.6.10"
!define INSTAPP "$LOCALAPPDATA\Programs\Vertune\0.6.10"
!define STARTAPP "$SMPROGRAMS\Vertune.lnk"
!ifndef ART
  !define ART "${__FILEDIR__}/art"
!endif

Var Stage
Var Published
Var OwnAppKey
Var OwnUnKey
Var MadeFolder
Var Committed
Var LinkPath
Var LinkOwner
Var ShortcutTemp
Var ShortcutScratch
Var SetupStatus
Var FolderIssue
Var SuggestedDir
Var SuggestionParent
Var SuggestionIndex

Name "${PRODUCT} (Windows x64)"
OutFile "${OUTPUT}"
InstallDir "${INSTAPP}"
RequestExecutionLevel user
SetCompressor /SOLID lzma
CRCCheck force
ShowInstDetails show
ShowUninstDetails show
BrandingText "Vertune"
VIProductVersion "0.6.10.0"
VIAddVersionKey "ProductName" "Vertune"
VIAddVersionKey "FileDescription" "Vertune 0.6.10 Windows x64 setup"
VIAddVersionKey "FileVersion" "0.6.10"
VIAddVersionKey "ProductVersion" "0.6.10"
VIAddVersionKey "LegalCopyright" "Vertune contributors"
!define MUI_ICON "${PAYLOAD}/vertune.ico"
!define MUI_UNICON "${PAYLOAD}/vertune.ico"
!define MUI_TEXTCOLOR "SYSCLR:WINDOWTEXT"
!define MUI_BGCOLOR "SYSCLR:WINDOW"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "${ART}/header.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${ART}/wizard.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP_STRETCH AspectFitHeight

!define MUI_WELCOMEPAGE_TITLE "$(WelcomeTitle)"
!define MUI_WELCOMEPAGE_TEXT "$(WelcomeBody)"
!insertmacro MUI_PAGE_WELCOME

# NSIS uses its explicit native Install button on the final pre-install page.
!define MUI_PAGE_HEADER_TEXT "$(FolderTitle)"
!define MUI_PAGE_HEADER_SUBTEXT "$(FolderSubtitle)"
!define MUI_DIRECTORYPAGE_TEXT_TOP "$(FolderBody)"
!define MUI_DIRECTORYPAGE_TEXT_DESTINATION "$(FolderLabel)"
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE DirectoryPageLeave
!insertmacro MUI_PAGE_DIRECTORY

!define MUI_PAGE_HEADER_TEXT "$(ProgressTitle)"
!define MUI_PAGE_HEADER_SUBTEXT "$(ProgressSubtitle)"
!insertmacro MUI_PAGE_INSTFILES

!define MUI_FINISHPAGE_TITLE "$(FinishTitle)"
!define MUI_FINISHPAGE_TEXT "$(FinishBody)"
!define MUI_FINISHPAGE_NOAUTOCLOSE
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Russian"
!include "${__FILEDIR__}/Strings.nsh"

# Optional build-system hooks. In a release environment provide trusted
# Authenticode commands via protected build config, never keys in these files.
# NSIS passes the file in %1. Require the signer to return a status of 0.
!ifdef SIGN_UNINSTALLER
  !uninstfinalize '${SIGN_UNINSTALLER}' = 0
!endif
!ifdef SIGN_INSTALLER
  !finalize '${SIGN_INSTALLER}' = 0
!endif

# NSIS GetFullPathName fails for a path with a nonexistent portion.
# Win32 GetFullPathNameW normalizes absolute spelling without opening the path.
# $0 = input; $1 = normalized path or empty when invalid/too long.
!macro DefineNormalizePath prefix
Function ${prefix}NormalizePath
  StrCpy $1 ""
  StrCmp $0 "" reject
  System::Call 'kernel32::GetFullPathNameW(w r0,i ${NSIS_MAX_STRLEN},w .r1,p 0)i.r2'
  IntCmp $2 0 reject reject
  IntCmp $2 ${NSIS_MAX_STRLEN} reject good reject
reject:
  StrCpy $1 ""
good:
FunctionEnd
!macroend
!insertmacro DefineNormalizePath ""
!insertmacro DefineNormalizePath "un."

# Check each component in the canonical local path, not only the leaf. Do not
# follow reparse points, or let Setup land inside the browser's data profile.
# $0 = path; $1 = valid (1/0); $FolderIssue = localized reason on failure.
# Also uses $2, $3, $8, $9.
!macro DefinePathCheck prefix
Function ${prefix}SafePath
  StrCpy $1 0
  StrCpy $FolderIssue "$(LocalFolder)"
  StrCpy $2 $0 2 1
  StrCmp $2 ":\" 0 done
  StrCpy $2 $0 3
  System::Call 'kernel32::GetDriveTypeW(w r2)i.r3'
  StrCmp $3 3 local
  StrCmp $3 2 0 done
local:
  StrCpy $2 $0
again:
  StrCmp $2 "$LOCALAPPDATA\Luma" profile
  StrCmp $2 "$LOCALAPPDATA\Vertune" profile
  System::Call 'kernel32::GetFileAttributesW(w r2)i.r3 ?e'
  Pop $9
  IntCmp $3 -1 missing check_attributes check_attributes
check_attributes:
  IntOp $3 $3 & 0x410
  StrCmp $3 16 0 non_directory # normal directory, not a file or reparse point
  # On an undersized buffer Win32 returns the required length, including
  # the terminator. Never use missing/truncated text for profile exclusion.
  System::Call 'kernel32::GetLongPathNameW(w r2,w .r8,i ${NSIS_MAX_STRLEN})i.r9'
  IntCmp $9 0 path_unreadable path_unreadable
  IntCmp $9 ${NSIS_MAX_STRLEN} path_unreadable long_path_ok path_unreadable
long_path_ok:
  StrCmp $8 "$LOCALAPPDATA\Luma" profile
  StrCmp $8 "$LOCALAPPDATA\Vertune" profile
  Goto next_component
missing:
  StrCmp $9 2 next_component
  StrCmp $9 3 0 attributes_error
next_component:
  StrLen $3 $2
  IntCmp $3 3 valid done
  ${GetParent} "$2" $2
  StrLen $3 $2
  IntCmp $3 2 drive done again
drive:
  StrCpy $2 "$2\"
  Goto again
non_directory:
  StrCmp $3 0 file_component
  StrCpy $FolderIssue "$(FolderLink)"
  Goto done
file_component:
  StrCpy $FolderIssue "$(FolderFile)"
  Goto done
profile:
  StrCpy $FolderIssue "$(FolderProfile)"
  Goto done
attributes_error:
  StrCpy $FolderIssue "$(InspectFailed)"
  Goto done
path_unreadable:
  StrCpy $FolderIssue "$(CannotVerifyFolder)"
  Goto done
valid:
  StrCpy $1 1
  StrCpy $FolderIssue ""
done:
FunctionEnd
!macroend
!insertmacro DefinePathCheck ""
!insertmacro DefinePathCheck "un."

# The link may have been replaced by the user. Get its raw target without
# resolving it (no network or activation). Delete/replace only an exact match.
# $4 receives empty string or the expected canonical link target.
!macro DefineLinkRead prefix
Function ${prefix}ReadStartTarget
  StrCpy $4 ""
  IfFileExists "${STARTAPP}" 0 done
  System::Call 'ole32::CoInitializeEx(p 0,i 2)i.r0'
  IntCmp $0 0 init done init
init:
  System::Call 'ole32::CoCreateInstance(g "{00021401-0000-0000-C000-000000000046}",p 0,i 1,g "{000214F9-0000-0000-C000-000000000046}",*p .r1)i.r0'
  StrCmp $0 0 0 uninit
  System::Call '$1->0(g "{0000010B-0000-0000-C000-000000000046}",*p .r2)i.r0'
  StrCmp $0 0 0 linkrelease
  # IPersistFile::Load (STGM_READ); IShellLinkW::GetPath (SLGP_RAWPATH).
  System::Call '$2->5(w "${STARTAPP}",i 0)i.r0'
  StrCmp $0 0 0 filerelease
  System::Call '$1->3(w .r4,i ${NSIS_MAX_STRLEN},p 0,i 4)i.r0'
  StrCmp $0 0 0 invalid_link
  # Preserve personally customized shortcuts, even if they target Vertune.
  System::Call '$1->10(w .r7,i ${NSIS_MAX_STRLEN})i.r0'
  StrCmp $0 0 0 invalid_link
  StrCmp $7 "" 0 invalid_link
  ExpandEnvStrings $4 $4
  Goto filerelease
invalid_link:
  StrCpy $4 ""
filerelease:
  System::Call '$2->2()'
linkrelease:
  System::Call '$1->2()'
uninit:
  System::Call 'ole32::CoUninitialize()'
done:
FunctionEnd
!macroend
!insertmacro DefineLinkRead ""
!insertmacro DefineLinkRead "un."

Function .onInit
  SetShellVarContext current
  SetRegView 64
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "$(WrongArch)" /SD IDOK
    SetErrorLevel 1
    Abort
  ${EndIf}
  ReadRegStr $0 HKCU "${APPKEY}" "InstallDir"
  StrCmp $0 "" fresh
  MessageBox MB_OK|MB_ICONSTOP "$(AlreadyInstalled)" /SD IDOK
  SetErrorLevel 2
  Abort
fresh:
FunctionEnd

# $0 = requested path on entry, normalized path on return.
# $FolderIssue = localized error text or empty; $1 = 2 only when occupied.
# Keep this read-only so both the UI and the install section can use it.
Function ValidateDirectory
  Call NormalizePath
  StrCmp $1 "" invalid_path
  StrCpy $0 $1
  StrLen $2 $0
  IntCmp $2 3 drive_root invalid_path
  # The longest staged filename still has to fit Win32's normal MAX_PATH.
  IntCmp $2 180 path_length_ok path_length_ok long_install_path
path_length_ok:
  Call SafePath
  StrCmp $1 1 0 done
  # The exact directory may be missing, even if several ancestors are missing.
  StrCpy $2 $0
  System::Call 'kernel32::GetFileAttributesW(w r2)i.r3 ?e'
  Pop $9
  IntCmp $3 -1 leaf_missing inspect_dir inspect_dir
leaf_missing:
  StrCmp $9 2 available
  StrCmp $9 3 available inspect_failed
inspect_dir:
  # Ask Win32 why enumeration failed; an empty folder is not access denied.
  # WIN32_FIND_DATAW has eleven DWORDs before cFileName[260].
  System::Alloc 592
  Pop $5
  StrCmp $5 0 cannot_verify
  StrCpy $2 "$0\*"
  System::Call 'kernel32::FindFirstFileW(w r2,p r5)p.r7 ?e'
  Pop $9
  StrCmp $7 -1 first_error
  StrCmp $7 18446744073709551615 first_error
  StrCmp $7 0xFFFFFFFFFFFFFFFF first_error
entry:
  System::Call '*$5(i,i,i,i,i,i,i,i,i,i,i,&w260 .r6,&w14)'
  StrCmp $6 "." next
  StrCmp $6 ".." next
  System::Call 'kernel32::FindClose(p r7)'
  System::Free $5
  Goto occupied
next:
  System::Call 'kernel32::FindNextFileW(p r7,p r5)i.r3 ?e'
  Pop $9
  StrCmp $3 0 0 entry
  System::Call 'kernel32::FindClose(p r7)'
  System::Free $5
  StrCmp $9 18 available inspect_failed
first_error:
  System::Free $5
  StrCmp $9 2 available
  StrCmp $9 18 available inspect_failed
available:
  StrCpy $1 1
  StrCpy $FolderIssue ""
  Return
occupied:
  StrCpy $1 2
  StrCpy $FolderIssue "$(Occupied)"
  Return
cannot_verify:
  StrCpy $FolderIssue "$(CannotVerifyFolder)"
  Goto failed
inspect_failed:
  StrCpy $FolderIssue "$(InspectFailed)"
  Goto failed
long_install_path:
  StrCpy $FolderIssue "$(LongFolder)"
  Goto failed
drive_root:
  StrCpy $FolderIssue "$(DriveRoot)"
  Goto failed
invalid_path:
  StrCpy $FolderIssue "$(InvalidFolder)"
failed:
  StrCpy $1 0
done:
FunctionEnd

# Look for a new child, not an existing file/directory. This does not create
# or reserve anything. Revalidation at install time still guards against races.
Function SuggestNewDirectory
  StrCpy $SuggestedDir ""
  StrCpy $SuggestionParent $0
  StrCpy $2 $0 1 -1
  StrCmp $2 "\" 0 +2
  StrCpy $SuggestionParent $0 -1
  StrCpy $SuggestionIndex 1
try:
  StrCpy $0 "$SuggestionParent\Vertune"
  StrCmp $SuggestionIndex 1 check
  StrCpy $0 "$0-$SuggestionIndex"
check:
  Call ValidateDirectory
  StrCmp $1 1 0 next
  System::Call 'kernel32::GetFileAttributesW(w r0)i.r3 ?e'
  Pop $9
  IntCmp $3 -1 missing next next
missing:
  StrCmp $9 2 0 next # filename absent, parent still exists
  StrCpy $SuggestedDir $0
  Return
next:
  IntOp $SuggestionIndex $SuggestionIndex + 1
  IntCmp $SuggestionIndex 10 try try
FunctionEnd

Function DirectoryPageLeave
  StrCpy $0 $INSTDIR
  Call ValidateDirectory
  StrCmp $1 1 done
  StrCmp $1 2 0 rejected
  Call SuggestNewDirectory
  StrCpy $FolderIssue "$(Occupied)"
  StrCmp $SuggestedDir "" rejected
  MessageBox MB_YESNO|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "$(OfferFolder)" /SD IDNO IDYES select
  Abort
select:
  # Update the native field too: NSIS rereads it on page changes.
  StrCpy $INSTDIR $SuggestedDir
  SendMessage $mui.DirectoryPage.Directory ${WM_SETTEXT} 0 "STR:$SuggestedDir"
  # Stay on this page even after accepting. The user still clicks Install.
  Abort
rejected:
  MessageBox MB_OK|MB_ICONSTOP "$FolderIssue" /SD IDOK
  Abort
done:
FunctionEnd

Function ConfirmDirectory
  StrCpy $0 $INSTDIR
  Call ValidateDirectory
  StrCmp $1 1 accepted
  MessageBox MB_OK|MB_ICONSTOP "$FolderIssue" /SD IDOK
  SetErrorLevel 2
  Abort
accepted:
  StrCpy $INSTDIR $0
FunctionEnd

!include "${__FILEDIR__}/Install.nsh"

Function un.onInit
  SetShellVarContext current
  SetRegView 64
  # Both the on-disk uninstaller's directory and registration must agree.
  ReadRegStr $5 HKCU "${APPKEY}" "InstallDir"
  StrCmp $5 "" refused
  StrCpy $0 $INSTDIR
  Call un.NormalizePath
  StrCmp $1 "" refused
  StrCpy $INSTDIR $1
  StrCmp $INSTDIR $5 0 refused
  StrCpy $0 $INSTDIR
  Call un.SafePath
  StrCmp $1 1 0 refused
  StrCpy $0 "$INSTDIR\licenses"
  Call un.SafePath
  StrCmp $1 1 0 refused
  StrCpy $0 "$INSTDIR\ExampleExtension"
  Call un.SafePath
  StrCmp $1 1 0 refused
  Return
refused:
  MessageBox MB_OK|MB_ICONSTOP "$(UninstallRefused)" /SD IDOK
  SetErrorLevel 1
  Abort
FunctionEnd

Section "Uninstall"
  Call un.ReadStartTarget
  StrCpy $7 $4
  # Refuse to leave a misleading uninstalled entry if the running EXE is in use.
  ClearErrors
  Delete "$INSTDIR\vertune.exe"
  IfErrors locked
  ClearErrors
  Delete "$INSTDIR\WebView2Loader.dll"
  IfErrors locked
  Delete "$INSTDIR\vertune.ico"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\Private.cmd"
  Delete "$INSTDIR\SafeMode.cmd"
  Delete "$INSTDIR\SmokeTest.ps1"
  Delete "$INSTDIR\licenses\Lucide.txt"
  Delete "$INSTDIR\licenses\cargo-windows-x64-notices.txt"
  Delete "$INSTDIR\licenses\Microsoft.Web.WebView2-1.0.2592.51-LICENSE.txt"
  Delete "$INSTDIR\licenses\Microsoft.Web.WebView2-1.0.2592.51-NOTICE.txt"
  Delete "$INSTDIR\licenses\AdAway-hosts.txt"
  Delete "$INSTDIR\licenses\AdAway-NOTICE.txt"
  Delete "$INSTDIR\licenses\CC-BY-3.0.txt"
  Delete "$INSTDIR\ExampleExtension\manifest.json"
  Delete "$INSTDIR\ExampleExtension\theme.css"
  StrCmp $7 "$INSTDIR\vertune.exe" 0 +2
  Delete "${STARTAPP}"
  DeleteRegKey HKCU "${UNKEY}"
  DeleteRegKey HKCU "${APPKEY}"
  Delete "$INSTDIR\Uninstall.exe"
  # Never recurse; unrelated files or newly added folders remain untouched.
  RMDir "$INSTDIR\licenses"
  RMDir "$INSTDIR\ExampleExtension"
  RMDir "$INSTDIR"
  Goto done
locked:
  MessageBox MB_OK|MB_ICONSTOP "$(CloseWindows)" /SD IDOK
  SetErrorLevel 3
  Abort
done:
SectionEnd
