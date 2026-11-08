"""Durable bounded workflow coordinator. SQLite is the source of truth."""
import copy
import json
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor
from .graph import ID, resolve, validate
from .nodes import CATALOG, Cancelled, NodeContext, execute


class Engine:
    def __init__(self, store, workers=2):
        self.store = store
        self.pool = ThreadPoolExecutor(max_workers=workers, thread_name_prefix='nodin')
        self.limit = workers
        self.lock = threading.RLock()
        self.active = {}
        self.stop = threading.Event()
        self.thread = None
        # Never silently replay an uncertain side effect after a crash.
        for run in store.runs():
            if run['status'] == 'running':
                run['status'] = 'interrupted'
                run['error'] = 'Engine stopped during execution; inspect side effects before explicit resume.'
                store.checkpoint(run)

    def plugins(self):
        with self.store.connect() as c:
            return [json.loads(r['body']) for r in c.execute('SELECT body FROM plugins ORDER BY id')]

    def catalog(self):
        result = [{'type': k, 'name': v[0], 'defaults': v[1], 'description': v[2], 'input': 'json', 'output': 'json'} for k, v in CATALOG.items()]
        for p in self.plugins():
            result.append({'type': 'plugin.' + p['id'], 'name': p['name'], 'defaults': {}, 'description': p.get('description', 'Declarative plugin'), 'input': 'json', 'output': 'json'})
        return result

    def install(self, manifest):
        if manifest.get('schemaVersion') != 1 or not ID.fullmatch(str(manifest.get('id', ''))) or not manifest.get('name'):
            raise ValueError('Invalid plugin manifest')
        if manifest.get('base') not in ('data.set', 'data.identity', 'data.map', 'data.filter', 'data.sort'):
            raise ValueError('Only declarative data plugins are supported; executable plugins are not accepted')
        if manifest.get('permissions', []) or not isinstance(manifest.get('parameters', {}), dict):
            raise ValueError('Data plugins cannot request host permissions')
        with self.store.connect() as c:
            c.execute('INSERT OR REPLACE INTO plugins VALUES(?,?)', (manifest['id'], json.dumps(manifest)))
        self.store.audit('plugin.installed', {'id': manifest['id']})
        return manifest

    def remove(self, id):
        with self.store.connect() as c:
            c.execute('DELETE FROM plugins WHERE id=?', (id,))
        self.store.audit('plugin.removed', {'id': id})
        return {'removed': id}

    def validate(self, workflow):
        return validate(workflow, {x['type'] for x in self.catalog()})

    def save(self, workflow):
        errors = self.validate(workflow)
        if errors:
            raise ValueError('; '.join(errors))
        try:
            previous = self.store.workflow(workflow['id'])
        except ValueError:
            previous = None
        if previous and any(previous.get(k) != workflow.get(k) for k in ('nodes', 'connections', 'variables')):
            self.store.grant(workflow['id'], {})
        return self.store.save(workflow)

    def redact(self, value):
        text = json.dumps(value)
        with self.store.connect() as c:
            ids = [r['id'] for r in c.execute('SELECT id FROM credentials')]
        for id in ids:
            secret = self.store.secret(id)
            if secret:
                text = text.replace(json.dumps(secret)[1:-1], '[REDACTED]')
        return json.loads(text)

    def submit(self, id, data=None, key=None):
        with self.lock:
            if key:
                for existing in self.store.runs():
                    if existing['workflow_id'] == id and existing.get('idempotencyKey') == key:
                        return existing
            wf = self.store.workflow(id)
            errors = self.validate(wf)
            if errors:
                raise ValueError('; '.join(errors))
            if sum(r['status'] == 'queued' for r in self.store.runs()) >= 80:
                raise ValueError('Execution queue is full')
            run = {'id': uuid.uuid4().hex, 'workflow_id': id, 'workflow': wf, 'input': data,
                   'status': 'queued', 'nodes': {}, 'created': time.time(), 'idempotencyKey': key, 'approved': []}
            self.store.checkpoint(self.redact(run))
            self.store.audit('execution.queued', {'run': run['id'], 'workflow': id})
        return run

    def start(self):
        if self.thread:
            return
        self.thread = threading.Thread(target=self._coordinate, daemon=True)
        self.thread.start()

    def close(self):
        self.stop.set()
        with self.lock:
            for cancel in self.active.values():
                cancel.set()
        if self.thread:
            self.thread.join(timeout=2)
        self.pool.shutdown(wait=True)

    def _coordinate(self):
        while not self.stop.wait(.1):
            with self.lock:
                for run in reversed(self.store.runs()):
                    if run['status'] == 'queued' and run['id'] not in self.active and len(self.active) < self.limit:
                        cancel = threading.Event()
                        self.active[run['id']] = cancel
                        self.pool.submit(self._execute, run['id'], cancel)
            with self.store.connect() as c:
                due = list(c.execute('SELECT * FROM schedules WHERE enabled=1 AND next<=?', (time.time(),)))
                for s in due:
                    c.execute('UPDATE schedules SET next=? WHERE id=?', (time.time() + s['interval'], s['id']))
            for s in due:
                try:
                    self.submit(s['id'], {'scheduledAt': time.time()}, key=f'schedule:{s["next"]}')
                except Exception as error:
                    self.store.audit('schedule.failed', {'workflow': s['id'], 'error': str(error)[:300]})

    def schedule(self, id, interval):
        self.store.workflow(id)
        interval = float(interval)
        if not 1 <= interval <= 31536000:
            raise ValueError('Interval must be 1 second to 1 year')
        with self.store.connect() as c:
            c.execute('INSERT OR REPLACE INTO schedules VALUES(?,?,?,1)', (id, interval, time.time() + interval))
        self.store.audit('schedule.enabled', {'workflow': id, 'interval': interval})
        return {'id': id, 'interval': interval}

    def cancel(self, id):
        with self.lock:
            run = self.store.run(id)
            if id in self.active:
                self.active[id].set()
            elif run['status'] in ('queued', 'waiting_approval', 'interrupted'):
                run['status'] = 'cancelled'
                self.store.checkpoint(run)
        return {'id': id, 'requested': True}

    def resume(self, id, approve=False):
        with self.lock:
            run = self.store.run(id)
            if run['status'] not in ('interrupted', 'failed', 'timed_out', 'waiting_approval'):
                raise ValueError('Execution cannot be resumed from this state')
            if run['status'] == 'waiting_approval':
                if not approve:
                    raise PermissionError('Explicit approval is required')
                run['approved'].append(run['waitingNode'])
            run['status'] = 'queued'
            run.pop('error', None)
            self.store.checkpoint(run)
            self.store.audit('execution.resumed', {'run': id, 'approval': approve})
        return run

    def _execute(self, id, cancel):
        run = self.store.run(id)
        wf = run['workflow']
        run['status'] = 'running'
        self.store.checkpoint(run)
        context = NodeContext(self.store, wf, cancel, id)
        edges = wf.get('connections', [])
        pending = {n['id']: n for n in wf['nodes'] if run['nodes'].get(n['id'], {}).get('status') not in ('succeeded', 'skipped')}
        deadline = time.monotonic() + min(86400, max(1, float(wf.get('settings', {}).get('timeout', 3600))))
        context.deadline = deadline
        try:
            while pending:
                context.check()
                if time.monotonic() > deadline:
                    raise TimeoutError('Workflow deadline exceeded')
                progressed = False
                for nid, node in list(pending.items()):
                    incoming = [e for e in edges if e['to'] == nid]
                    if any(run['nodes'].get(e['from'], {}).get('status') not in ('succeeded', 'skipped') for e in incoming):
                        continue
                    progressed = True
                    live = []
                    for e in incoming:
                        parent = run['nodes'][e['from']]
                        if parent['status'] == 'skipped':
                            continue
                        port = e.get('port', 'out')
                        if port != 'out' and bool(parent.get('output', {}).get('condition')) != (port == 'true'):
                            continue
                        live.append(parent.get('output'))
                    if incoming and not live:
                        run['nodes'][nid] = {'status': 'skipped'}
                        pending.pop(nid)
                        self.store.checkpoint(run)
                        continue
                    data = run['input'] if not incoming else live[0] if len(live) == 1 else live
                    if (node['type'] == 'flow.approval' or node.get('breakpoint')) and nid not in run['approved']:
                        run['status'] = 'waiting_approval'
                        run['waitingNode'] = nid
                        self.store.checkpoint(run)
                        return
                    info = {'status': 'running', 'attempts': 0, 'started': time.time()}
                    run['nodes'][nid] = info
                    parameters = copy.deepcopy(node.get('parameters', {}))
                    kind = node['type']
                    if kind.startswith('plugin.'):
                        plugin = next(p for p in self.plugins() if p['id'] == kind[7:])
                        parameters = dict(plugin.get('parameters', {}), **parameters)
                        kind = plugin['base']
                    template = parameters.pop('template', None) if kind == 'data.map' else None
                    parameters = resolve(parameters, {'input': data, 'nodes': {k: v.get('output') for k, v in run['nodes'].items()}, 'variables': wf.get('variables', {})})
                    if kind == 'data.map':
                        parameters['template'] = template
                    attempts = node.get('retry', {}).get('attempts', 1)
                    for attempt in range(attempts):
                        info['attempts'] = attempt + 1
                        self.store.checkpoint(run)
                        try:
                            result = execute(kind, parameters, data, context)
                            if len(json.dumps(result)) > 4 * 1024 * 1024:
                                raise ValueError('Node output exceeds 4 MiB')
                            context.check()
                            if time.monotonic() > deadline:
                                raise TimeoutError('Workflow deadline exceeded')
                            info.update(status='succeeded', output=self.redact(result), finished=time.time())
                            break
                        except (Cancelled, PermissionError, TimeoutError):
                            raise
                        except Exception:
                            if attempt + 1 == attempts:
                                raise
                            context.wait(min(60, float(node.get('retry', {}).get('backoff', .2)) * 2**attempt))
                    pending.pop(nid)
                    self.store.checkpoint(run)
                if not progressed:
                    raise ValueError('Graph cannot progress')
            run['status'] = 'succeeded'
        except Exception as error:
            status = 'cancelled' if isinstance(error, Cancelled) else 'timed_out' if isinstance(error, TimeoutError) else 'failed'
            run['status'] = status
            run['error'] = self.redact(str(error)[:1000])
            for n in run['nodes'].values():
                if n['status'] == 'running':
                    n.update(status=status, error=run['error'])
        finally:
            self.store.checkpoint(run)
            with self.lock:
                self.active.pop(id, None)
            self.store.audit('execution.state', {'run': id, 'status': run['status']})
