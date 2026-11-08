"""Original node implementations and capability checks."""
import csv
import hashlib
import io
import json
import os
import pathlib
import shutil
import signal
import subprocess
import tempfile
import time
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET
from .graph import resolve

CATALOG = {
    'trigger.manual': ('Manual trigger', {}, 'Start with the supplied JSON input'),
    'data.identity': ('Pass through', {}, 'Return input unchanged'),
    'data.set': ('Set JSON', {'value': {'message': 'Hello from nodin'}}, 'Create data using safe references'),
    'data.map': ('Map items', {'items': '{{input}}', 'template': '{{item}}'}, 'Bounded item iteration'),
    'data.filter': ('Filter items', {'items': '{{input}}', 'field': 'active', 'equals': True}, 'Filter objects by equality'),
    'data.sort': ('Sort items', {'items': '{{input}}', 'field': 'name'}, 'Sort objects by field'),
    'data.merge': ('Merge inputs', {}, 'Collect incoming node outputs'),
    'data.csv': ('Read CSV', {'text': 'name,value\na,1'}, 'Parse CSV into JSON records'),
    'data.xml': ('Read XML', {'text': '<root><value>1</value></root>'}, 'Parse bounded XML without DTDs'),
    'logic.if': ('Condition', {'left': '{{input}}', 'equals': True}, 'Route to true or false output'),
    'flow.delay': ('Delay', {'seconds': 1}, 'Cancellable bounded wait'),
    'flow.approval': ('Human approval', {'message': 'Review before continuing'}, 'Persist and pause for approval'),
    'flow.fail': ('Fail', {'message': 'Deliberate failure'}, 'Exercise error and retry handling'),
    'file.read': ('Read file', {'path': ''}, 'Read UTF-8 text within approved roots'),
    'file.write': ('Write file', {'path': '', 'text': '{{input}}'}, 'Write text; replacement requires explicit option'),
    'file.list': ('List directory', {'path': ''}, 'List up to 10,000 entries'),
    'file.organize': ('Organize directory', {'path': ''}, 'Move files into extension folders; never overwrite'),
    'file.copy': ('Copy file', {'source': '', 'destination': ''}, 'Stream-copy a file without overwriting'),
    'http.request': ('HTTP request', {'url': '', 'method': 'GET'}, 'Call an explicitly granted origin'),
    'process.exec': ('Execute program', {'argv': ['git', '--version'], 'cwd': '', 'timeout': 30}, 'Trusted code only; explicit executable grants'),
    'ai.chat': ('AI chat', {'url': 'http://127.0.0.1:11434/v1/chat/completions', 'model': '', 'prompt': '{{input}}'}, 'OpenAI-compatible endpoint; local models supported'),
    'media.ffmpeg': ('FFmpeg', {'argv': ['ffmpeg', '-version'], 'cwd': '', 'timeout': 60}, 'Explicitly granted FFmpeg process'),
}


class Cancelled(Exception):
    pass


class NodeContext:
    def __init__(self, store, workflow, cancel, run_id):
        self.store, self.workflow, self.cancel, self.run_id = store, workflow, cancel, run_id
        self.grants = store.grants(workflow['id'])
        self.deadline = None

    def check(self):
        if self.cancel.is_set():
            raise Cancelled('Execution cancelled')
        if self.deadline is not None and time.monotonic() >= self.deadline:
            raise TimeoutError('Workflow deadline exceeded')

    def path(self, value, mode):
        p = pathlib.Path(value).expanduser().resolve()
        roots = [pathlib.Path(r).expanduser().resolve() for r in self.grants.get(mode, [])]
        if not any(p == root or root in p.parents for root in roots):
            raise PermissionError(f'{mode} denied: {p}')
        return p

    def network(self, url):
        parsed = urllib.parse.urlsplit(url)
        origin = f'{parsed.scheme}://{parsed.netloc}'
        if parsed.scheme not in ('http', 'https') or parsed.username or parsed.password:
            raise PermissionError('Only HTTP(S) URLs without embedded credentials are supported')
        if origin not in self.grants.get('network', []):
            raise PermissionError('Network origin not granted: ' + origin)

    def wait(self, seconds):
        if not 0 <= seconds <= 3600:
            raise ValueError('Wait must be between 0 and 3600 seconds')
        if self.deadline is not None:
            seconds = min(seconds, max(0, self.deadline - time.monotonic()))
        if self.cancel.wait(seconds):
            raise Cancelled('Execution cancelled')
        self.check()


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise PermissionError('HTTP redirects require a separate explicitly configured request')


