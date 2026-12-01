"""Drive the UIKit bridge against normal guest actions and gesture messages."""
import json
import os
import subprocess
import sys
import tempfile

with tempfile.TemporaryFile() as log, subprocess.Popen(
    [sys.argv[1]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, text=True
) as guest:
    def events():
        return os.pread(log.fileno(), os.fstat(log.fileno()).st_size, 0).decode().splitlines()

    def receive_tree():
        for line in guest.stdout:
            message = json.loads(line)
            if message["type"] == "tree":
                return message
        raise AssertionError(f"Guest exited before submitting a tree: {events()}")

    def send(message):
        guest.stdin.write(json.dumps(message) + "\n")
        guest.stdin.flush()
        return receive_tree()

    def walk(value):
        if isinstance(value, dict):
            yield value
            for child in value.values():
                yield from walk(child)
        elif isinstance(value, list):
            for child in value:
                yield from walk(child)

    def click(tree, label):
        button = next(n for n in walk(tree) if n.get("kind") == "button" and n["label"]["text"] == label)
        return send({"type": "action", "id": button["action"], "version": tree["version"]})

    def node(tree, label):
        return next(n for n in walk(tree) if n.get("text") == label)

    def sizes(tree):
        return [(m["frame"]["width"], m["frame"]["height"])
                for n in walk(tree) if n.get("kind") == "color"
                for m in n.get("modifiers", []) if "width" in m.get("frame", {})]

    def tap(tree, time, phase="end"):
        key = next(m["gesture"]["key"] for m in node(tree, "No tap")["modifiers"] if "gesture" in m)
        target = {"key": key, "frame": [100, 200, 120, 100]}
        def touch(event, at):
            return send({"type": "gesture", "phase": event, "time": at, "points": [[130, 215]], "targets": [target]})
        touch("start", time)
        return touch(phase, time + 50)

    try:
        t = receive_tree()
        assert sizes(t) == [(31, 23), (31, 23), (40, 20)], sizes(t)
        assert node(t, "Hosted 0 👋")
        config = node(t, "Configured 0")
        assert {"padding": {"top": -1, "leading": 13, "bottom": 0, "trailing": 7}} in config["modifiers"]
        assert any(m.get("frame", {}).get("minWidth") == 42 and m["frame"].get("minHeight") == 29
                   for m in config["modifiers"])
        background = next(m["background"] for m in config["modifiers"] if "background" in m)
        assert background["kind"] == "shape" and background["shape"] == "rectangle", background
        node(tap(t, 0, "cancel"), "No tap")
        node(tap(t, 100), "No tap")
        t = tap(t, 200)
        node(t, "Tap 30,15 at -1,-2")

        t = click(t, "Advance")
        assert sizes(t) == [(0, 1_000_000), (0, 1_000_000), (40, 20)]
        assert node(t, "Hosted 1 👋")
        assert node(t, "Configured 1")
        assert "update A 1 17" in events() and "update B 1 17" in events()
        assert not any("gesture" in m for m in node(t, "Tap 30,15 at -1,-2").get("modifiers", []))

        t = click(t, "Advance")
        assert sizes(t) == [(31, 25), (31, 25), (40, 20)]
        assert not any("gesture" in m for m in node(t, "Tap 30,15 at -1,-2").get("modifiers", []))
        assert events().count("make A") == events().count("make B") == 1
        assert events().count("load controller") == events().count("tap recognizer") == 1

        t = click(t, "Toggle")
        assert sizes(t) == []
        for event in ("remove A 25", "remove B 25", "remove controller"):
            assert events().count(event) == 1, events()
        t = click(t, "Toggle")
        assert sizes(t) == [(31, 25), (31, 25), (40, 20)]
        assert events().count("make A") == events().count("load controller") == events().count("tap coordinator") == 2
        guest.stdin.close()
        assert guest.wait(timeout=10) == 0
        for event in ("remove A 25", "remove B 25", "remove controller"):
            assert events().count(event) == 2, events()
    finally:
        if guest.poll() is None:
            guest.kill()
