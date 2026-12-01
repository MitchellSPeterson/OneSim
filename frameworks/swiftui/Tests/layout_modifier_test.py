"""Layout, safe-area and hit-testing modifiers and coordinate spaces over the guest wire (protocol section AA)."""
import json
import subprocess
import sys

p = subprocess.Popen([sys.argv[1]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)


def send(**m):
    p.stdin.write(json.dumps(m) + '\n')
    p.stdin.flush()


def tree():
    while True:
        msg = json.loads(p.stdout.readline())
        if msg['type'] == 'tree':
            return msg['root']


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


def mods(root, text):
    return by_text(root, text).get('modifiers', [])


def txt(root, prefix):
    return next(n['text'] for n in walk(root) if n.get('kind') == 'text' and n['text'].startswith(prefix))


try:
    root = tree()
    # Every overload's wire form.
    assert mods(root, 'fixed') == [{'fixedSize': {'horizontal': True, 'vertical': True}}]
    assert mods(root, 'fixed-v') == [{'fixedSize': {'horizontal': False, 'vertical': True}}]
    assert mods(root, 'hidden') == [{'hidden': None}]
    assert mods(root, 'z') == [{'zIndex': 2.5}]
    assert mods(root, 'pos') == [{'position': {'x': 3, 'y': 4}}]
    assert mods(root, 'pos-point') == [{'position': {'x': 5, 'y': 6}}]
    assert mods(root, 'pos-default') == [{'position': {'x': 0, 'y': 0}}]
    # SafeAreaRegions bits (container 1, keyboard 2) and Edge.Set bits (top 1, leading 2, bottom 4, trailing 8).
    assert mods(root, 'ignore') == [{'ignoresSafeArea': {'regions': 3, 'edges': 15}}]
    assert mods(root, 'ignore-kb') == [{'ignoresSafeArea': {'regions': 2, 'edges': 4}}]
    assert mods(root, 'ignore-none') == [{'ignoresSafeArea': {'regions': 0, 'edges': 0}}]
    assert mods(root, 'edges') == [{'ignoresSafeArea': {'regions': 1, 'edges': 10}}]
    [inset] = mods(root, 'inset')
    assert inset['safeAreaInset']['edge'] == 'top' and inset['safeAreaInset']['alignment'] == 'leading'
    assert inset['safeAreaInset']['spacing'] == 3 and inset['safeAreaInset']['view']['text'] == 'inset-top'
    side, bottom, bottom2 = [m['safeAreaInset'] for m in mods(root, 'insets')]
    assert (side['edge'], side['alignment'], 'spacing' in side) == ('trailing', 'bottom', False), side
    assert (bottom['edge'], bottom['alignment']) == ('bottom', 'center'), bottom
    assert bottom2['spacing'] == -4
    # Each inset view has its own path.
    assert len({side['view']['id'], bottom['view']['id'], bottom2['view']['id']}) == 3
    assert mods(root, 'pad') == [{'safeAreaPadding': {'top': 1, 'leading': 2, 'bottom': 3, 'trailing': 4}}]
    assert mods(root, 'pad-h') == [{'safeAreaPadding': {'top': 0, 'leading': 16, 'bottom': 0, 'trailing': 16}}]
    assert mods(root, 'pad-len') == [{'safeAreaPadding': {'top': 7, 'leading': 7, 'bottom': 7, 'trailing': 7}}]
    assert mods(root, 'pad-edges') == [{'safeAreaPadding': {'top': 0, 'leading': 0, 'bottom': 9, 'trailing': 0}}]
    [shape] = mods(root, 'shape')
    assert shape['contentShape']['view']['shape'] == 'circle' and 'eoFill' not in shape['contentShape']
    [kind] = mods(root, 'shape-kind')
    assert kind['contentShape']['interaction'] is False and kind['contentShape']['eoFill'] is True
    both = mods(root, 'shape-both')
    assert [m['contentShape'].get('interaction', True) for m in both] == [True, True]
    assert both[0]['contentShape']['view']['id'] != both[1]['contentShape']['view']['id']
    assert mods(root, 'nohit') == [{'allowsHitTesting': False}]
    assert mods(root, 'hit') == [{'allowsHitTesting': True}]
    # A border is a stroked rectangle inset by half its width.
    [border] = mods(root, 'border')
    stroke = border['overlay']['view']['stroke']
    assert border['overlay']['view']['shape'] == 'rectangle' and stroke['lineWidth'] == 2 and stroke['inset'] == 1
    assert mods(root, 'border-default')[0]['overlay']['view']['stroke']['lineWidth'] == 1
    assert mods(root, 'ratio') == [{'aspectRatio': {'ratio': 2, 'contentMode': 'fit'}}]
    assert mods(root, 'ratio-size') == [{'aspectRatio': {'ratio': 3, 'contentMode': 'fill'}}]
    assert mods(root, 'ratio-zero') == [{'aspectRatio': {'contentMode': 'fit'}}], 'a zero height has no ratio'
    assert mods(root, 'ratio-nil') == [{'aspectRatio': {'contentMode': 'fill'}}]
    assert mods(root, 'fit') == [{'aspectRatio': {'contentMode': 'fit'}}]
    image = next(n for n in walk(root) if n['kind'] == 'image')
    assert image['contentMode'] == 'fill' and 'modifiers' not in image, 'a resizable image keeps its own ratio'

    # Named coordinate spaces: the box declares "box" (and the legacy name 7); the scroll view its own space.
    box = next(n for n in walk(root) if {'coordinateSpace': 'box'} in n.get('modifiers', []))
    assert {'coordinateSpace': '7'} in box['modifiers']
    scroll = next(n for n in walk(root) if n['kind'] == 'scroll')
    assert scroll['modifiers'] == [{'coordinateSpace': '#scroll:vertical'}], 'a scrollView lookup asks for its frame'
    readers = [n for n in walk(root) if n['kind'] == 'geometry']
    named, scrolled = readers
    # Before the host reports the spaces, named spaces fall back to the screen.
    assert txt(root, 'named ').startswith('named 0,0 proto 0 bounds nil missing 0 true'), txt(root, 'named ')

    def geo(x, y, w=100, h=50):
        return {'x': x, 'y': y, 'width': w, 'height': h}
    send(type='geometry', frames={
        named['id']: geo(50, 100),
        box['id'] + '#space:box': geo(10, 20, 300, 400),
        box['id'] + '#space:7': geo(4, 8, 300, 400),
        scrolled['id']: geo(0, 530),
        scroll['id'] + '#space:#scroll:vertical': geo(0, 500, 400, 300),
    })
    root = tree()
    assert txt(root, 'named ') == 'named 40,80 proto 80 bounds -40,-80,300 missing 50 true local 0 0 global 50 50 legacy 92', txt(root, 'named ')
    # The scroll space is the nearest scroll view; an axis without one falls back to the screen.
    assert txt(root, 'scroll ') == 'scroll 30 v 30 h 530', txt(root, 'scroll ')

    # Gestures: locations in the named space (both the CoordinateSpace and the protocol overloads), and global.
    def touch(text, at, frame=(100, 200, 80, 20)):
        key = next(m['gesture']['key'] for m in mods(root, text) if 'gesture' in m)
        for phase, t in (('start', 0), ('end', 50)):
            send(type='gesture', phase=phase, time=t + touch.clock, points=[list(at)], targets=[{'key': key, 'frame': list(frame)}])
            r = tree()
        touch.clock += 1000
        return r
    touch.clock = 0
    root = touch('tap none', (30, 45))
    assert txt(root, 'tap ') == 'tap 20,25', txt(root, 'tap ')
    root = touch('drag none', (110, 220))
    assert txt(root, 'drag ') == 'drag 100,200', txt(root, 'drag ')
    root = touch('global none', (110, 220))
    assert txt(root, 'global ') == 'global 110,220', txt(root, 'global ')
    print('layout modifiers: wire forms, named and scroll coordinate spaces, gesture spaces ok')
finally:
    p.kill()
    p.wait()
