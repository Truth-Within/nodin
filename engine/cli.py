"""n3n CLI: the same engine API used by the desktop."""
import argparse
import getpass
import json
import os
import pathlib
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.request
from . import __version__
from .store import home


def rpc(method, args=None):
    try:
        state = json.loads((home() / 'connection.json').read_text())
    except (FileNotFoundError, ValueError):
        raise RuntimeError('Engine is not running. Start it with n3n up --detach')
    req = urllib.request.Request(f'http://127.0.0.1:{state["port"]}/rpc',
        json.dumps({'method': method, 'args': args or {}}).encode(),
        {'Authorization': 'Bearer ' + state['token'], 'Content-Type': 'application/json'})
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(req, timeout=20) as r:
            response = json.load(r)
    except urllib.error.HTTPError as e:
        raise RuntimeError(json.load(e).get('error', 'Request failed'))
    return response['result']


def up():
    try:
        return rpc('health')
    except Exception:
        pass
    root = home()
    root.mkdir(parents=True, exist_ok=True, mode=0o700)
    argv = [sys.executable, 'engine', 'serve'] if getattr(sys, 'frozen', False) else [sys.executable, str(pathlib.Path(__file__).resolve().parents[1] / 'n3n.py'), 'engine', 'serve']
    with (root / 'engine.log').open('ab') as log:
        kwargs = {'start_new_session': True} if os.name == 'posix' else {'creationflags': subprocess.CREATE_NEW_PROCESS_GROUP | subprocess.DETACHED_PROCESS}
        proc = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=log, stderr=log, **kwargs)
    for _ in range(100):
        try:
            return rpc('health')
        except Exception:
            if proc.poll() is not None:
                raise RuntimeError('Engine failed to start; see ' + str(root / 'engine.log'))
            time.sleep(.1)
    raise RuntimeError('Engine startup timeout')


def read_json(path):
    return json.loads(pathlib.Path(path).read_text(encoding='utf-8'))


