import json
import os
import pathlib
import subprocess
import sys
import tempfile
import time
import unittest
import urllib.request
import urllib.error

ROOT=pathlib.Path(__file__).resolve().parents[1]

class ServiceTests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory()
        self.env=dict(os.environ,NODIN_HOME=self.tmp.name)
        self.cli=['%s'%sys.executable,str(ROOT/'n3n.py')]
        self.call('up','--detach')

    def tearDown(self):
        self.call('engine','stop')
        for _ in range(100):
            if not (pathlib.Path(self.tmp.name)/'connection.json').exists():break
            time.sleep(.05)
        self.tmp.cleanup()

    def call(self,*args,ok=True):
        p=subprocess.run([*self.cli,*args],env=self.env,text=True,capture_output=True,timeout=20)
        if ok:self.assertEqual(p.returncode,0,p.stderr)
        return json.loads(p.stdout or p.stderr)

    def test_cli_lifecycle_import_run_export_restart(self):
        self.call('workflow','import',str(ROOT/'examples/hello.json'))
        r=self.call('workflow','run','hello','--wait')
        self.assertEqual(r['status'],'succeeded')
        self.assertEqual(r['nodes']['review']['output']['product'],'nodin')
        self.assertEqual(self.call('workflow','export','hello')['id'],'hello')
        self.assertEqual(len(self.call('workflow','list')),1)
        self.assertEqual(self.call('up','--detach')['pid'],self.call('doctor')['engine']['pid'])
        self.call('engine','stop')
        for _ in range(100):
            if not (pathlib.Path(self.tmp.name)/'connection.json').exists():break
            time.sleep(.05)
        self.call('up','--detach')
        self.assertEqual(self.call('runs','get',r['id'])['status'],'succeeded')

    def test_auth_and_origin(self):
        state=json.loads((pathlib.Path(self.tmp.name)/'connection.json').read_text())
        url='http://127.0.0.1:'+str(state['port'])+'/rpc'
        for headers,code in [({},401),({'Authorization':'Bearer '+state['token'],'Origin':'https://evil.example'},403)]:
            req=urllib.request.Request(url,b'{"method":"health"}',headers)
            with self.assertRaises(urllib.error.HTTPError) as error:urllib.request.urlopen(req)
            self.assertEqual(error.exception.code,code)

    def test_plugins_and_schedule(self):
        self.call('plugins','install',str(ROOT/'examples/hello-plugin.json'))
        self.assertEqual(self.call('plugins','list')[0]['id'],'greeting')
        self.call('plugins','remove','greeting')
        self.assertEqual(self.call('plugins','list'),[])
        self.call('workflow','import',str(ROOT/'examples/hello.json'))
        self.call('workflow','schedule','hello','--every','1')
        time.sleep(1.5)
        self.assertTrue(self.call('runs','list'))
        self.call('workflow','unschedule','hello')

if __name__=='__main__':unittest.main()
