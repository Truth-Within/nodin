"""Conservative tracked-file hygiene check; not a substitute for full secret scanning."""
import pathlib
import re
import subprocess

root=pathlib.Path(__file__).resolve().parents[1]
paths=subprocess.check_output(['git','ls-files','-z'],cwd=root).decode().split('\0')
bad=[]
patterns=[re.compile(rb'-----BEGIN (?:RSA |OPENSSH |EC )?PRIVATE KEY-----'),re.compile(rb'gh[pousr]_[A-Za-z0-9]{30,}')]
for name in filter(None,paths):
    p=root/name
    if p.name=='.env' or p.suffix in ('.sqlite','.db','.key','.pem'):bad.append(name)
    if p.is_file() and any(pattern.search(p.read_bytes()) for pattern in patterns):bad.append(name)
if bad:raise SystemExit('Potential sensitive tracked files: '+', '.join(bad))
print('Tracked-file hygiene check passed.')
