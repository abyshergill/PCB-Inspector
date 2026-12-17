import json, os, subprocess, sys, tempfile, unittest
from pathlib import Path
from unittest.mock import patch
from PIL import Image
import pcb_setup as p
import pcb_vision as v


class SetupTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        redirect = patch.object(p,'ROOT',self.root)
        redirect.start()
        self.addCleanup(redirect.stop)
        self.img = Image.new('RGB',(320,200),'green')
        self.img.paste('white',(32,20,96,80))
        self.img.save(p.folder('ai_inbox')/'good.png')
        self.s = dict(name='A_R1_TOP', image='good.png', known_good=True, module_threshold=90,
                      components=[dict(name='U1', threshold=95, shape='rect',box=[100,100,300,400])],
                      codes=[dict(type='QR',box=[500,500,800,800])])

    def test_stdio(self):
        reqs = [('initialize',{'protocolVersion':'2025-06-18'}),('tools/list',{}),('tools/call',{'name':'list_boards'}),
                ('tools/call',{'name':'view_board','arguments':{'image':'good.png'}}),('tools/call',{'name':'draft_setup','arguments':self.s})]
        lines = [json.dumps(dict(jsonrpc='2.0',id=i,method=m,params=a)) for i,(m,a) in enumerate(reqs)]
        lines.insert(1,'{"jsonrpc":"2.0","method":"notifications/initialized"}')
        out = subprocess.run([sys.executable,p.__file__,'--home',str(self.root),'serve'],text=True,
                input='\n'.join(lines)+'\n',capture_output=True,check=True)
        replies = [json.loads(line)['result'] for line in out.stdout.splitlines()]
        self.assertEqual(len(replies),5)
        self.assertEqual(len(replies[1]['tools']),3)
        self.assertIn('good.png',replies[2]['content'][0]['text'])
        for r in replies[3:]: self.assertEqual(r['content'][1]['type'],'image')
        self.assertFalse((self.root/'templates').exists())

    def test_publish(self):
        draft,_ = p.call('draft_setup',self.s)
        with patch('builtins.input',return_value=self.s['name']), patch('builtins.print'):
            path = p.approve(draft['draft'])
            original = path.read_bytes()
            other,_ = p.call('draft_setup',self.s)
            with self.assertRaises(FileExistsError): p.approve(other['draft'])
            self.assertEqual(original,path.read_bytes())
        doc=json.loads(original)
        self.assertEqual(doc['components'][0]['w'],64)
        self.assertTrue(Path(doc['golden_image_path']).exists())
        self.assertEqual(len(list((self.root/'golden_images').iterdir())),1)

    def test_bad_input(self):
        for changes in [dict(known_good=False),dict(name='../bad'),dict(image='../bad.png'),dict(module_threshold=101),
                        dict(components=[]),dict(components=self.s['components']*2),dict(codes=[dict(type='QR',box=[0,0,1005,800])])]:
            with self.assertRaises(ValueError): p.call('draft_setup',dict(self.s,**changes))

    def test_providers(self):
        with patch.dict(os.environ,{'GEMINI_API_KEY':'mock','OPENAI_API_KEY':'mock','ANTHROPIC_API_KEY':'mock','PCB_VISION_URL':'http://localhost:1234/v1/chat/completions'}):
            for provider in ['ollama','openai','claude','gemini','compatible']:
                u,h,b = v.request_for(provider,'vision','query','JPEG_TEST')
                self.assertIn('JPEG_TEST',json.dumps(b))
                with self.assertRaises(ValueError): v.infer(provider,'vision','query','img',lambda _: False)

    def test_wizard(self):
        from types import SimpleNamespace
        opts=SimpleNamespace(photo=self.root/'ai_inbox/good.png',provider='ollama',model='test')
        with patch('builtins.input',side_effect=['yes','Test','U1','none','','','upper left']), patch('builtins.print'), \
             patch.object(v,'infer',side_effect=[{'question':'Location?'},self.s]):
            v.wizard(opts,p.decode,p.preview,p.stage,p.QUESTIONS)
        self.assertEqual(len(list(self.root.glob('ai_drafts/*/preview.png'))),1)

    def test_response_formats(self):
        from unittest.mock import MagicMock
        examples = dict(claude={'content':[{'type':'text','text':'{}'}]},
                        ollama={'message':{'content':'{}'}},
                        gemini={'candidates':[{'content':{'parts':[{'text':'{}'}]}}]},
                        openai={'choices':[{'message':{'content':'```json\n{}\n```'}}]})
        examples['compatible']=examples['openai']
        with patch.dict(os.environ,{'GEMINI_API_KEY':'mock','OPENAI_API_KEY':'mock','ANTHROPIC_API_KEY':'mock','PCB_VISION_URL':'http://localhost:1234/v1/chat/completions'}):
            for name, obj in examples.items():
                op=MagicMock()
                op.open.return_value.__enter__.return_value.read.return_value = json.dumps(obj).encode()
                with patch.object(v.urllib.request, 'build_opener',return_value=op):
                    self.assertEqual(v.infer(name,'vision','question','im',lambda url: True),{})

    def test_cancel(self):
        draft,_ = p.call('draft_setup',self.s)
        with patch('builtins.input',return_value='cancel'), patch('builtins.print'):
            with self.assertRaises(ValueError): p.approve(draft['draft'])
        self.assertFalse((self.root/'templates').exists())

    def test_project_model(self):
        try:
            from core.models import MasterTemplate
        except ImportError:
            self.skipTest('Run from the Python application root for model round-trip')
        template=p.recipe(self.s,self.img)
        self.assertEqual(MasterTemplate.from_dict(template).to_dict(),template)

    def test_app_loads_approved_template(self):
        """An approved AI draft must load through the desktop app's own manager."""
        try:
            from core.template_manager import MasterTemplateManager
        except ImportError:
            self.skipTest('Run from the Python application root')
        draft, _ = p.call('draft_setup', self.s)
        with patch('builtins.input', return_value=self.s['name']), patch('builtins.print'):
            p.approve(draft['draft'])
        manager = MasterTemplateManager(str(self.root / 'templates'))
        self.assertEqual(manager.latest_template(), self.s['name'])
        loaded = manager.load(self.s['name'])
        self.assertEqual(loaded.components[0].name, 'U1')
        self.assertEqual(loaded.code_regions[0].code_type, 'QR')
        self.assertTrue(Path(loaded.golden_image_path).exists())

    def test_shared_station_home(self):
        """PCB_INSPECTOR_HOME (used by the Rust edition) selects the station root."""
        env = {k: v for k, v in os.environ.items() if k != 'PCB_SETUP_HOME'}
        env['PCB_INSPECTOR_HOME'] = str(self.root / 'station')
        out = subprocess.run([sys.executable, p.__file__, 'init'], env=env, text=True,
                             capture_output=True, check=True)
        self.assertTrue((self.root / 'station' / 'ai_inbox').is_dir())
        config = json.loads(out.stdout[out.stdout.index('{'):])
        self.assertIn(str(self.root / 'station'), config['mcpServers']['pcb-inspector']['args'])
