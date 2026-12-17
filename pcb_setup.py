"""PCB Inspector: local MCP server and operator-reviewed template authoring."""
import argparse
import base64
import io
import json
import os
from pathlib import Path
import re
import sys
import uuid
import warnings
from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
# Station root: same folders the desktop app uses (templates/, golden_images/).
# PCB_INSPECTOR_HOME is shared with the Rust edition so both see one station.
ROOT = Path(os.getenv('PCB_SETUP_HOME') or os.getenv('PCB_INSPECTOR_HOME') or HERE).resolve()
TOOLS = json.loads((HERE / 'pcb_tools.json').read_text(encoding='utf8'))
LIMIT = 24 * 1024 * 1024


def require(ok, message):
    if not ok:
        raise ValueError(message)


def folder(name):
    path = ROOT / name
    require(not path.is_symlink() and path.resolve().parent == ROOT, 'Invalid station folder')
    path.mkdir(parents=True, exist_ok=True)
    return path


def photo_name(name):
    require(isinstance(name, str) and re.fullmatch(r'[A-Za-z0-9_-][A-Za-z0-9_. -]{0,119}\.(?:jpe?g|png)', name, re.I),
            'Use a simple PNG or JPG filename from ai_inbox, not a path')
    return name


def decode(data):
    require(0 < len(data) <= LIMIT, 'Image must be at most 24 MiB')
    with warnings.catch_warnings():
        warnings.simplefilter('error', Image.DecompressionBombWarning)
        with Image.open(io.BytesIO(data), formats=['PNG', 'JPEG']) as im:
            require(im.width * im.height <= 25000000 and max(im.size) <= 12000, 'Image exceeds 25 MP or 12000 px per side')
            require(im.getexif().get(274, 1) == 1, 'Apply EXIF orientation and export a PNG first')
            require(im.mode in ('L', 'RGB'), 'Use 8-bit RGB or grayscale without transparency')
            return im.convert('RGB')


def load_photo(name):
    path = folder('ai_inbox') / photo_name(name)
    require(not path.is_symlink() and path.is_file() and path.stat().st_size <= LIMIT, 'Missing or oversized inbox file')
    return decode(path.read_bytes())


def preview(im):
    thumb = im.copy()
    thumb.thumbnail((1536, 1536))
    stream = io.BytesIO()
    thumb.save(stream, format='JPEG', quality=92)
    return base64.b64encode(stream.getvalue()).decode('ascii')


def threshold(x):
    require(type(x) in (int, float) and 0 < x <= 100, 'Threshold must be in (0,100]')
    return x


def recipe(spec, im):
    name = spec['name']
    require(isinstance(name, str) and re.fullmatch('[A-Za-z0-9][A-Za-z0-9_-]{0,63}', name)
            and not re.fullmatch(r'CON|PRN|AUX|NUL|COM[0-9]|LPT[0-9]', name, re.I), 'Use a safe board_revision_side name')
    rows, codes = spec['components'], spec['codes']
    require(isinstance(rows, list) and 1 <= len(rows) <= 200 and isinstance(codes, list) and len(codes) <= 16,
            'Provide 1-200 components and 0-16 code regions')
    result = dict(template_name=name, module_similarity_threshold=threshold(spec['module_threshold']),
                  golden_image_path='', components=[], code_regions=[])
    seen = set()
    for i, item in enumerate(rows + codes):
        box = item['box']
        require(isinstance(box, list) and len(box) == 4 and all(type(v) is int for v in box), 'Use integer [left,top,right,bottom]')
        l, t, r, b = box
        require(0 <= l < r <= 1000 and 0 <= t < b <= 1000, 'Box outside normalized image')
        x, y = l * im.width // 1000, t * im.height // 1000
        w, h = (r * im.width + 999) // 1000 - x, (b * im.height + 999) // 1000 - y
        require(min(w, h) >= 3, 'Box is smaller than 3 pixels')
        a = dict(x=x, y=y, w=w, h=h, line_width=2)
        if i < len(rows):
            ref = item['name']
            require(isinstance(ref, str) and re.fullmatch('[A-Za-z0-9][A-Za-z0-9_ .-]{0,47}', ref)
                    and ref.lower() not in seen, 'Invalid or duplicate component name')
            seen.add(ref.lower())
            require(item['shape'] in ('rect', 'circle'), 'Invalid shape')
            result['components'].append(dict(a, name=ref, shape=item['shape'], component_id=str(uuid.uuid4()),
                                              similarity_threshold=threshold(item['threshold']), font_size=10))
        else:
            require(item['type'] in ('QR', 'Barcode', 'OCR', 'Auto'), 'Invalid code type')
            result['code_regions'].append(dict(a, code_type=item['type'], enabled=True, shape='rect', region_id=str(uuid.uuid4())))
    return result


