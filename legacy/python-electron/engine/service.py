"""Loopback-only authenticated service shared by desktop and CLI."""
import hmac
import json
import os
import pathlib
import secrets
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from . import __version__
from .graph import import_n8n
from .runtime import Engine
from .store import Store


def dispatch(engine, method, args):
    s = engine.store
    if method == 'health':
        return {'product': 'nodin', 'version': __version__, 'status': 'ok', 'pid': os.getpid()}
    if method == 'workflows':
        return s.workflows()
    if method == 'workflow.get':
        return s.workflow(args['id'])
    if method == 'workflow.save':
        return engine.save(args['workflow'])
    if method == 'workflow.validate':
        return {'errors': engine.validate(args['workflow'])}
    if method == 'workflow.run':
        return engine.submit(args['id'], args.get('input'), args.get('key'))
    if method == 'workflow.schedule':
        return engine.schedule(args['id'], args['interval'])
    if method == 'workflow.unschedule':
        with s.connect() as c:
            c.execute('DELETE FROM schedules WHERE id=?', (args['id'],))
        return {'disabled': args['id']}
    if method == 'schedules':
        with s.connect() as c:
            return [dict(r) for r in c.execute('SELECT * FROM schedules')]
    if method == 'workflow.permissions':
        s.workflow(args['id'])
        s.grant(args['id'], args['grants'])
        return {'saved': True}
    if method == 'workflow.grants':
        return s.grants(args['id'])
    if method == 'versions':
        with s.connect() as c:
            return [dict(r) for r in c.execute('SELECT version,body FROM versions WHERE id=? ORDER BY version DESC', (args['id'],))]
    if method == 'runs':
        return s.runs()
    if method == 'run.get':
        return s.run(args['id'])
    if method == 'run.cancel':
        return engine.cancel(args['id'])
    if method == 'run.resume':
        return engine.resume(args['id'], args.get('approve', False))
    if method == 'integrations':
        return engine.catalog()
    if method == 'plugins':
        return engine.plugins()
    if method == 'plugin.install':
        return engine.install(args['manifest'])
    if method == 'plugin.remove':
        return engine.remove(args['id'])
    if method == 'credential.set':
        s.set_secret(args['id'], args['value'])
        return {'saved': args['id']}
    if method == 'credentials':
        with s.connect() as c:
            return [r['id'] for r in c.execute('SELECT id FROM credentials')]
    if method == 'logs':
        with s.connect() as c:
            return [dict(r) for r in c.execute('SELECT * FROM audit ORDER BY id DESC LIMIT 200')]
    if method == 'import.n8n':
        return import_n8n(args['workflow'])
    if method == 'backup':
        return s.backup(args['path'])
    raise ValueError('Unknown operation: ' + method)


def serve(root=None):
    store = Store(root)
    lock = (store.root / 'engine.lock').open('a+b')
    try:
        if os.name == 'posix':
            import fcntl
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        else:
            import msvcrt
            lock.write(b'0')
            lock.flush()
            lock.seek(0)
            msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
    except OSError:
        raise RuntimeError('An engine is already running for this data directory')
    engine = Engine(store)
    token = secrets.token_urlsafe(32)

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def send(self, status, body):
            body = json.dumps(body).encode()
            self.send_response(status)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_POST(self):
            if self.headers.get('Origin') or self.headers.get('Host') != f'127.0.0.1:{server.server_port}':
                return self.send(403, {'error': 'Browser origins and non-loopback hosts are denied'})
            if not hmac.compare_digest(self.headers.get('Authorization', ''), 'Bearer ' + token):
                return self.send(401, {'error': 'Unauthorized'})
            if self.path != '/rpc':
                return self.send(404, {'error': 'Not found'})
            try:
                size = int(self.headers.get('Content-Length', 0))
                if not 0 < size <= 4*1024*1024:
                    return self.send(413, {'error': 'Request size outside limits'})
                self.connection.settimeout(10)
                body = json.loads(self.rfile.read(size))
                method = body['method']
                if method == 'shutdown':
                    self.send(200, {'result': {'stopping': True}})
                    threading.Thread(target=server.shutdown, daemon=True).start()
                    return
                result = dispatch(engine, method, body.get('args', {}))
                self.send(200, {'result': result})
            except (ValueError, KeyError, TypeError, PermissionError, OSError) as error:
                self.send(400, {'error': engine.redact(str(error))})
            except Exception:
                self.send(500, {'error': 'Internal error; inspect local engine logs'})

    server = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    server.daemon_threads = True
    state = store.root / 'connection.json'
    fd = os.open(state, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, 'w') as f:
        json.dump({'port': server.server_port, 'token': token, 'pid': os.getpid()}, f)
    engine.start()
    try:
        server.serve_forever(poll_interval=.1)
    finally:
        engine.close()
        server.server_close()
        state.unlink(missing_ok=True)
        lock.close()
