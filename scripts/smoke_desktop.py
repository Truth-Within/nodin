"""Run the debug native-window smoke suite with isolated real filesystem/HTTP fixtures.
Requires built target/debug/{n3n,nodin}, a graphical session and custom-protocol build.
No browser automation, external servers, credentials or user workflows are used.
"""
import argparse
import http.server
import json
import os
import pathlib
import subprocess
import tempfile
import threading

parser = argparse.ArgumentParser()
parser.add_argument('--report', type=pathlib.Path, required=True)
args = parser.parse_args()
repo = pathlib.Path(__file__).resolve().parents[1]
suffix = '.exe' if os.name == 'nt' else ''
cli = repo / 'target/debug' / ('n3n' + suffix)
desktop = repo / 'target/debug' / ('nodin' + suffix)

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = b'{"nodin":"http-smoke"}'
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args):
        pass

with tempfile.TemporaryDirectory(prefix='nodin-desktop-smoke-') as tmp:
    root = pathlib.Path(tmp)
    state = root / 'state'
    folder = root / 'files'
    folder.mkdir()
    report = root / 'report.json'
    def call(*arguments):
        subprocess.run([str(cli), '--home', str(state), *arguments], check=True, stdout=subprocess.DEVNULL)
    with http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler) as server:
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            call('workflow', 'import', str(repo / 'examples/rust-hello.json'))
            call('permissions', 'grant-files', 'rust-hello', str(folder))
            call('permissions', 'grant-http', 'rust-hello', f'http://127.0.0.1:{server.server_port}')
            launched = subprocess.run([str(desktop)], env={**os.environ, 'NODIN_HOME': str(state), 'NODIN_SMOKE_REPORT': str(report)}, timeout=180)
            if not report.exists():
                raise SystemExit(f'desktop exited with status {launched.returncode} without a smoke report')
            result = json.loads(report.read_text())
            # Surface the in-app failure reason before checking the exit status.
            assert result['passed'] and launched.returncode == 0, result
            assert (folder / 'desktop-created.txt').read_text() == 'Created through nodin desktop'
            result['checks'].append('independent filesystem content verification')
            args.report.write_text(json.dumps(result, indent=2) + '\n')
            print(json.dumps({'passed': True, 'checks': len(result['checks']), 'report': str(args.report)}))
        finally:
            server.shutdown()
            worker.join(timeout=5)
