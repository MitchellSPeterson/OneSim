"""Exercise presentation and focus environment values over guest actions."""
import json
import subprocess
import sys

p = subprocess.Popen([sys.argv[1]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)

def walk(value):
    if isinstance(value, dict):
        yield value
        for key, child in value.items():
            if key == 'under': continue
            yield from walk(child)
    elif isinstance(value, list):
        for child in value:
            yield from walk(child)

def tree():
    while True:
        line = p.stdout.readline()
        assert line, 'guest exited before submitting a tree'
        message = json.loads(line)
        if message['type'] == 'tree': return message

def texts(t): return [n['text'] for n in walk(t) if 'text' in n]

def click(t, label, last=False, sheet=False):
    buttons = [n for n in walk(t) if n.get('kind') == 'button' and n.get('label', {}).get('text') == label]
    if sheet: buttons = [n for n in buttons if '/sheet/' in n.get('id', '')]
    assert buttons, (label, t)
    p.stdin.write(json.dumps({'type': 'action', 'id': buttons[-1 if last else 0]['action'], 'version': t['version']}) + '\n')
    p.stdin.flush()
    return tree()

try:
    t = tree()
    assert 'Presented: false false' in texts(t) and 'Focused: false' in texts(t), texts(t)
    t = click(t, 'Focus')
    assert 'Focused: true' in texts(t), texts(t)
    t = click(t, 'Sheet')
    assert 'Presented: true true' in texts(t), texts(t)
    t = click(t, 'Dismiss', sheet=True)
    assert 'Presented: true true' not in texts(t), texts(t)
    t = click(t, 'Push')
    assert 'Presented: true true' in texts(t), texts(t)
    t = click(t, 'Dismiss', last=True)
    assert 'Presented: true true' not in texts(t), texts(t)
finally:
    p.kill()
    p.wait()
