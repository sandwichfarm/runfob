"""Create a self-contained snapshot of the built design review."""
from argparse import ArgumentParser
from hashlib import sha256
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

root = Path(__file__).resolve().parents[1]
dist = root / 'site/.vitepress/dist'
out = root / 'artifacts'
args = ArgumentParser(description=__doc__)
args.add_argument('--revision', type=int, required=True, help='Design round. Existing archives are preserved.')
revision = args.parse_args().revision
if revision < 1:
    args.error('--revision must be positive')
stem = 'step-7' if revision == 1 else f'step-7-r{revision}'
archive = out / (stem + '-site.zip')
if archive.exists():
    args.error('An archive already exists for that revision.')
instructions = """runfob · Design review

The interactive mockups use example data, including the drive and passphrase.
They never open a device, contact GitHub or install software.

Read site/interface-review.pdf, site/technical-review.pdf and
site/brand-review.pdf without starting a server.

For the interactive site, open a terminal in this directory and run

    python3 -m http.server 4173 --bind 127.0.0.1 --directory site

On Windows substitute py -3 for python3. Open this page in a browser

    http://127.0.0.1:4173/mockups.html

Press Ctrl+C in the terminal to stop the server. All screens and fonts work
offline. External reference links need an internet connection.
"""
for file in ['index.html', 'brand.html', 'mockups.html', 'interface-review.pdf', 'technical-review.pdf', 'brand-review.pdf']:
    if not (dist / file).is_file():
        raise SystemExit('Build the review first. Missing ' + file)
with ZipFile(archive, 'x') as bundle:
    def add(name, data):
        info = ZipInfo(name, (2026, 12, 21, 0, 0, 0))
        info.external_attr = 0o100644 << 16
        bundle.writestr(info, data, compress_type=ZIP_DEFLATED, compresslevel=9)

    add('START-HERE.txt', instructions.encode())
    for item in sorted(dist.rglob('*')):
        if item.is_file() and not item.is_symlink() and item.name != '.DS_Store':
            add('site/' + item.relative_to(dist).as_posix(), item.read_bytes())

(out / 'SHA256SUMS').write_text(''.join(
    sha256(item.read_bytes()).hexdigest() + '  ' + item.name + '\n'
    for item in sorted(out.glob('step-*-site.zip'))
))
print('Archived', archive.name)
