"""Verify extracted NSIS payload bit-for-bit, then create the two delivery ZIPs."""
from hashlib import sha256
from pathlib import Path
import re
import argparse, subprocess
from tempfile import TemporaryDirectory
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED
from build import FILES, PRODUCT, pe64

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--exe', type=Path, required=True)
    p.add_argument('--portable', type=Path, required=True)
    p.add_argument('--sevenzip', default='7zz')
    p.add_argument('--output-dir', type=Path, required=True)
    p.add_argument('--license-dir', type=Path, help='Approved flattened license directory for byte comparison')
    a=p.parse_args()
    base=Path(__file__).parent
    data=a.exe.read_bytes()
    pe64(data)
    if b'requestedExecutionLevel level="asInvoker"' not in data:
        raise SystemExit("Incorrect installer execution manifest")
    if "Vertune".encode("utf-16le") not in data:
        raise SystemExit("Incorrect installer product resource")
    with TemporaryDirectory(prefix="nsis-qa-", dir=a.output_dir) as d, ZipFile(a.portable) as src:
        pth=Path(d)
        license_text = src.read(f"{PRODUCT}/LICENSE")
        subprocess.run([a.sevenzip,'x','-y','-o'+d,str(a.exe.resolve())],
                       check=True,capture_output=True)
        candidates = [p.parent for p in pth.rglob("vertune.exe")
                      if re.fullmatch(r"\$_[0-9]+_", p.parent.name) and p.parent.parent == pth]
        if len(candidates) != 1:
            raise SystemExit("Expected one NSIS temporary payload directory")
        payload = candidates[0]
        for f in FILES:
            if (payload/f).read_bytes() != src.read(f"{PRODUCT}/{f}"):
                raise SystemExit(f"Installer payload mismatch: {f}")
            if a.license_dir and f.startswith('licenses/'):
                if (payload/f).read_bytes() != (a.license_dir / Path(f).name).read_bytes():
                    raise SystemExit(f'Unapproved license text: {f}')
        plugins = {"System.dll", "nsDialogs.dll", "modern-wizard.bmp", "modern-header.bmp"}
        expected = {f"{payload.name}/{f}" for f in FILES} | {f"$PLUGINSDIR/{f}" for f in plugins}
        paths={p.relative_to(pth).as_posix() for p in pth.rglob('*') if p.is_file()}
        # Some extractors do not expose the generated uninstaller.
        for candidate in ("Uninstall.exe", f"{payload.name}/Uninstall.exe"):
            if candidate in paths:
                pe64((pth/candidate).read_bytes())
                paths.remove(candidate)
        if paths != expected:
            raise SystemExit(f"Unexpected installer entries: extra={paths-expected}, missing={expected-paths}")
        for dll in ("System.dll", "nsDialogs.dll"):
            pe64((pth/'$PLUGINSDIR'/dll).read_bytes())
        for artwork in ("wizard.bmp", "header.bmp"):
            if (pth/"$PLUGINSDIR"/f"modern-{artwork}").read_bytes() != (base/"art"/artwork).read_bytes():
                raise SystemExit(f"Unexpected wizard artwork: {artwork}")
    for name, items in [
        (f"{PRODUCT}-Setup-Windows-x64.zip",[a.exe,base/'README-SETUP.txt']),
        (f"{PRODUCT}-Installer-Source.zip",[base/f for f in
             ('Vertune.nsi','Install.nsh','Strings.nsh','build.py','package-delivery.py',
              'README-SOURCE.md','README-SETUP.txt','art/generate.py','art/vertune.ico',
              'art/header.bmp','art/wizard.bmp', 'test-setup-model.py')]),
    ]:
        dest=a.output_dir/name
        with ZipFile(dest,'x',ZIP_DEFLATED,compresslevel=9) as z:
            if name.endswith("-Installer-Source.zip"):
                entries = [(p.relative_to(base).as_posix(), p.read_bytes()) for p in items]
            else:
                entries = [(p.name, p.read_bytes()) for p in items]
            entries.append(("LICENSE", license_text))
            for entry_name, content in entries:
                item=ZipInfo(entry_name,(2000,1,1,0,0,0))
                item.create_system=3
                item.external_attr=0o100644 << 16
                z.writestr(item,content,compress_type=ZIP_DEFLATED,compresslevel=9)
        with ZipFile(dest) as z:
            assert z.testzip() is None
        print(f"{sha256(dest.read_bytes()).hexdigest()}  {dest}")

if __name__ == '__main__':
    main()
