"""Static transaction wiring + fault-injection model. Does not run Windows/NSIS."""
from pathlib import Path, PureWindowsPath
import re
import runpy

root=Path(__file__).parent
install=(root/"Install.nsh").read_text()
main=(root/"Vertune.nsi").read_text()
build=runpy.run_path(str(root/"build.py"))["FILES"]

def macro(name):
    return re.search(rf"!macro {name}(?: [^\n]+)?\n(.*?)!macroend", install, re.S)[1]
units=re.findall(r'"\s?([^"\n]+)" (\d+)',macro("InstalledEntries"))
flags=[int(flag) for _,flag in units]
assert len(units)==11 and all(n & (n-1)==0 for n in flags) and len(flags)==len(set(flags))
payload=set(build)|{"Uninstall.exe"}
assert {item.split("/")[0] for item in payload}=={name for name,_ in units}
prepare=re.search(r'Section "Vertune"\n(.*?)SectionEnd',install,re.S)[1]
extract=re.findall(r'  File "\$\{PAYLOAD\}/([^"\n]+)"',prepare)
assert set(extract)==set(build) and len(extract)==len(build)==17
rollback_staging=re.search(r'Function RemoveStagingFiles\n(.*?)FunctionEnd',install,re.S)[1]
assert set(f.replace("\\","/") for f in re.findall(r'  +Delete "\$Stage\\(.+)"',rollback_staging))==payload
assert "RMDir /r" not in install and 'Delete "$INSTDIR\\' not in install
assert 'MoveFileW' in macro('PublishEntry') and 'MoveFileExW' not in macro('PublishEntry')
assert macro('PublishEntry').index('StrCmp $0 0 install_failed') < macro('PublishEntry').index('IntOp $Published')
assert 'IntOp $0 $Published &' in macro('RollBackEntry')
assert 'REG_CREATED_NEW_KEY' in macro('OwnNewRegistration')

for failure in range(len(units)+1):
    for collision in [False, True]:
        # Stage always has the complete 17-file payload and uninstaller.
        stage={unit:"ours" for unit,_ in units}
        dest={"User data":"foreign"}
        if collision and failure<len(units):
            dest[units[failure][0]]="foreign"
        original=dest.copy()
        bits=0
        for i,(name,bit) in enumerate(units):
            if i>=failure or name in dest:
                break
            dest[name]=stage.pop(name)
            bits|=int(bit)
        # Model any one publish failure, or registry failure after publishing.
        for name,bit in units:
            if bits&int(bit) and name not in stage:
                stage[name]=dest.pop(name)
        assert dest==original
        assert set(stage)=={name for name,_ in units}
assert prepare.index('WriteUninstaller') < prepare.index('InstalledEntries PublishEntry')
assert prepare.index('InstalledEntries PublishEntry') < prepare.index('StrCpy $Committed 1')
assert prepare.index('StrCpy $Committed 1') < prepare.index('Call InstallStartShortcut')
assert 'Call RollBackSetup' in re.search(r'Function \.onInstFailed(.*?)FunctionEnd',install,re.S)[1]
assert 'StrCmp $7 "" 0 invalid_link' in main # preserve custom shortcut arguments
assert 'MoveFileExW' in install and not re.search(r'Delete "\$\{STARTAPP\}"',install)
assert "0.5.6" in re.findall(r'CheckKnownShortcut "([^"]+)"',install)
assert 'Software\\Vertune\\Installer\\' in macro('CheckKnownShortcut')
assert "InstallLocation" in macro('CheckKnownShortcut')
assert 'Uninstall.exe' in macro('CheckKnownShortcut')
assert 'Call SafePath' in macro('CheckKnownShortcut')
assert r'!insertmacro MUI_PAGE_WELCOME' in main and r'!insertmacro MUI_PAGE_FINISH' in main
assert "SYSCLR:WINDOWTEXT" in main and "SYSCLR:WINDOW" in main
# Check the NSIS wiring separately from this read-only suggestion model.
def function(script, name):
    return re.search(rf'^Function {re.escape(name)}\n(.*?)^FunctionEnd', script, re.S | re.M)[1]

validate = function(main, "ValidateDirectory")
page = function(main, "DirectoryPageLeave")
suggest = function(main, "SuggestNewDirectory")
confirm = function(main, "ConfirmDirectory")
assert "Call SafePath" in validate
path_check = re.search(r"!macro DefinePathCheck prefix\n(.*?)!macroend", main, re.S)[1]
for reason in ("LocalFolder", "FolderLink", "FolderFile", "FolderProfile", "CannotVerifyFolder"):
    assert f"$({reason})" in path_check
lang = (root/"Strings.nsh").read_text()
for reason in ("LocalFolder", "FolderLink", "FolderFile", "FolderProfile", "CannotVerifyFolder",
               "DriveRoot", "InvalidFolder", "LongFolder", "InspectFailed", "Occupied", "OfferFolder"):
    assert re.findall(rf"^LangString {reason} \$\{{LANG_(ENGLISH|RUSSIAN)\}}", lang, re.M) == [
        "ENGLISH", "RUSSIAN"
    ]
assert page.index("Call ValidateDirectory") < page.index("StrCmp $1 2 0 rejected")
assert page.index("StrCmp $1 2 0 rejected") < page.index("Call SuggestNewDirectory")
assert "MB_DEFBUTTON2" in page and "WM_SETTEXT" in page
assert re.search(r"^select:\n.*?WM_SETTEXT.*?\n  Abort\n", page, re.S | re.M)
assert page.count("Abort") == 3 and "CreateDirectoryW" not in page
assert "Call ValidateDirectory" in suggest and "StrCmp $9 2 0 next" in suggest
assert all(cmd not in suggest for cmd in ("CreateDirectoryW", "SetOutPath", "WriteReg", "FileOpen"))
assert "IntCmp $SuggestionIndex 10 try try" in suggest
assert "Call ValidateDirectory" in confirm and "Call SuggestNewDirectory" not in confirm
assert prepare.index("Call ConfirmDirectory") < prepare.index("CreateDirectoryW")

def offer(parent, entries):
    parent = PureWindowsPath(parent)
    for n in range(1, 11):
        child = parent / ("Vertune" if n == 1 else f"Vertune-{n}")
        if len(str(child).encode("utf-16-le")) // 2 <= 180 and entries.get(child, "missing") == "missing":
            return child
    return None

parent = PureWindowsPath(r"C:\Папка уже занята")
assert offer(parent, {}) == parent / "Vertune"
for occupied in ("file", "empty", "occupied", "link", "denied"):
    entries = {parent / "Vertune": occupied}
    assert offer(parent, entries) == parent / "Vertune-2"
    assert entries == {parent / "Vertune": occupied}
names = ["Vertune", *(f"Vertune-{i}" for i in range(2, 11))]
assert offer(parent, {parent / name: "file" for name in names[:-1]}) == parent / names[-1]
assert offer(parent, {parent / name: "file" for name in names}) is None
assert offer("C:\\" + "x" * 169, {}) == PureWindowsPath("C:\\" + "x" * 169) / "Vertune"
assert offer("C:\\" + "x" * 170, {}) is None
print("PASS: localized path errors and 10 modeled non-overwriting folder suggestions")
print("PASS: 17 input files, 11 publish units, 24 modeled rollback/collision cases, localized accessible MUI2, exact shortcut ownership checks")
