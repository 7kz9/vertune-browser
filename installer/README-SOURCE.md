# Vertune 0.6.10 Windows x64 setup

The installer uses NSIS 3.11 or newer (AMD64 Unicode), Python 3.11+, and the
unmodified corresponding Windows x64 portable ZIP. It is per-user, offline,
and does not change browser associations or install WebView2.

## Build and verify

```sh
python3 build.py --portable Vertune-0.6.10-Windows-x64.zip \
  --sha256 <verified-portable-ZIP-digest> \
  --out dist/Vertune-0.6.10-Setup-Windows-x64.exe
python3 test-setup-model.py
python3 package-delivery.py --exe dist/Vertune-0.6.10-Setup-Windows-x64.exe \
  --portable Vertune-0.6.10-Windows-x64.zip --license-dir path/to/approved/licenses \
  --sevenzip /path/to/7z --output-dir dist
```

Use the seven approved third-party notices from the same portable build. For a
relocated NSIS install, use --makensis and --nsis-dir. The build compares the
portable ZIP digest, version, file list, PE architecture and icon. Packaging
extracts the NSIS output and byte-compares every browser file and wizard image.
The transaction test models fault injection and file collisions; it does not
execute Win32 calls.

### Optional Authenticode signing

The default build stays unsigned. In a trusted Windows build pipeline, use both
--sign-uninstaller-command and --sign-installer-command with approved signing
helpers. NSIS passes the artifact as %1 and checks the helper exit status. The
first helper signs the uninstaller before it is embedded; the second signs the
outer setup. Keep certificate credentials out of arguments and the repo. Use
your normal signing provider and verify both signatures on Windows. The portable
browser is a separate artifact and is not changed by signing the setup.

## UI and install behavior

The native four-page NSIS Modern UI 2 wizard uses Windows system colors for text
and form controls alongside decorative Vertune artwork. It supports English and
Russian. The first page does not install anything; the directory page ends in
an explicit Install button. Setup does not automatically launch the browser.
Microsoft Edge WebView2 Runtime must already be installed.

The default location is %LOCALAPPDATA%\Programs\Vertune\0.6.10. A custom local
folder may have spaces; it must be empty or new, outside the browser's data
profile, and have no file-system links on its path. Very long paths are rejected
before setup to keep payload file paths within Win32 limits. If the selected
folder already has files, Setup can suggest a new subfolder (Vertune, Vertune-2,
and so on). Accepting the suggestion only updates the path. Review it and click
Install again to begin. The installer rechecks the chosen path immediately
before writing anything; silent installs never choose a different folder.

Setup stages files on the destination volume, publishes them without
overwriting, and rolls back only its own published files on a normal reported
failure. Power loss or a forcibly terminated installer may leave an incomplete
directory. Reinstallation is refused if the same version is already registered.
The Start menu shortcut is named **Vertune**. Setup replaces a prior plain link
only if it targets an intact, matching registered Vertune installation and has
no custom parameters. It leaves other shortcuts alone. Uninstall removes only
this version's files and its own shortcut. The prior installation, user profile,
and user-added files are retained. Close older browser windows before starting.

## Original artwork and licensing

The violet orbit illustrations were made for Vertune Setup from procedural
geometry, using the existing project-owned Vertune app icon as their only input.
The BMPs are embedded. To regenerate with Python and Pillow:

```sh
python3 art/generate.py --icon art/vertune.ico
```

Project-owned installer code and artwork are under MIT (see LICENSE).
Application dependencies keep their original notices.

## Native smoke tests to run before a general release

On Windows x64 with WebView2 and an ordinary user account, test the welcome,
Cancel, explicit Install, entry choice, Install and Finish. Test a new folder,
a pre-created empty folder, a nonempty folder containing an existing Vertune
child, and a folder with spaces and Cyrillic characters. For the nonempty
folder, first decline the suggested subfolder, then accept it and verify that
the path changes but no files are created until Install is clicked again. Test
Cancel after accepting the suggestion, the drive root, the profile path and a
junction on the selected path. Check localized text and keyboard navigation at
Windows scaling of 100%, 150% and 200% and in Windows contrast themes; verify
no elevation or network downloads. Verify the app launches and uninstalls
without removing the user profile. Compare the Start menu shortcut after
upgrading directly from 0.5.6 and after installing over a customized shortcut.
Test retry after an interrupted write and verify that unrelated files are not
deleted. Do not bypass Windows security policy to run unsigned software.
