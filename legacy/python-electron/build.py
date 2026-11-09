"""Build the self-contained n3n engine and selected platform desktop packages."""
import os
import pathlib
import subprocess
import sys

root=pathlib.Path(__file__).resolve().parents[1]
subprocess.run([sys.executable,'-m','PyInstaller','--noconfirm','--name','n3n','--onedir','--distpath','build','--workpath','build/pyinstaller','n3n.py'],cwd=root,check=True)
npm='npm.cmd' if os.name=='nt' else 'npm'
subprocess.run([npm,'run','dist:windows' if os.name=='nt' else 'dist:linux'],cwd=root,check=True)
