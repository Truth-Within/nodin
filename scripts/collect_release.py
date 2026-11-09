"""Collect versioned native artifacts without losing executable permissions."""
import argparse
import hashlib
import json
import pathlib
import shutil
import subprocess
import tarfile
import zipfile

root=pathlib.Path(__file__).resolve().parents[1]
p=argparse.ArgumentParser()
p.add_argument('target',help='Rust target triple, or host for local target/release')
a=p.parse_args()
version=json.loads((root/'package.json').read_text())['version']
build=root/'target'/('' if a.target=='host' else a.target)/'release'
out=root/'release'/f'{version}-{a.target}'
out.mkdir(parents=True,exist_ok=True)
cli=build/('n3n.exe' if 'windows' in a.target else 'n3n')
if not cli.is_file():raise SystemExit('Build the native CLI first: '+str(cli))
if cli.suffix=='.exe':
    with zipfile.ZipFile(out/f'n3n-{version}-{a.target}.zip','w',zipfile.ZIP_DEFLATED) as z:z.write(cli,cli.name)
else:
    with tarfile.open(out/f'n3n-{version}-{a.target}.tar.gz','w:gz') as t:t.add(cli,arcname='n3n')
count=0
for suffix in ('*.deb','*.rpm','*.AppImage','*.msi','*.exe','*.dmg'):
    for artifact in (build/'bundle').glob('*/'+suffix):
        if '0.2.0-dev.1' in artifact.name:continue # obsolete pre-normalization package
        shutil.copy2(artifact,out/artifact.name);count+=1
for app in (build/'bundle').glob('macos/*.app'):
    with tarfile.open(out/f'nodin-{version}-{a.target}.app.tar.gz','w:gz') as t:t.add(app,arcname=app.name)
    count+=1
if not count:raise SystemExit('No desktop bundles found')
for source,name in [('README.md','README.md'),('docs/development/RUST-STATUS.md','KNOWN-LIMITATIONS.md'),('docs/installation/README.md','INSTALL.md')]:
    if (root/source).is_file():shutil.copy2(root/source,out/name)
for notice in ['THIRD-PARTY-NOTICES.txt','dependency-inventory.json']:
    source=root/'docs/development'/notice
    if source.exists():shutil.copy2(source,out/notice)
commit=subprocess.check_output(['git','rev-parse','HEAD'],cwd=root,text=True).strip()
(out/'PROVENANCE.json').write_text(json.dumps({'sourceVersion':version,'target':a.target,'commit':commit,'developmentBuild':True},indent=2)+'\n')
checksums=[]
for item in sorted(out.iterdir()):
    if item.is_file() and item.name!='SHA256SUMS':checksums.append(hashlib.file_digest(item.open('rb'),'sha256').hexdigest()+'  '+item.name)
(out/'SHA256SUMS').write_text('\n'.join(checksums)+'\n')
print(out)
