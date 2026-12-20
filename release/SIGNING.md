# Windows release signing

This release is unsigned. Do not instruct users to disable SmartScreen, install a
test certificate, or trust an unknown publisher.

The project-owned code is MIT. The Microsoft WebView2 runtime is installed
separately, and the bundled Microsoft loader keeps its own notices and original
signature, if present. Do not sign third-party binaries as Vertune.

For production, choose a publicly trusted Authenticode signing service, verify
the public publisher display name before enrolling, and authorize release approvals
in that account. The signing key stays with the provider or in a hardware-backed
store. Do not put keys, secrets or identity documents in this repository.

1. Build the Windows x64 browser in CI from the version tag. Sign the project's
   `vertune.exe` using SHA-256 and the provider's RFC 3161 timestamp service.
2. Build the setup around the signed portable payload. Configure the NSIS signing
   step to sign the generated `Uninstall.exe` before embedding it; sign the outer
   setup EXE only after the installer contents are final. Use the same approved
   publisher and timestamps. Do not patch any signed PE afterward.
3. On a clean Windows system, use `signtool verify /pa /v /tw <file>` on the
   browser, setup and installed uninstaller. Check the expected publisher and
   timestamp, then run install, update and uninstall on synthetic data.
4. Only then ZIP the final signed files and recompute SHA-256 for each released
   archive. An archive hash is not an Authenticode signature.

See [Microsoft's SignTool guidance](https://learn.microsoft.com/en-us/windows/win32/seccrypto/using-signtool-to-sign-a-file)
and [SignPath Foundation's eligibility requirements](https://signpath.org/terms).
The foundation decides project eligibility, including whether the separately
licensed WebView2 loader qualifies for its system library exception.