def overlay(im, template):
    view = im.copy()
    draw = ImageDraw.Draw(view)
    for region in template['components'] + template['code_regions']:
        x, y, w, h = (region[k] for k in ('x','y','w','h'))
        color = 'cyan' if 'name' in region else 'orange'
        shape = draw.ellipse if region['shape'] == 'circle' else draw.rectangle
        shape((x,y,x+w-1,y+h-1), outline=color, width=2)
        draw.text((x,max(0,y-14)), region.get('name') or region['code_type'], fill=color, stroke_width=1, stroke_fill='black')
    return view


def stage(im, spec):
    template = recipe(spec, im)
    token = uuid.uuid4().hex
    dest = folder('ai_drafts') / token
    dest.mkdir()
    im.save(dest / 'golden.png')
    view = overlay(im, template)
    view.save(dest / 'preview.png')
    (dest / 'proposal.json').write_text(json.dumps(spec, indent=2), encoding='utf8')
    return {'draft': token, 'review': str(dest / 'preview.png'), 'template': template['template_name'],
            'next': 'Review full-resolution preview and thresholds locally. No template published.'}, view


def publish(path, data):
    tmp = path.with_name('.' + uuid.uuid4().hex + '.tmp')
    try:
        with tmp.open('xb') as f:
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        os.link(tmp, path)  # atomic, fails if name already exists
    finally:
        tmp.unlink(missing_ok=True)


def approve(token):
    require(re.fullmatch('[a-f0-9]{32}', token), 'Invalid draft ID')
    dest = folder('ai_drafts') / token
    require(not dest.is_symlink(), 'Invalid draft directory')
    data = (dest / 'golden.png').read_bytes()
    with Image.open(io.BytesIO(data), formats=['PNG']) as raw:
        im = raw.convert('RGB')
    spec = json.loads((dest / 'proposal.json').read_text(encoding='utf8'))
    template = recipe(spec, im)
    overlay(im, template).save(dest / 'preview.png')
    print('Review:', dest / 'preview.png', '\n', json.dumps(spec, indent=2))
    name = template['template_name']
    require(input(f'Confirm known-good board and reviewed regions. Type {name} to publish: ') == name, 'Not published')
    golden = folder('golden_images') / f'{name}_{token}.png'
    target = folder('templates') / (name + '.json')
    template['golden_image_path'] = str(golden)
    publish(golden, data)
    try:
        publish(target, json.dumps(template, indent=2).encode())
    except Exception:
        golden.unlink(missing_ok=True)
        raise
    print('Published:', target, '\nValidate on independent pass/fail boards before line use.')
    return target


def call(name, args):
    if name == 'list_boards':
        names = []
        for p in folder('ai_inbox').iterdir():
            if p.is_file() and not p.is_symlink():
                try:
                    names.append(photo_name(p.name))
                except ValueError:
                    pass
        return {'images': sorted(names)}, None
    im = load_photo(args['image'])
    if name == 'view_board':
        return {'size': im.size, 'questions': QUESTIONS}, im
    if name == 'draft_setup':
        require(args.get('known_good') is True, 'Ask operator to confirm known-good reference first')
        return stage(im, {k: args[k] for k in ("name", "module_threshold", "components", "codes")})
    raise ValueError('Unknown tool')