def request(p, ctx):
    ctx.network(p['url'])
    headers = dict(p.get('headers', {}))
    if p.get('credential'):
        if p['credential'] not in ctx.grants.get('credentials', []):
            raise PermissionError('Credential access denied')
        headers['Authorization'] = 'Bearer ' + ctx.store.secret(p['credential'])
    data = p.get('body')
    if isinstance(data, (dict, list)):
        data = json.dumps(data)
        headers.setdefault('Content-Type', 'application/json')
    req = urllib.request.Request(p['url'], data=data.encode() if isinstance(data, str) else data,
                                 headers=headers, method=p.get('method', 'GET'))
    # No implicit proxy inheritance; capability grants apply to the direct destination.
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
    with opener.open(req, timeout=min(60, max(1, float(p.get('timeout', 20))))) as response:
        content = response.read(2 * 1024 * 1024 + 1)
        if len(content) > 2 * 1024 * 1024:
            raise ValueError('Response exceeds 2 MiB')
        text = content.decode('utf-8', errors='replace')
        try:
            body = json.loads(text)
        except ValueError:
            body = text
        return {'status': response.status, 'body': body, 'sha256': hashlib.sha256(content).hexdigest()}


def process(p, ctx):
    argv = p['argv']
    if not isinstance(argv, list) or not argv or not all(isinstance(a, str) for a in argv):
        raise ValueError('argv must be a nonempty string array')
    executable = shutil.which(argv[0])
    if not executable or str(pathlib.Path(executable).resolve()) not in ctx.grants.get('executables', []):
        raise PermissionError('Executable not explicitly granted')
    cwd = ctx.path(p['cwd'], 'write')
    timeout = min(3600, max(0.1, float(p.get('timeout', 30))))
    # This is permission-gated trusted execution, NOT an OS sandbox.
    env = {k: v for k, v in os.environ.items() if k in ('PATH', 'SYSTEMROOT', 'WINDIR', 'LANG', 'TMP', 'TEMP')}
    with tempfile.TemporaryFile() as stdout, tempfile.TemporaryFile() as stderr:
        proc = subprocess.Popen([executable, *argv[1:]], cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                                stdout=stdout, stderr=stderr, start_new_session=(os.name == 'posix'))
        start = time.monotonic()
        try:
            while proc.poll() is None:
                ctx.check()
                if time.monotonic() - start > timeout:
                    raise TimeoutError('Process timeout')
                if max(os.fstat(stdout.fileno()).st_size, os.fstat(stderr.fileno()).st_size) > 2 * 1024 * 1024:
                    raise ValueError('Process output exceeds 2 MiB')
                time.sleep(.03)
        finally:
            if proc.poll() is None:
                if os.name == 'posix':
                    os.killpg(proc.pid, signal.SIGKILL)
                else:
                    proc.kill()
                proc.wait()
        stdout.seek(0)
        stderr.seek(0)
        result = {'code': proc.returncode, 'stdout': stdout.read(2*1024*1024).decode(errors='replace'),
                  'stderr': stderr.read(2*1024*1024).decode(errors='replace')}
        if proc.returncode:
            raise RuntimeError(f'Process exited {proc.returncode}: {result["stderr"][:300]}')
        return result