def main(argv=None):
    p = argparse.ArgumentParser(prog='n3n', description='nodin — The Knot Tied Inside. NodusWithin automation CLI.')
    p.add_argument('--version', action='version', version=__version__)
    p.add_argument('--json', action='store_true', help='Machine-readable JSON (also the default output)')
    sub = p.add_subparsers(dest='command', required=True)
    start = sub.add_parser('up', help='Start or connect to the background engine')
    start.add_argument('--detach', action='store_true', help='Run independently of this terminal')
    sub.add_parser('dev', help='Start the development desktop (npm dependencies required)')
    sub.add_parser('doctor', help='Inspect runtime and engine health')
    eng = sub.add_parser('engine').add_subparsers(dest='action', required=True)
    for a in ('start', 'stop', 'serve'):
        eng.add_parser(a)
    wf = sub.add_parser('workflow').add_subparsers(dest='action', required=True)
    wf.add_parser('list')
    for a in ('import', 'validate', 'import-n8n'):
        wf.add_parser(a).add_argument('file')
    for a in ('export', 'versions', 'unschedule'):
        wf.add_parser(a).add_argument('id')
    run = wf.add_parser('run')
    run.add_argument('id')
    run.add_argument('--input', default='null', help='JSON input')
    run.add_argument('--key', help='Idempotency key (recent 100 runs)')
    run.add_argument('--wait', action='store_true')
    schedule = wf.add_parser('schedule')
    schedule.add_argument('id')
    schedule.add_argument('--every', type=float, required=True, help='Interval seconds')
    grant = wf.add_parser('grant', help='Explicitly approve capabilities from a JSON file')
    grant.add_argument('id')
    grant.add_argument('file')
    runs = sub.add_parser('runs').add_subparsers(dest='action', required=True)
    runs.add_parser('list')
    for a in ('get', 'cancel', 'resume', 'approve'):
        runs.add_parser(a).add_argument('id')
    plug = sub.add_parser('plugins').add_subparsers(dest='action', required=True)
    plug.add_parser('list')
    plug.add_parser('install').add_argument('file')
    plug.add_parser('remove').add_argument('id')
    integ = sub.add_parser('integrations').add_subparsers(dest='action', required=True)
    integ.add_parser('list')
    credentials = sub.add_parser('credentials').add_subparsers(dest='action', required=True)
    credentials.add_parser('list')
    credentials.add_parser('set').add_argument('id')
    logs = sub.add_parser('logs')
    logs.add_argument('--follow', action='store_true')
    sub.add_parser('backup').add_argument('path')
    args = p.parse_args(argv)
    try:
        result = None
        if args.command == 'up' or args.command == 'engine' and args.action == 'start':
            result = up()
        elif args.command == 'engine':
            if args.action == 'serve':
                from .service import serve
                serve()
                return 0
            result = rpc('shutdown')
        elif args.command == 'doctor':
            try:
                status = rpc('health')
            except Exception as e:
                status = {'status': 'stopped', 'detail': str(e)}
            result = {'version': __version__, 'python': sys.version.split()[0], 'data': str(home()), 'engine': status,
                      'tools': {k: shutil.which(k) for k in ('git', 'ffmpeg', 'python3', 'node')}, 'platform': sys.platform}
        elif args.command == 'dev':
            up()
            root = pathlib.Path(__file__).resolve().parents[1]
            return subprocess.call(['npm.cmd' if os.name == 'nt' else 'npm', 'start'], cwd=root)
        elif args.command == 'workflow':
            a = args.action
            if a == 'list': result = rpc('workflows')
            elif a == 'import': result = rpc('workflow.save', {'workflow': read_json(args.file)})
            elif a == 'validate':
                result = rpc('workflow.validate', {'workflow': read_json(args.file)})
                if result['errors']:
                    print(json.dumps(result))
                    return 2
            elif a == 'import-n8n': result = rpc('import.n8n', {'workflow': read_json(args.file)})
            elif a == 'export': result = rpc('workflow.get', {'id': args.id})
            elif a == 'versions': result = rpc('versions', {'id': args.id})
            elif a == 'schedule': result = rpc('workflow.schedule', {'id': args.id, 'interval': args.every})
            elif a == 'unschedule': result = rpc('workflow.unschedule', {'id': args.id})
            elif a == 'grant': result = rpc('workflow.permissions', {'id': args.id, 'grants': read_json(args.file)})
            elif a == 'run':
                result = rpc('workflow.run', {'id': args.id, 'input': json.loads(args.input), 'key': args.key})
                if args.wait:
                    while result['status'] in ('queued', 'running'):
                        time.sleep(.1)
                        result = rpc('run.get', {'id': result['id']})
                    if result['status'] != 'succeeded':
                        print(json.dumps(result, indent=2))
                        return 3
        elif args.command == 'runs':
            if args.action == 'list': result = rpc('runs')
            else: result = rpc('run.' + ('resume' if args.action == 'approve' else args.action), {'id': args.id, 'approve': args.action == 'approve'})
        elif args.command == 'plugins':
            if args.action == 'list': result = rpc('plugins')
            elif args.action == 'install': result = rpc('plugin.install', {'manifest': read_json(args.file)})
            else: result = rpc('plugin.remove', {'id': args.id})
        elif args.command == 'integrations': result = rpc('integrations')
        elif args.command == 'credentials':
            result = rpc('credentials') if args.action == 'list' else rpc('credential.set', {'id': args.id, 'value': getpass.getpass('Secret (hidden): ')})
        elif args.command == 'logs':
            seen = set()
            while True:
                result = rpc('logs')
                if not args.follow: break
                for row in reversed(result):
                    if row['id'] not in seen:
                        print(json.dumps(row), flush=True)
                        seen.add(row['id'])
                time.sleep(1)
        elif args.command == 'backup': result = rpc('backup', {'path': args.path})
        print(json.dumps(result, indent=2))
        return 0
    except KeyboardInterrupt:
        return 130
    except Exception as e:
        print(json.dumps({'error': str(e)}), file=sys.stderr)
        return 1
