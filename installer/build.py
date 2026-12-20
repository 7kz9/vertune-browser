"""Build the per-user offline setup from a known portable ZIP (Python 3.11+)."""
import argparse
from hashlib import sha256
import os
import shutil
from pathlib import Path
import struct
import subprocess
from tempfile import TemporaryDirectory
from zipfile import ZipFile

VERSION = "0.5.10"
PRODUCT = f"Vertune-{VERSION}"
FILES = (
    "vertune.exe", "WebView2Loader.dll", "vertune.ico", "README.md", "LICENSE", "Private.cmd",
    "SafeMode.cmd", "SmokeTest.ps1", "licenses/Lucide.txt", "licenses/cargo-windows-x64-notices.txt",
    "licenses/Microsoft.Web.WebView2-1.0.2592.51-LICENSE.txt",
    "licenses/Microsoft.Web.WebView2-1.0.2592.51-NOTICE.txt",
    "licenses/AdAway-hosts.txt", "licenses/AdAway-NOTICE.txt", "licenses/CC-BY-3.0.txt",
    "ExampleExtension/manifest.json", "ExampleExtension/theme.css",
)

def pe64(data):
    if len(data) < 64 or data[:2] != b"MZ":
        raise ValueError("Missing or invalid Windows executable header.")
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if pe + 26 > len(data) or data[pe:pe+4] != b"PE\0\0":
        raise ValueError("Invalid PE signature.")
    if (struct.unpack_from("<H", data, pe+4)[0] != 0x8664
        or struct.unpack_from("<H", data, pe+24)[0] != 0x20B):
        raise ValueError("Expected AMD64 PE32+.")

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--portable", required=True, type=Path)
    parser.add_argument("--sha256", required=True, help="Expected digest of the input release ZIP")
    parser.add_argument("--makensis", default="makensis")
    parser.add_argument("--nsis-dir", type=Path, help="NSIS data directory for a local extracted compiler")
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--sign-installer-command", help="Trusted NSIS !finalize command; %%1 is the file")
    parser.add_argument("--sign-uninstaller-command", help="Trusted NSIS !uninstfinalize command; %%1 is the file")
    args = parser.parse_args()
    if bool(args.sign_installer_command) != bool(args.sign_uninstaller_command):
        parser.error("Provide both signing commands or neither.")
    digest = sha256(args.portable.read_bytes()).hexdigest()
    if digest != args.sha256.lower():
        raise SystemExit("Portable ZIP did not match the specified SHA-256.")
    out = args.out.resolve()
    if out.exists():
        raise SystemExit("Refusing to overwrite an existing output.")
    out.parent.mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    if args.nsis_dir:
        env["NSISDIR"] = str(args.nsis_dir.resolve())
    script = Path(__file__).with_name("Vertune.nsi").resolve()
    with TemporaryDirectory(prefix="vertune-payload-",dir=str(out.parent)) as temp, ZipFile(args.portable) as zp:
        expected = [f"{PRODUCT}/{f}" for f in FILES]
        actual = [i.filename for i in zp.infolist() if not i.is_dir()]
        if sorted(actual) != sorted(expected):
            raise SystemExit("Unexpected file list in release ZIP")
        if zp.testzip() is not None:
            raise SystemExit("Damaged input ZIP")
        for name in expected:
            file = Path(temp, name)
            contents = zp.read(name)
            if name.endswith((".dll", ".exe")):
                pe64(contents)
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(contents)
            os.utime(file, (946684800, 946684800))  # fixed payload metadata, 2000-01-01 UTC
        version_dir = Path(temp, PRODUCT)
        src_art = script.parent / "art"
        if (version_dir / "vertune.ico").read_bytes() != (src_art / "vertune.ico").read_bytes():
            raise SystemExit("Portable and wizard icon differ; regenerate the wizard artwork.")
        art = Path(temp, "artwork")
        art.mkdir()
        for filename in ("header.bmp", "wizard.bmp"):
            f = art / filename
            shutil.copyfile(src_art / filename, f)
            os.utime(f, (946684800, 946684800))
        exe = (version_dir / "vertune.exe").read_bytes()
        if (VERSION + "\0").encode("utf-16le") not in exe:
            raise SystemExit("Wrong payload version")
        # Debian uses -D; native MakeNSIS accepts /D. No shell is used.
        option = "/" if os.name == "nt" else "-"
        cmd = [args.makensis, option+"WX", option+"V2", option+f"DPAYLOAD={version_dir}",
               option+f"DART={art}", option+f"DOUTPUT={out}"]
        if args.sign_installer_command:
            cmd.extend((option + "DSIGN_INSTALLER=" + args.sign_installer_command,
                        option + "DSIGN_UNINSTALLER=" + args.sign_uninstaller_command))
        subprocess.run([*cmd, str(script)], check=True, env=env)
    data = out.read_bytes()
    pe64(data)
    if b'requestedExecutionLevel level="asInvoker"' not in data:
        raise SystemExit("Per-user setup is missing asInvoker execution manifest")
    print(f"{sha256(data).hexdigest()}  {out.name}")

if __name__ == "__main__":
    main()
