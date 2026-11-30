"""Exercise scoped environment reads and host Dynamic Type updates over the guest wire."""
import json
import subprocess
import sys

p = subprocess.Popen([sys.argv[1]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)

def tree():
    while True:
        msg = json.loads(p.stdout.readline())
        if msg['type'] == 'tree':
            return msg['root']

def texts(n):
    result = [n['text']] if 'text' in n else []
    for child in n.get('children', []):
        result += texts(child)
    return result

def check(size, category):
    values = texts(tree())
    default = f'nil:leading:tail:nil:1.0:0.0:leftToRight:1.0:1.0:{size}:{category}:medium:false:false:false:false:false:false:false:standard:false:false:false:false:false:false:false'
    assert 'default:' + default in values, values
    assert 'sibling:' + default in values, values
    assert any(v.startswith('nested:4:leading:') for v in values), values
    assert any(v.startswith('outer:2:center:head:uppercase:0.5:3.0:rightToLeft:2.0:0.5:') and v.endswith(':large:true:true:true:true:false:false:true:increased:true:true:true:true:true:true:true') for v in values), values

try:
    check('large', 'large')
    for size, category in [('accessibility5', 'accessibilityExtraExtraExtraLarge'), (None, 'large')]:
        message = {'type': 'environment', 'appearance': 'light', 'viewport': {'width': 393, 'height': 852}}
        if size: message['dynamicTypeSize'] = size
        p.stdin.write(json.dumps(message) + '\n'); p.stdin.flush()
        check(size or 'large', category)
finally:
    p.kill()
    p.wait()