QUESTIONS = ['Is this a known-good board captured in the inspection fixture?',
             'What are the product, revision and board side?',
             'Which components must be inspected and which regions ignored?',
             'Which serial code region and type, if any?',
             'What module and component limits should be trialled? These need qualification.']


def rpc(req):
    if not isinstance(req, dict) or req.get('jsonrpc') != '2.0' or not isinstance(req.get('method'), str):
        return {'jsonrpc':'2.0','id':None,'error':{'code':-32600,'message':'Invalid Request'}}
    if 'id' not in req:
        return None
    reply = {'jsonrpc':'2.0','id':req['id']}
    method = req['method']
    params = req.get('params') or {}
    if not isinstance(params, dict):
        return dict(reply, error={'code':-32602,'message':'Invalid parameters'})
    if method == 'initialize':
        v = params.get('protocolVersion')
        result = {'protocolVersion':v if v in ('2024-11-05','2025-03-26','2025-06-18','2025-11-25') else '2025-11-25',
                  'capabilities':{'tools':{}},'serverInfo':{'name':'pcb-inspector','version':'1.0.0'},
                  'instructions':'Only view photos the operator authorizes. Ask the view_board questions before drafting. Never infer qualification.'}
    elif method == 'ping':
        result = {}
    elif method == 'tools/list':
        result = {'tools':TOOLS}
    elif method == 'tools/call':
        if params.get('name') not in [t['name'] for t in TOOLS]:
            return dict(reply,error={'code':-32602,'message':'Unknown tool'})
        try:
            obj, view = call(params['name'], params.get('arguments', {}))
            blocks = [{'type':'text','text':json.dumps(obj)}]
            if view is not None:
                blocks.append({'type':'image','mimeType':'image/jpeg','data':preview(view)})
            result = {'content':blocks,'isError':False}
        except Exception as e:
            result = {'content':[{'type':'text','text':str(e)}],'isError':True}
    else:
        return dict(reply,error={'code':-32601,'message':'Method not found'})
    return dict(reply,result=result)


def serve():
    for line in sys.stdin.buffer:
        try:
            reply = rpc(json.loads(line))
        except (ValueError, UnicodeError, RecursionError):
            reply = {'jsonrpc':'2.0','id':None,'error':{'code':-32700,'message':'Parse error'}}
        if reply is not None:
            print(json.dumps(reply, allow_nan=False), flush=True)


def main():
    global ROOT
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--home', type=Path, help='Project root or Rust PCB_INSPECTOR_HOME')
    cmds = parser.add_subparsers(dest='command', required=True)
    cmds.add_parser('serve')
    cmds.add_parser('init')
    cmds.add_parser('approve').add_argument('draft')
    w = cmds.add_parser('wizard')
    w.add_argument('photo', type=Path)
    w.add_argument('--provider', choices=['ollama','claude','gemini','openai','compatible'], required=True)
    w.add_argument('--model', required=True)
    opts = parser.parse_args()
    if opts.home:
        ROOT = opts.home.resolve()
    if opts.command == 'serve':
        serve()
    elif opts.command == 'init':
        print('Place authorized PNG or JPEG photos in', folder('ai_inbox'))
        print(json.dumps({'mcpServers':{'pcb-inspector':{'command':sys.executable,'args':[str(HERE/'pcb_setup.py'),'--home',str(ROOT),'serve']}}}, indent=2))
    elif opts.command == 'approve':
        approve(opts.draft)
    else:
        from pcb_vision import wizard
        wizard(opts, decode, preview, stage, QUESTIONS)


if __name__ == '__main__':
    try:
        main()
    except (ValueError, OSError, KeyError, TypeError, EOFError, RuntimeError, IndexError) as exc:
        sys.exit(f'Setup stopped: {exc}')
