"""Package an already built Windows x64 GNU Vertune. Does not publish or sign anything."""
import argparse
import json
from hashlib import sha256
import struct
import tomllib
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo


def pe_header(data):
    if data[:2] != b'MZ':
        raise ValueError('not a PE file')
    pe, = struct.unpack_from('<I', data, 0x3c)
    if data[pe:pe+4] != b'PE\x00\x00' or struct.unpack_from('<H', data, pe+4)[0] != 0x8664:
        raise ValueError('not an x64 PE file')
    return pe


def file_version(data):
    pe = pe_header(data)
    n, = struct.unpack_from('<H', data, pe+6)
    opt, = struct.unpack_from('<H', data, pe+20)
    section = pe+24+opt
    for i in range(n):
        off = section+40*i
        if data[off:off+8].rstrip(b'\x00') != b'.rsrc':
            continue
        size, pos = struct.unpack_from('<II', data, off+16)
        res = data[pos:pos+size]
        key = 'VS_VERSION_INFO\x00'.encode('utf-16le')
        at = res.find(key)
        if at != -1:
            fixed = (at + len(key) + 3) & ~3
            sig, _, ms, ls = struct.unpack_from('<4I', res, fixed)
            if sig == 0xfeef04bd:
                return (ms >> 16, ms & 0xffff, ls >> 16, ls & 0xffff)
    raise ValueError('PE file-version resource absent')


def bundled_xray(root, executable):
    spec = json.loads((root/'release/xray-win64.json').read_text('utf-8'))
    binary = executable.read_bytes()
    license_text = executable.with_name('LICENSE').read_bytes()
    pe_header(binary)
    if len(binary) != spec['exe_size'] or sha256(binary).hexdigest() != spec['exe_sha256']:
        raise SystemExit('Xray must be the exact verified upstream Windows x64 executable.')
    if sha256(license_text).hexdigest() != spec['license_sha256']:
        raise SystemExit('The license must be the file from the same official Xray release.')
    notices = root/'release/xray-notices'
    inventory = notices/'SHA256SUMS.txt'
    pin = dict(line.split('  ', 1)[::-1] for line in inventory.read_text('ascii').splitlines())
    files = sorted(p for p in notices.iterdir() if p != inventory)
    if {p.name for p in files} != set(pin) or len(files) < 45:
        raise SystemExit('Xray redistribution notices are incomplete.')
    out = {'Xray/xray.exe': binary, 'Xray/LICENSE': license_text,
           'Xray/notices/SHA256SUMS.txt': inventory.read_bytes(),
           'Xray/VLESS-WINDOWS.md': (root/'release/VLESS-WINDOWS.md').read_bytes()}
    for path in files:
        assert path.is_file() and not path.is_symlink() and path.resolve().is_relative_to(notices.resolve())
        data = path.read_bytes()
        if sha256(data).hexdigest() != pin[path.name]:
            raise SystemExit('Xray redistribution notice differs from pinned inventory.')
        out['Xray/notices/'+path.name] = data
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--exe', required=True, type=Path)
    ap.add_argument('--loader', required=True, type=Path, help='x64 WebView2Loader.dll from the locked dependency')
    ap.add_argument('--dest', required=True, type=Path, help='existing parent directory for release archive')
    ap.add_argument('--xray', type=Path, help='exact official xray.exe (with LICENSE alongside it); portable ZIP only')
    args = ap.parse_args()
    root = Path(__file__).resolve().parents[1]
    version = tomllib.loads((root/'Cargo.toml').read_text('utf-8'))['package']['version']
    exe = args.exe.read_bytes(); loader = args.loader.read_bytes(); pe_header(loader)
    if file_version(exe) != tuple(map(int,version.split('.'))) + (0,):
        raise SystemExit('Manifest and EXE versions differ; rebuild windows/vertune.res, then the EXE')
    prefix = f'Vertune-{version}/'
    flavor = '-Xray' if args.xray else ''
    path = args.dest / f'Vertune-{version}-Windows-x64{flavor}.zip'
    items = {'vertune.exe': exe, 'WebView2Loader.dll': loader,
             'vertune.ico': (root/'windows/vertune.ico').read_bytes(),
             'SmokeTest.ps1': (root/'release/SmokeTest.ps1').read_bytes()}
    # Repository README links to the latest *published* release. Keep a test
    # package self-contained and use the guide from the exact source revision.
    items['README.md'] = (root/'BUILD.md').read_bytes()
    for name in ['LICENSE','Private.cmd','SafeMode.cmd']:
        items[name] = (root/name).read_bytes()
    for directory in ['ExampleExtension','licenses']:
        for p in (root/directory).rglob('*'):
            if p.is_file(): items[p.relative_to(root).as_posix()] = p.read_bytes()
    if args.xray:
        items.update(bundled_xray(root, args.xray))
    with ZipFile(path,'x',ZIP_DEFLATED,compresslevel=9) as z:
        for name, data in sorted(items.items()):
            info = ZipInfo(prefix + name, (2000, 1, 1, 0, 0, 0))
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            z.writestr(info, data, compress_type=ZIP_DEFLATED, compresslevel=9)
    with ZipFile(path) as z:
        assert z.testzip() is None and len(z.namelist()) == len(items)
    print(path)

if __name__ == '__main__':
    main()