def execute(kind, p, data, ctx):
    ctx.check()
    if kind in ('trigger.manual', 'data.identity'):
        return data
    if kind == 'data.set':
        return p.get('value')
    if kind == 'data.merge':
        return data
    if kind == 'data.map':
        items = p['items']
        if not isinstance(items, list) or len(items) > 10000:
            raise ValueError('Map requires an array of at most 10,000 items')
        return [resolve(p['template'], {'item': item, 'index': i}) for i, item in enumerate(items)]
    if kind == 'data.filter':
        return [x for x in p['items'] if x.get(p['field']) == p['equals']]
    if kind == 'data.sort':
        return sorted(p['items'], key=lambda x: x[p['field']], reverse=p.get('descending', False))
    if kind == 'data.csv':
        return list(csv.DictReader(io.StringIO(p['text'])))
    if kind == 'data.xml':
        text = p['text']
        if '<!DOCTYPE' in text.upper() or '<!ENTITY' in text.upper() or len(text) > 1024*1024:
            raise ValueError('XML DTDs/entities or oversized XML are forbidden')
        root = ET.fromstring(text)
        return {'tag': root.tag, 'text': root.text, 'children': [{'tag': c.tag, 'text': c.text, 'attributes': c.attrib} for c in root]}
    if kind == 'logic.if':
        return {'condition': p.get('left') == p.get('equals'), 'value': data}
    if kind == 'flow.delay':
        ctx.wait(float(p.get('seconds', 1)))
        return data
    if kind == 'flow.fail':
        raise RuntimeError(p.get('message', 'Workflow failure'))
    if kind == 'flow.approval':
        return data
    if kind == 'file.read':
        path = ctx.path(p['path'], 'read')
        with path.open('rb') as f:
            body = f.read(2*1024*1024 + 1)
        if len(body) > 2*1024*1024:
            raise ValueError('Text file exceeds 2 MiB; use process integrations for large artifacts')
        return {'path': str(path), 'text': body.decode('utf-8')}
    if kind == 'file.write':
        path = ctx.path(p['path'], 'write')
        path.parent.mkdir(parents=True, exist_ok=True)
        text = p.get('text', '')
        text = text if isinstance(text, str) else json.dumps(text, indent=2)
        with path.open('w' if p.get('overwrite') else 'x', encoding='utf-8') as f:
            f.write(text)
        return {'path': str(path), 'bytes': len(text.encode())}
    if kind == 'file.list':
        path = ctx.path(p['path'], 'read')
        entries = []
        for f in path.iterdir():
            if len(entries) >= 10000:
                raise ValueError('Directory exceeds 10,000 entries')
            entries.append({'name': f.name, 'path': str(f), 'directory': f.is_dir()})
        return entries
    if kind == 'file.copy':
        source = ctx.path(p['source'], 'read')
        target = ctx.path(p['destination'], 'write')
        with source.open('rb') as src, target.open('xb') as dst:
            shutil.copyfileobj(src, dst, length=1024*1024)
        return {'path': str(target)}
    if kind == 'file.organize':
        root = ctx.path(p['path'], 'read')
        ctx.path(root, 'write')
        moved = []
        for f in list(root.iterdir())[:10000]:
            ctx.check()
            if f.is_file() and not f.is_symlink():
                target = ctx.path(root / (f.suffix.lstrip('.').lower() or 'other') / f.name, 'write')
                target.parent.mkdir(exist_ok=True)
                if target.exists():
                    raise FileExistsError('Will not overwrite: ' + str(target))
                # Exclusive destination prevents overwriting a concurrent creator.
                with f.open('rb') as src, target.open('xb') as dst:
                    shutil.copyfileobj(src, dst, length=1024*1024)
                f.unlink()
                moved.append({'from': str(f), 'to': str(target)})
        return moved
    if kind == 'http.request':
        return request(p, ctx)
    if kind == 'ai.chat':
        result = request(dict(p, method='POST', body={'model': p['model'], 'messages': [{'role': 'user', 'content': str(p['prompt'])}], 'stream': False}), ctx)
        return result['body']
    if kind in ('process.exec', 'media.ffmpeg'):
        if kind == 'media.ffmpeg' and pathlib.Path(p['argv'][0]).name not in ('ffmpeg', 'ffmpeg.exe'):
            raise ValueError('Media node requires FFmpeg')
        return process(p, ctx)
    raise ValueError('Unsupported node: ' + kind)
