"""Liquid Glass container, ID, union, transition, ellipse, and enabled wire tests (protocol section F)."""
import json
import subprocess
import sys

p = subprocess.Popen([sys.argv[1]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)


def send(**m):
    p.stdin.write(json.dumps(m) + '\n')
    p.stdin.flush()


def recv():
    return json.loads(p.stdout.readline())


def tree():
    while True:
        msg = recv()
        if msg['type'] == 'tree':
            return msg['root'], msg['version']


def walk(n):
    yield n
    for v in n.values():
        if isinstance(v, dict) and 'kind' in v:
            yield from walk(v)
        if isinstance(v, list):
            for c in v:
                if isinstance(c, dict) and 'kind' in c:
                    yield from walk(c)


def by_text(root, text):
    return next(n for n in walk(root) if n.get('text') == text)


def by_kind(root, kind):
    return next(n for n in walk(root) if n.get('kind') == kind)


assert recv()['type'] == 'hello'
root, version = tree()

primary = by_text(root, 'Primary')
p_mods = primary['modifiers']
assert any('glass' in m and m['glass'].get('interactive') is True for m in p_mods), p_mods
assert any('glassEffectID' in m and m['glassEffectID']['id'] == 'primary' for m in p_mods), p_mods
assert {'glassEffectTransition': 'matchedGeometry'} in p_mods, p_mods

compact = by_text(root, 'Compact')
assert {'glassEffectTransition': 'identity'} in compact['modifiers'], compact['modifiers']

pilla = by_text(root, 'Pill A')
assert any(m.get('glass', {}).get('shape') == {'shape': 'ellipse'} for m in pilla['modifiers']), pilla['modifiers']
assert any(m.get('glassEffectUnion', {}).get('id') == 'u1' for m in pilla['modifiers']), pilla['modifiers']

gated = by_text(root, 'Gated')
assert any(m.get('glass', {}).get('variant') == 'regular' for m in gated['modifiers'])
assert not any('glassEffectID' in m or 'glassEffectUnion' in m for m in gated['modifiers'])

hstack = next(n for n in walk(root) if n.get('kind') == 'hstack')
assert any(m.get('glassContainer', {}).get('spacing') == 18.0 for m in hstack.get('modifiers', [])), hstack

btn = by_kind(root, 'button')
send(type='action', id=btn['action'], version=version)
root2, _ = tree()

extra = by_text(root2, 'Extra')
assert {'glassEffectTransition': 'materialize'} in extra['modifiers'], extra['modifiers']
gated2 = by_text(root2, 'Gated')
assert any(m.get('glass', {}).get('variant') == 'identity' for m in gated2['modifiers']), gated2['modifiers']

send(type='shutdown')
assert p.wait(timeout=5) == 0
print('glass_test: container, ID, union, transition, ellipse, enabled, interactive ok')
