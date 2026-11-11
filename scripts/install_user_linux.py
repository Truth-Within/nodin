"""Install a locally built development preview without root or overwriting files."""
import argparse
import json
import pathlib
import shutil
import sys

root = pathlib.Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--prefix', type=pathlib.Path, default=pathlib.Path.home() / '.local')
args = parser.parse_args()
if sys.platform != 'linux':
    parser.error('This installer supports Linux only.')
prefix = args.prefix.expanduser().resolve()
# Desktop entry Exec quoting has a separate grammar; reject control/expansion characters.
if any(c in str(prefix) for c in '\n\r\t"`$\\%'):
    parser.error('Installation path contains unsupported desktop-entry characters.')
version = json.loads((root / 'package.json').read_text())['version']
app = prefix / 'lib/nodin' / version
launcher = prefix / 'share/applications/nodin.desktop'
links = {prefix / 'bin/nodin': app / 'nodin', prefix / 'bin/n3n': app / 'n3n'}
for path in [app, launcher, *links]:
    if path.exists() or path.is_symlink():
        parser.error(f'Refusing to overwrite existing installation: {path}')
sources = {name: root / 'target/release' / name for name in ('nodin', 'n3n')}
sources['icon.png'] = root / 'apps/nodin/src-tauri/icons/128x128.png'
for path in sources.values():
    if not path.is_file():
        parser.error(f'Build the native application and CLI first: {path}')
app.mkdir(parents=True)
for name, source in sources.items():
    shutil.copy2(source, app / name)
for name in ('nodin', 'n3n'):
    (app / name).chmod(0o755)
for link, target in links.items():
    link.parent.mkdir(parents=True, exist_ok=True)
    link.symlink_to(target)
launcher.parent.mkdir(parents=True, exist_ok=True)
launcher.write_text(
    '[Desktop Entry]\nType=Application\nName=nodin (Development)\n'
    'Comment=The Knot Tied Inside. Local workflow automation.\n'
    f'Exec="{app / "nodin"}"\nIcon={app / "icon.png"}\n'
    'Terminal=false\nCategories=Development;Utility;\n'
)
print(json.dumps({'prefix': str(prefix), 'version': version, 'desktopEntry': str(launcher),
                  'cli': str(prefix / 'bin/n3n'), 'application': str(prefix / 'bin/nodin')}))
