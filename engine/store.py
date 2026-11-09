"""Durable SQLite state and encrypted credentials; never export secret values."""
import contextlib
import json
import os
import pathlib
import sqlite3
import time
from cryptography.fernet import Fernet


def home():
    return pathlib.Path(os.environ.get('NODIN_HOME', pathlib.Path.home() / '.nodin')).resolve()


class Store:
    def __init__(self, root=None):
        self.root = pathlib.Path(root or home()).resolve()
        self.root.mkdir(parents=True, exist_ok=True, mode=0o700)
        self.db = self.root / 'state.sqlite3'
        with self.connect() as c:
            c.executescript('''
            PRAGMA journal_mode=WAL;
            CREATE TABLE IF NOT EXISTS migrations(version INTEGER PRIMARY KEY);
            INSERT OR IGNORE INTO migrations VALUES(1);
            CREATE TABLE IF NOT EXISTS workflows(id TEXT PRIMARY KEY,body TEXT NOT NULL,version INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS versions(id TEXT,version INTEGER,body TEXT,PRIMARY KEY(id,version));
            CREATE TABLE IF NOT EXISTS runs(id TEXT PRIMARY KEY,workflow_id TEXT,status TEXT,body TEXT,created REAL,updated REAL);
            CREATE TABLE IF NOT EXISTS schedules(id TEXT PRIMARY KEY,interval REAL,next REAL,enabled INTEGER);
            CREATE TABLE IF NOT EXISTS credentials(id TEXT PRIMARY KEY,value BLOB);
            CREATE TABLE IF NOT EXISTS audit(id INTEGER PRIMARY KEY AUTOINCREMENT,at REAL,action TEXT,detail TEXT);
            CREATE TABLE IF NOT EXISTS grants(workflow_id TEXT PRIMARY KEY,body TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS plugins(id TEXT PRIMARY KEY,body TEXT NOT NULL);
            ''')
        if os.name == 'posix':
            self.db.chmod(0o600)

    @contextlib.contextmanager
    def connect(self):
        c = sqlite3.connect(self.db, timeout=15)
        c.row_factory = sqlite3.Row
        c.execute('PRAGMA busy_timeout=15000')
        try:
            with c:
                yield c
        finally:
            c.close()

    def audit(self, action, detail):
        with self.connect() as c:
            c.execute('INSERT INTO audit(at,action,detail) VALUES(?,?,?)', (time.time(), action, json.dumps(detail)))

    def save(self, wf):
        with self.connect() as c:
            row = c.execute('SELECT version FROM workflows WHERE id=?', (wf['id'],)).fetchone()
            version = row['version'] + 1 if row else 1
            body = json.dumps(wf)
            c.execute('INSERT OR REPLACE INTO workflows VALUES(?,?,?)', (wf['id'], body, version))
            c.execute('INSERT INTO versions VALUES(?,?,?)', (wf['id'], version, body))
        self.audit('workflow.saved', {'id': wf['id'], 'version': version})
        return {'id': wf['id'], 'version': version}

    def workflow(self, id):
        with self.connect() as c:
            row = c.execute('SELECT body FROM workflows WHERE id=?', (id,)).fetchone()
        if not row:
            raise ValueError('Workflow not found: ' + id)
        return json.loads(row['body'])

    def workflows(self):
        with self.connect() as c:
            return [dict(json.loads(r['body']), version=r['version']) for r in c.execute('SELECT * FROM workflows ORDER BY id')]

    def run(self, id):
        with self.connect() as c:
            row = c.execute('SELECT body FROM runs WHERE id=?', (id,)).fetchone()
        if not row:
            raise ValueError('Execution not found')
        return json.loads(row['body'])

    def runs(self, statuses=None):
        with self.connect() as c:
            if statuses:
                marks = ','.join('?' for _ in statuses)
                rows = c.execute('SELECT body FROM runs WHERE status IN (' + marks + ') ORDER BY created', tuple(statuses))
            else:
                rows = c.execute('SELECT body FROM runs ORDER BY created DESC LIMIT 100')
            return [json.loads(r['body']) for r in rows]

    def checkpoint(self, run):
        run['updated'] = time.time()
        with self.connect() as c:
            c.execute('INSERT OR REPLACE INTO runs VALUES(?,?,?,?,?,?)',
                      (run['id'], run['workflow_id'], run['status'], json.dumps(run), run['created'], run['updated']))

    def grant(self, id, grants):
        if not isinstance(grants, dict):
            raise ValueError('Grants must be an object')
        with self.connect() as c:
            c.execute('INSERT OR REPLACE INTO grants VALUES(?,?)', (id, json.dumps(grants)))
        self.audit('permissions.changed', {'workflow': id, 'grants': grants})

    def grants(self, id):
        with self.connect() as c:
            r = c.execute('SELECT body FROM grants WHERE workflow_id=?', (id,)).fetchone()
        return json.loads(r['body']) if r else {}

    def cipher(self):
        path = self.root / 'vault.key'
        try:
            fd = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
        except FileExistsError:
            pass
        else:
            with os.fdopen(fd, 'wb') as f:
                f.write(Fernet.generate_key())
        return Fernet(path.read_bytes())

    def set_secret(self, id, value):
        encrypted = self.cipher().encrypt(value.encode())
        with self.connect() as c:
            c.execute('INSERT OR REPLACE INTO credentials VALUES(?,?)', (id, encrypted))
        self.audit('credential.saved', {'id': id})

    def secret(self, id):
        with self.connect() as c:
            r = c.execute('SELECT value FROM credentials WHERE id=?', (id,)).fetchone()
        if not r:
            raise ValueError('Credential reference not found')
        return self.cipher().decrypt(r['value']).decode()

    def backup(self, destination):
        with self.connect() as source, sqlite3.connect(destination) as target:
            source.backup(target)
        return {'path': str(destination), 'note': 'Encrypted vault key must be backed up separately and securely.'}
