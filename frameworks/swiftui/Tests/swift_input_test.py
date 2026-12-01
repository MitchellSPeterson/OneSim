"""Exercise the SwiftUI hardware input guest and the optional end-to-end host path."""

import json
import subprocess
import sys


def walk(root):
    yield root
    for key in ('children', 'content', 'label'):
        value = root.get(key)
        if isinstance(value, dict):
            yield from walk(value)
        elif isinstance(value, list):
            for child in value:
                yield from walk(child)


def values(root):
    return {n['text'] for n in walk(root) if isinstance(n.get('text'), str)}


def send(process, message):
    process.stdin.write(json.dumps(message, ensure_ascii=False) + '\n')
    process.stdin.flush()


def receive(process):
    line = process.stdout.readline()
    assert line, f"process exited with {process.poll()}"
    return json.loads(line)


def guest(executable):
    with subprocess.Popen([executable], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as p:
        try:
            root = {}
            while not root:
                message = receive(p)
                if message['type'] == 'tree':
                    root = message['root']

            sequence = 0

            def dispatch(kind, handled=True, **fields):
                nonlocal root, sequence
                sequence += 1
                send(p, dict(type='swift_input', sequence=sequence, event=dict(kind=kind, **fields)))
                while True:
                    msg = receive(p)
                    if msg['type'] == 'tree':
                        root = msg['root']
                    if msg['type'] == 'swift_input_answer':
                        assert msg['sequence'] == sequence and msg['handled'] == handled, msg
                        return values(root)

            def hooks():
                return [modifier['swiftInput'] for node in walk(root) for modifier in node.get('modifiers', [])
                        if 'swiftInput' in modifier]

            def press(key, characters='', modifiers=0, phase='down', handled=True, text_focus=None):
                return dispatch('key', handled=handled, key=key, characters=characters, modifiers=modifiers,
                                phase=phase, targets=[t['id'] for t in reversed(hooks()) if t['keyboard']],
                                focusable=[t['id'] for t in hooks() if t['focus']], text_focus=text_focus)

            assert 'focused=A/0/object/observed' in values(root), values(root)
            assert len([t for t in hooks() if t['focus']]) == 2
            press('🧑🏾‍💻', '🧑🏾‍💻', 6)
            press('🧑🏾‍💻', 'ع', 0, 'repeat')
            assert 'keys=down:🧑🏾‍💻:6,repeat:ع:0,up::0' in press('🧑🏾‍💻', phase='up')
            press('multiple graphemes', handled=False)
            press('e', modifiers=16, handled=False)
            assert 'focused=A/changed/changed-object/observed' in press('E', modifiers=18)
            assert 'focused=-/-/-/-' in press('\t')
            press('🧑🏾‍💻', handled=False)
            assert 'focused=A/changed/changed-object/observed' in press('\t', modifiers=2)
            assert 'focused=Scene/-/-/-' in press('\x1b')
            assert len([t for t in hooks() if t['focus']]) == 1

            hover = [t['id'] for t in hooks() if t['hover']]
            assert len(hover) == 2
            targets = [dict(id=target, x=3, y=0) for target in hover]
            dispatch('hover', x=250, y=400, targets=targets)
            for target in targets:
                target['x'] = 7
            dispatch('hover', x=254, y=400, targets=targets)
            result = dispatch('hover', handled=False, x=-1, y=-1, targets=[])
            trace = next(t for t in result if t.startswith('hover='))
            for event in ('enter', 'exit', 'at-3', 'at-7', 'end'):
                assert trace.split('=', 1)[1].split(',').count(event) == 1, trace

            tap = next(t['id'] for t in hooks() if t['pencil_tap'])
            squeeze = next(t['id'] for t in hooks() if t['pencil_squeeze'])
            pose = dict(location=[12, 4], anchor=[0.2, 0.8], z_distance=0.6, altitude=0.4, azimuth=-1, roll=0)
            dispatch('pencil', target=tap, phase='double_tap', pose=pose)
            dispatch('pencil', target=squeeze, phase='active')
            dispatch('pencil', target=squeeze, phase='ended')
            assert 'pencil=tap-12,active,ended,failed' in dispatch('pencil', target=squeeze, phase='failed')
            dispatch('pencil', handled=False, target='gone', phase='double_tap')
        finally:
            p.terminate()


def host(executable, cli):
    with subprocess.Popen([cli, 'serve'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as p:
        try:
            sequence = 0

            def rpc(method, **params):
                nonlocal sequence
                sequence += 1
                send(p, dict(id=sequence, method=method, params=params))
                while True:
                    msg = receive(p)
                    if msg.get('id') == sequence:
                        assert 'error' not in msg, msg
                        return msg['result']

            rpc('hello', protocol_version=1)
            session = rpc('create_session', framework='swiftui', app_path=executable)['session_id']
            rpc('start_session', session_id=session)

            def inspect():
                return rpc('inspect_ui_tree', session_id=session)['root']

            def center(name):
                node = next(n for n in walk(inspect()) if name in (n.get('text'), n.get('label')))
                frame = node['frame']
                return dict(x=frame['x'] + frame['width'] / 2, y=frame['y'] + frame['height'] / 2)

            def pointer(kind, point):
                rpc('send_pointer_event', session_id=session, event=dict(kind=kind, **point))

            def press(key, **fields):
                rpc('send_keyboard_event', session_id=session, event=dict(kind='press', key=key, phase='down', **fields))

            assert 'focused=A/0/object/observed' in values(inspect())
            pointer('click', center('Focus B'))
            assert 'focused=-/-/-/-' in values(inspect())
            press('\t')
            assert 'focused=A/0/object/observed' in values(inspect())
            point = center('Hover and Pencil')
            pointer('hover', point)
            pointer('hover', dict(x=-1, y=-1))
            trace = next(t for t in values(inspect()) if t.startswith('hover='))
            for event in ('enter', 'exit', 'end'):
                assert trace.split('=', 1)[1].split(',').count(event) == 1, trace
            assert rpc('send_pencil_event', session_id=session, phase='double_tap', **point)['handled']
            assert 'pencil=tap--1' in values(inspect())
            assert not rpc('send_pencil_event', session_id=session, phase='active', x=-1, y=-1)['handled']

            pointer('click', center('Editable'))
            press('x', characters='x')
            press('y', characters='y')
            assert 'input=y' in values(inspect())
            assert 'keys=consumed,letter' in values(inspect())
        finally:
            p.terminate()


if __name__ == '__main__':
    guest(sys.argv[1])
    if len(sys.argv) > 2:
        host(*sys.argv[1:3])
