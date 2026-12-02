"""Control and text styling over the guest wire (issue #146): sensory feedback events, help, text selection,
preferred color scheme, label styles, environment values and the modifiers they put on nodes."""
import json
import subprocess
import sys

p = subprocess.Popen([sys.argv[1]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)
events, pasteboard = [], []

def walk(value):
    if isinstance(value, dict):
        yield value
        for child in value.values():
            yield from walk(child)
    elif isinstance(value, list):
        for child in value:
            yield from walk(child)

def send(**message):
    p.stdin.write(json.dumps(message) + '\n')
    p.stdin.flush()

def tree():
    while True:
        line = p.stdout.readline()
        assert line, 'guest exited before submitting a tree'
        message = json.loads(line)
        if message['type'] == 'tree':
            return message
        if message['type'] == 'event':
            events.append(message)
        if message['type'] == 'pasteboard':
            pasteboard.append(message['items'])

def texts(t): return [n['text'] for n in walk(t['root']) if 'text' in n]
def node(t, text): return next(n for n in walk(t['root']) if n.get('text') == text or n.get('label', {}).get('text') == text)
def probe(t, name): return next(x for x in texts(t) if x.startswith(name + ':'))
def mods(n): return n.get('modifiers', [])

def click(t, label):
    send(type='action', id=node(t, label)['action'], version=t['version'])
    return tree()

def canon(d): return json.dumps(d, sort_keys=True)

def feedback():
    found = [e['detail']['args'][0] for e in events if e['name'] == 'module.called' and e['detail']['module'] == 'SensoryFeedback']
    events.clear()
    return sorted(found, key=canon)

try:
    t = tree()
    # Sensory feedback: nothing at launch; each overload fires on a trigger change as its condition allows.
    assert feedback() == []
    t = click(t, 'Bump')   # 0 -> 1
    assert feedback() == sorted([{'type': 'success'}, {'type': 'selection'}], key=canon)
    t = click(t, 'Bump')   # 1 -> 2: the condition passes (even)
    assert feedback() == sorted([{'type': 'success'}, {'type': 'impact', 'weight': 'heavy', 'intensity': 0.5}], key=canon)
    t = click(t, 'Bump')   # 2 -> 3: the (old, new) closure returns soft impact
    assert feedback() == sorted([{'type': 'success'}, {'type': 'impact', 'flexibility': 'soft', 'intensity': 1.0}], key=canon)
    t = click(t, 'Prefer dark')   # the trigger did not change: no feedback
    assert feedback() == []

    # .help is the accessibility hint.
    assert {'accessibility': {'hint': 'Shows help'}} in mods(node(t, 'Help target'))

    # .textSelection(.enabled): a long press offers Copy, which puts the text on the pasteboard.
    copy_me = node(t, 'Copy me')
    keys = [m['gesture']['key'] for m in mods(copy_me) if 'gesture' in m]
    assert keys, copy_me
    assert not any('gesture' in m for m in mods(node(t, 'Fixed text')))
    for time, phase in ((0, 'start'), (600, 'move'), (650, 'end')):
        send(type='gesture', phase=phase, time=time, points=[[10, 10]], targets=[{'key': k, 'frame': [0, 0, 100, 40]} for k in keys])
        t = tree()
    menu = next(l for l in t['root'].get('layers', []) if l['kind'] == 'contextMenu')
    assert [i['text'] for i in menu['items']] == ['Copy'], menu
    send(type='action', id=menu['items'][0]['action'], version=t['version'])
    t = tree()
    assert pasteboard[-1] == ['Copy me'], pasteboard

    # .preferredColorScheme: the views read it and the root carries it to the host; nil clears it.
    root_scheme = lambda t: [m['preferredColorScheme'] for m in mods(t['root']) if 'preferredColorScheme' in m]
    assert probe(t, 'scheme').startswith('scheme:dark:'), probe(t, 'scheme')   # "Prefer dark" was tapped above
    assert root_scheme(t) == ['dark'], mods(t['root'])
    t = click(t, 'Prefer dark')
    assert probe(t, 'scheme').startswith('scheme:light:') and root_scheme(t) == []
    send(type='environment', appearance='dark', viewport={'width': 402, 'height': 874})
    t = tree()
    assert probe(t, 'scheme').startswith('scheme:dark:') and root_scheme(t) == []
    t = click(t, 'Prefer light')
    assert probe(t, 'scheme').startswith('scheme:light:') and root_scheme(t) == ['light']
    t = click(t, 'Prefer light')
    assert probe(t, 'scheme').startswith('scheme:dark:') and root_scheme(t) == []

    # Environment values set by the modifiers, and their overrides.
    assert probe(t, 'env') == 'env:dark:large:hidden:hidden:2:true:true', probe(t, 'env')
    assert probe(t, 'override') == 'override:dark:mini:automatic:automatic:0:false:false', probe(t, 'override')
    env = node(t, probe(t, 'env'))
    assert {'controlSize': 'large'} in mods(env) and {'menuIndicator': 'hidden'} in mods(env)
    # Nested symbol variants add up: the innermost modifier carries the union.
    assert [m['symbolVariant'] for m in mods(env) if 'symbolVariant' in m] == [['circle', 'fill'], ['fill']]
    assert {'symbolVariant': []} in mods(node(t, probe(t, 'override')))

    # Label styles: a custom style's body replaces the label; built-in ones are modifiers.
    hs = next(n for n in walk(t['root']) if n.get('kind') == 'hstack' and 'badge' in [c.get('text') for c in n['children']])
    assert {'labelStyle': 'titleOnly'} in mods(hs['children'][2]) and hs['children'][2]['kind'] == 'label'
    icon = next(n for n in walk(t['root']) if n.get('kind') == 'label' and n['title'].get('text') == 'Icon')
    assert {'labelStyle': 'iconOnly'} in mods(icon)

    # labelsVisibility(.hidden) hides a toggle's label; the innermost visibility wins.
    toggles = [n for n in walk(t['root']) if n.get('kind') == 'toggle']
    assert [n['label']['kind'] for n in toggles] == ['empty', 'empty'], toggles

    # Redaction: placeholder on the container, unredacted child cleared, privacy only on sensitive views.
    red = next(n for n in walk(t['root']) if n.get('kind') == 'vstack' and 'Redacted' in [c.get('text') for c in n.get('children', [])])
    assert {'redacted': 'placeholder'} in mods(red)
    assert {'redacted': None} in mods(node(t, 'Kept')) and mods(node(t, 'Secret')) == []
    assert {'redacted': 'privacy'} in mods(node(t, 'Private')) and mods(node(t, 'Public')) == []

    # Symbol effects and border shapes.
    effects = {n['systemName']: next(m['symbolEffect'] for m in mods(n) if 'symbolEffect' in m)
               for n in walk(t['root']) if n.get('kind') == 'image' and any('symbolEffect' in m for m in mods(n))}
    assert effects['mic'] == {'effect': 'scale', 'direction': 'up', 'active': True}, effects
    assert effects['wifi'] == {'effect': 'variableColor', 'direction': 'iterative', 'active': False}, effects
    assert effects['bell'] == {'effect': 'bounce', 'direction': 'down', 'active': False}, effects
    rounded = node(t, 'Rounded')
    assert {'buttonBorderShape': {'shape': 'roundedRectangle', 'radius': 6}} in mods(rounded) and {'controlSize': 'small'} in mods(rounded)
finally:
    p.kill()
    p.wait()
