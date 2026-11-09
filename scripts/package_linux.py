"""Build native DEB/RPM packages from the verified Electron bundle without FPM."""
import json
import os
import pathlib
import platform
import shutil
import subprocess
import tempfile

root=pathlib.Path(__file__).resolve().parents[1]
bundle=root/'release/linux-unpacked'
if not (bundle/'nodin').is_file() or not (bundle/'resources/engine/n3n').is_file():
    raise SystemExit('Build the desktop and frozen engine first')
release=root/'release'
libc=platform.libc_ver()[1] or '2.39'
with tempfile.TemporaryDirectory(prefix='nodin-pack-',dir=root/'build') as tmp:
    work=pathlib.Path(tmp)
    stage=work/'stage'
    shutil.copytree(bundle,stage/'opt/nodin',symlinks=True)
    for d in ('usr/bin','usr/share/applications','usr/share/icons/hicolor/512x512/apps'):
        (stage/d).mkdir(parents=True,exist_ok=True)
    for name,target in [('nodin','/opt/nodin/nodin'),('n3n','/opt/nodin/resources/engine/n3n')]:
        (stage/'usr/bin'/name).symlink_to(target)
    shutil.copy2(root/'apps/desktop/icon.png',stage/'usr/share/icons/hicolor/512x512/apps/nodin.png')
    (stage/'usr/share/applications/nodin.desktop').write_text('[Desktop Entry]\nName=nodin\nComment=The Knot Tied Inside.\nExec=/opt/nodin/nodin %U\nIcon=nodin\nType=Application\nCategories=Development;Utility;\nTerminal=false\nStartupWMClass=nodin\n')
    # No setuid helper: Chromium uses the platform user-namespace sandbox.
    helper=stage/'opt/nodin/chrome-sandbox'
    if helper.exists():helper.chmod(0o755)
    if shutil.which('dpkg-deb'):
        control=stage/'DEBIAN';control.mkdir()
        size=sum(p.stat().st_size for p in stage.rglob('*') if p.is_file())//1024
        (control/'control').write_text('Package: nodin\nVersion: 0.1.0~dev.1\nArchitecture: amd64\nMaintainer: Truth-Within <108717552+Truth-Within@users.noreply.github.com>\nSection: devel\nPriority: optional\nInstalled-Size: '+str(size)+'\nDepends: libc6 (>= '+libc+'), libgtk-3-0, libnss3, libxss1, libxtst6, libasound2t64, libgbm1, libatspi2.0-0, libsecret-1-0\nDescription: nodin local-first desktop automation development preview\n NodusWithin workflow editor, n3n CLI and independent local engine.\n')
        subprocess.run(['dpkg-deb','--root-owner-group','-Zgzip','--build',str(stage),str(release/'nodin_0.1.0-dev.1_amd64.deb')],check=True)
        shutil.rmtree(control)
    else:raise SystemExit('dpkg-deb is required for a DEB package')
    if shutil.which('rpmbuild'):
        top=work/'rpm'
        for d in ('BUILD','BUILDROOT','RPMS','SOURCES','SPECS','SRPMS'):(top/d).mkdir(parents=True)
        spec=top/'SPECS/nodin.spec'
        spec.write_text('''Name: nodin
Version: 0.1.0
Release: 0.dev.1
Summary: NodusWithin local-first desktop automation development preview
License: LicenseRef-Proprietary
URL: https://github.com/Truth-Within/nodin
BuildArch: x86_64
Requires: gtk3, nss, alsa-lib, libXScrnSaver, libXtst, libsecret, mesa-libgbm
%description
Original nodin desktop workflow editor, n3n CLI and local engine.
Unsigned development preview; only the recorded platform has been tested.
%prep
%build
%install
mkdir -p "%{buildroot}"
cp -a "'''+str(stage)+'''/." "%{buildroot}/"
%files
/opt/nodin
/usr/bin/nodin
/usr/bin/n3n
/usr/share/applications/nodin.desktop
/usr/share/icons/hicolor/512x512/apps/nodin.png
''')
        subprocess.run(['rpmbuild','-bb','--define','_topdir '+str(top),'--define','__os_install_post %{nil}','--define','_build_id_links none',str(spec)],check=True)
        for rpm in (top/'RPMS').rglob('*.rpm'):shutil.copy2(rpm,release/rpm.name)
    else:raise SystemExit('rpmbuild is required for an RPM package')
print(json.dumps({'status':'built','glibc_build_host':libc,'platform':platform.platform()}))
