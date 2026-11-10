import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from engine.graph import resolve, import_n8n
from engine.runtime import Engine
from engine.store import Store

def workflow(nodes, connections=None, id='test'):
    return {'schemaVersion':1,'id':id,'name':'Test','nodes':nodes,'connections':connections or [],'variables':{},'permissions':{}}

def node(id, kind, parameters=None, **kw):
    return dict(id=id,type=kind,parameters=parameters or {},**kw)

class EngineTests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory()
        self.root=pathlib.Path(self.tmp.name)
        self.store=Store(self.root/'state')
        self.engine=Engine(self.store)
        self.engine.start()

    def tearDown(self):
        self.engine.close()
        self.tmp.cleanup()

    def wait(self, id, statuses=None):
        for _ in range(300):
            run=self.store.run(id)
            if run['status'] in (statuses or {'succeeded','failed','cancelled','timed_out','waiting_approval'}): return run
            time.sleep(.03)
        self.fail('Execution did not settle')

    def run_wf(self, wf, data=None):
        self.engine.save(wf)
        return self.wait(self.engine.submit(wf['id'],data)['id'])

    def test_order_references_and_versions(self):
        w=workflow([node('a','data.set',{'value':{'n':7}}),node('b','data.set',{'value':'{{input.n}}'})],[{'from':'a','to':'b'}])
        r=self.run_wf(w)
        self.assertEqual(r['nodes']['b']['output'],7)
        self.assertEqual(r['status'],'succeeded')
        self.engine.save(w)
        self.assertEqual(self.store.workflows()[0]['version'],2)
        self.assertEqual(Store(self.root/'state').workflow('test'),w)

    def test_cycle_and_missing_types(self):
        w=workflow([node('a','data.identity')],[{'from':'a','to':'a'}])
        self.assertTrue(self.engine.validate(w))
        with self.assertRaises(ValueError): self.engine.save(w)
        self.assertTrue(self.engine.validate(workflow([node('a','absent')])))

    def test_branch_skip_and_merge(self):
        w=workflow([node('a','logic.if',{'left':1,'equals':1}),node('yes','data.set',{'value':'yes'}),node('no','flow.fail'),node('join','data.merge')],
                   [{'from':'a','to':'yes','port':'true'},{'from':'a','to':'no','port':'false'},{'from':'yes','to':'join'},{'from':'no','to':'join'}])
        r=self.run_wf(w)
        self.assertEqual(r['status'],'succeeded')
        self.assertEqual(r['nodes']['no']['status'],'skipped')
        self.assertEqual(r['nodes']['join']['output'],'yes')

    def test_iteration(self):
        r=self.run_wf(workflow([node('map','data.map',{'items':[{'x':1},{'x':2}],'template':{'value':'{{item.x}}'}})]))
        self.assertEqual(r['nodes']['map']['output'],[{'value':1},{'value':2}])

    def test_permission_denial_and_grant(self):
        target=self.root/'out.txt'
        w=workflow([node('write','file.write',{'path':str(target),'text':'real output'})])
        self.assertEqual(self.run_wf(w)['status'],'failed')
        self.assertFalse(target.exists())
        self.store.grant('test',{'write':[str(self.root)]})
        self.assertEqual(self.run_wf(w)['status'],'succeeded')
        self.assertEqual(target.read_text(),'real output')
        self.assertEqual(self.run_wf(w)['status'],'failed')

    def test_path_escape_and_symlink(self):
        target=self.root/'outside';target.mkdir()
        allowed=self.root/'allowed';allowed.mkdir()
        self.store.grant('test',{'write':[str(allowed)]})
        r=self.run_wf(workflow([node('w','file.write',{'path':str(allowed/'..'/'outside'/'bad'),'text':'bad'})]))
        self.assertEqual(r['status'],'failed')
        if os.name=='posix':
            (allowed/'link').symlink_to(target,target_is_directory=True)
            r=self.run_wf(workflow([node('w','file.write',{'path':str(allowed/'link'/'bad'),'text':'bad'})]))
            self.assertEqual(r['status'],'failed')

    def test_retry_exhaustion(self):
        r=self.run_wf(workflow([node('fail','flow.fail',retry={'attempts':3,'backoff':.01})]))
        self.assertEqual(r['status'],'failed')
        self.assertEqual(r['nodes']['fail']['attempts'],3)

    def test_retry_recovers_real_process(self):
        script=self.root/'retry.py'
        script.write_text("import pathlib,sys\np=pathlib.Path('flag')\nexists=p.exists()\np.touch()\nsys.exit(0 if exists else 1)\n")
        self.store.grant('test',{'write':[str(self.root)],'executables':[str(pathlib.Path(sys.executable).resolve())]})
        r=self.run_wf(workflow([node('p','process.exec',{'argv':[sys.executable,str(script)],'cwd':str(self.root)},retry={'attempts':2,'backoff':.01})]))
        self.assertEqual(r['status'],'succeeded',r)
        self.assertEqual(r['nodes']['p']['attempts'],2)

    def test_approval_and_resume(self):
        w=workflow([node('a','flow.approval'),node('b','data.set',{'value':'approved'})],[{'from':'a','to':'b'}])
        r=self.run_wf(w)
        self.assertEqual(r['status'],'waiting_approval')
        with self.assertRaises(PermissionError):self.engine.resume(r['id'])
        self.engine.resume(r['id'],approve=True)
        self.assertEqual(self.wait(r['id'])['status'],'succeeded')

    def test_cancel(self):
        self.engine.save(workflow([node('wait','flow.delay',{'seconds':30})]))
        r=self.engine.submit('test')
        self.wait(r['id'],{'running'})
        self.engine.cancel(r['id'])
        self.assertEqual(self.wait(r['id'])['status'],'cancelled')

    def test_process_timeout(self):
        self.store.grant('test',{'write':[str(self.root)],'executables':[str(pathlib.Path(sys.executable).resolve())]})
        r=self.run_wf(workflow([node('p','process.exec',{'argv':[sys.executable,'-c','import time;time.sleep(20)'],'cwd':str(self.root),'timeout':.1})]))
        self.assertEqual(r['status'],'timed_out')

    def test_idempotency(self):
        self.engine.save(workflow([node('a','data.identity')]))
        a=self.engine.submit('test',key='same')
        b=self.engine.submit('test',key='same')
        self.assertEqual(a['id'],b['id'])

    def test_schedule_without_desktop(self):
        self.engine.save(workflow([node('a','data.identity')]))
        self.engine.schedule('test',1)
        time.sleep(1.4)
        self.assertTrue(any(r['status']=='succeeded' for r in self.store.runs()))

    def test_encryption_redaction_and_export(self):
        secret='unique-secret-123456'
        self.store.set_secret('example',secret)
        self.assertEqual(self.store.secret('example'),secret)
        with self.store.connect() as c:
            self.assertNotIn(secret.encode(),c.execute('SELECT value FROM credentials').fetchone()[0])
        r=self.run_wf(workflow([node('x','data.set',{'value':secret})]))
        self.assertEqual(r['nodes']['x']['output'],'[REDACTED]')
        self.assertNotIn('credentials',self.store.workflow('test'))

    def test_plugin_install_use_remove(self):
        manifest={'schemaVersion':1,'id':'hello','name':'Hello','base':'data.set','parameters':{'value':{'hello':'world'}},'permissions':[]}
        self.engine.install(manifest)
        r=self.run_wf(workflow([node('x','plugin.hello')]))
        self.assertEqual(r['nodes']['x']['output'],{'hello':'world'})
        self.engine.remove('hello')
        self.assertTrue(self.engine.validate(self.store.workflow('test')))
        with self.assertRaises(ValueError):self.engine.install(dict(manifest,base='process.exec'))

    def test_organizer_real_files(self):
        source=self.root/'downloads';source.mkdir()
        (source/'a.txt').write_text('a')
        (source/'b.csv').write_text('b')
        self.store.grant('test',{'read':[str(source)],'write':[str(source)]})
        r=self.run_wf(workflow([node('o','file.organize',{'path':str(source)})]))
        self.assertEqual(r['status'],'succeeded')
        self.assertEqual((source/'txt'/'a.txt').read_text(),'a')
        self.assertFalse((source/'a.txt').exists())

    def test_csv_xml_and_expression_safety(self):
        r=self.run_wf(workflow([node('a','data.csv',{'text':'a,b\n1,2'})]))
        self.assertEqual(r['nodes']['a']['output'],[{'a':'1','b':'2'}])
        r=self.run_wf(workflow([node('a','data.xml',{'text':'<!DOCTYPE x><x/>'})]))
        self.assertEqual(r['status'],'failed')
        self.assertEqual(resolve('{{__import__("os")}}',{}),'{{__import__("os")}}')

    def test_http_real_server_and_network_denial(self):
        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                self.send_response(200);self.end_headers();self.wfile.write(b'{"ok":true}')
            def log_message(self,*args):pass
        server=ThreadingHTTPServer(('127.0.0.1',0),Handler)
        thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
        try:
            url='http://127.0.0.1:'+str(server.server_port)
            w=workflow([node('h','http.request',{'url':url})])
            self.assertEqual(self.run_wf(w)['status'],'failed')
            self.store.grant('test',{'network':[url]})
            r=self.run_wf(w)
            self.assertEqual(r['nodes']['h']['output']['body'],{'ok':True})
        finally:server.shutdown();server.server_close();thread.join()

    def test_workflow_deadline_interrupts_delay(self):
        w=workflow([node('delay','flow.delay',{'seconds':30})])
        w['settings']={'timeout':1}
        started=time.monotonic()
        self.assertEqual(self.run_wf(w)['status'],'timed_out')
        self.assertLess(time.monotonic()-started,4)

    def test_edit_revokes_host_grants(self):
        w=workflow([node('a','data.identity')])
        self.engine.save(w)
        self.store.grant('test',{'write':[str(self.root)]})
        w['nodes'][0]['type']='file.write'
        w['nodes'][0]['parameters']={'path':str(self.root/'bad'),'text':'bad'}
        self.engine.save(w)
        self.assertEqual(self.store.grants('test'),{})
        self.assertEqual(self.wait(self.engine.submit('test')['id'])['status'],'failed')
        self.assertFalse((self.root/'bad').exists())

    def test_recovery_finds_runs_outside_history_window(self):
        self.engine.close()
        for i in range(110):
            self.store.checkpoint({'id':str(i),'workflow_id':'test','status':'running' if i==0 else 'succeeded','created':i})
        self.assertEqual(len(self.store.runs()),100)
        self.engine=Engine(self.store)
        self.assertEqual(self.store.run('0')['status'],'interrupted')
        self.assertEqual(self.store.runs({'running'}),[])

    def test_database_backup(self):
        self.engine.save(workflow([node('a','data.identity')]))
        path=self.root/'backup.sqlite'
        self.store.backup(path)
        self.assertGreater(path.stat().st_size,0)

    def test_n8n_import_report(self):
        r=import_n8n({'nodes':[{'name':'Start','type':'n8n-nodes-base.manualTrigger'}]})
        self.assertTrue(r['executable'])
        r=import_n8n({'nodes':[{'name':'Code','type':'n8n-nodes-base.code'}]})
        self.assertFalse(r['executable'])
        self.assertTrue(r['unsupported'])

    @unittest.skipUnless(shutil.which('ffmpeg'),'FFmpeg unavailable')
    def test_media_real_encoding(self):
        output=self.root/'tone.wav'
        ffmpeg=shutil.which('ffmpeg')
        self.store.grant('test',{'write':[str(self.root)],'executables':[str(pathlib.Path(ffmpeg).resolve())]})
        r=self.run_wf(workflow([node('media','media.ffmpeg',{'argv':[ffmpeg,'-f','lavfi','-i','sine=frequency=440:duration=0.1',str(output)],'cwd':str(self.root),'timeout':10})]))
        self.assertEqual(r['status'],'succeeded',r)
        self.assertGreater(output.stat().st_size,100)

if __name__=='__main__':unittest.main()
