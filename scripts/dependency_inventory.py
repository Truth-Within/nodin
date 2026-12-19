"""Read dependency metadata; no dependency code is imported or executed."""
import json
import os
import pathlib
import tomllib

root=pathlib.Path(__file__).resolve().parents[1]
registry=pathlib.Path(os.environ.get('CARGO_HOME',pathlib.Path.home()/'.cargo'))/'registry/src'
crates={}
for manifest in sorted(registry.glob('*/*/Cargo.toml')):
    package=tomllib.loads(manifest.read_text())['package']
    crates[(package['name'],package['version'])]=(package,manifest.parent)
rows=[]
notices=[]
for entry in tomllib.loads((root/'Cargo.lock').read_text())['package']:
    if not entry.get('source'):continue
    item={'ecosystem':'cargo','name':entry['name'],'version':entry['version'],'source':entry['source']}
    found=crates.get((entry['name'],entry['version']))
    item['license']=found[0].get('license','See license-file') if found else 'NOT INSPECTED: source not cached'
    rows.append(item)
    if found:
        for notice in sorted(found[1].glob('*')):
            if notice.is_file() and notice.name.upper().startswith(('LICENSE','COPYING','NOTICE')):
                notices.append('\n\n===== '+entry['name']+' '+entry['version']+' / '+notice.name+' =====\n'+notice.read_text(errors='replace'))
for path,entry in json.loads((root/'package-lock.json').read_text())['packages'].items():
    if not path:continue
    manifest=root/path/'package.json'
    package=json.loads(manifest.read_text()) if manifest.exists() else {}
    rows.append({'ecosystem':'npm','name':package.get('name',path),'version':entry['version'],'license':package.get('license',entry.get('license','NOT INSPECTED')),'buildOnly':bool(entry.get('dev'))})
    for notice in sorted((root/path).glob('*')):
        if notice.is_file() and notice.name.upper().startswith(('LICENSE','COPYING','NOTICE')):
            notices.append('\n\n===== '+package.get('name',path)+' '+entry['version']+' / '+notice.name+' =====\n'+notice.read_text(errors='replace'))
(root/'docs/development/dependency-inventory.json').write_text(json.dumps(rows,indent=2)+'\n')
(root/'docs/development/THIRD-PARTY-NOTICES.txt').write_text('Collected dependency notices from locally available source packages. This is not a complete legal audit; see inventory for uncached packages. System WebKit/GTK and standard platform runtime libraries are supplied by their vendors.\n'+''.join(notices))
print(json.dumps({'dependencies':len(rows),'notInspected':sum('NOT INSPECTED' in str(x['license']) for x in rows),'noticeFiles':len(notices)}))
