"""Drive real Swift tasks, Combine and user activities over the guest wire."""

import json
import queue
import subprocess
import sys
import threading


def walk(node):
    yield node
    for child in node.get("children", []) + [r for s in node.get("sections", []) for r in s["rows"]]:
        yield from walk(child)
    for name in ("label", "child"):
        if name in node:
            yield from walk(node[name])


def run(exe):
    p = subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)
    messages = queue.Queue()

    def read():
        for line in p.stdout:
            messages.put(json.loads(line))
        messages.put(None)

    reader = threading.Thread(target=read, daemon=True)
    reader.start()
    tree = None
    advertisements = []
    while_waiting = []

    def send(**message):
        p.stdin.write(json.dumps(message) + "\n")
        p.stdin.flush()

    def events():
        text = next(n["text"] for n in walk(tree["root"]) if n.get("text", "").startswith("Events: "))
        return text.removeprefix("Events: ").split("|")

    def wait(predicate):
        nonlocal tree
        while not predicate():
            try:
                message = messages.get(timeout=5)
            except queue.Empty as error:
                raise AssertionError((events() if tree else None, while_waiting)) from error
            assert message is not None and message["type"] != "error", (message, while_waiting)
            while_waiting.append(message)
            if message["type"] == "tree":
                tree = message
                seeds = [e for e in events() if e.startswith("erased:initial:")]
                assert len(seeds) <= 1, f"publisher replayed during reevaluation: {seeds}"
            if message["type"] == "event" and message["name"] == "user_activity.changed":
                advertisements.append(message["detail"])
        while_waiting.clear()

    def refresh():
        node = next(n for n in walk(tree["root"]) if n["kind"] == "list")
        return next(m["scrollRefresh"] for m in node["modifiers"] if "scrollRefresh" in m)

    def action(id):
        send(type="action", id=id, version=tree["version"])

    def click(label):
        action(next(n["action"] for n in walk(tree["root"]) if n["kind"] == "button" and n["label"].get("text") == label))

    def change_id(value, previous):
        click("Change ID")
        expected = {f"start:{value}:low", f"executor:{value}", f"cancel:{previous}"}
        wait(lambda: expected <= set(events()))

    try:
        wait(lambda: tree is not None and {"start:nil:low", "plain", "just:start", "executor", "executor:nil", "appeared", "erased:initial:0"} <= set(events())
             and advertisements)
        assert "pair:nil:nil" in events() and events().count("plain") == 1, events()
        assert "legacy:nil" not in events(), events()
        labels = {n.get("text") for n in walk(tree["root"])}
        assert {"Outside: false", "Inside: true"} <= labels, labels
        assert advertisements == [{
            "id": advertisements[0]["id"], "activityType": "org.onesim.visible", "active": True,
            "attributes": advertisements[0]["attributes"],
        }], advertisements
        assert advertisements[0]["attributes"]["targetContentIdentifier"] == "entry/مرحبا", advertisements

        click("Increment")
        wait(lambda: "counter:1" in events())
        click("Send first")
        wait(lambda: {"receive:nil:1", "counter:2", "erased:first-update:1"} <= set(events()))
        click("Replace publisher")
        wait(lambda: "erased:replacement:2" in events())
        click("Send first")
        wait(lambda: "counter:3" in events())
        assert sum(e.startswith("erased:first-update:") for e in events()) == 1, events()
        click("Send second")
        wait(lambda: {"receive:مرحبا:3", "erased:live:3"} <= set(events()))
        assert sum(e.startswith("receive:") for e in events()) == 2, events()
        click("Send second")
        wait(lambda: events().count("erased:live:3") == 2)
        assert events().count("erased:replacement:2") == 1, events()

        lo, hi = -(2**63), 2**63 - 1
        change_id(lo, "nil")
        change_id(hi, lo)
        wait(lambda: any(a.get("attributes", {}).get("title") == str(hi) for a in advertisements))
        assert {f"pair:nil:{lo}", f"pair:{lo}:{hi}", f"legacy:{lo}", f"legacy:{hi}"} <= set(events()), events()
        assert events().count("plain") == events().count("just:start") == 1, events()
        assert events().count("executor") == 1, events()

        send(type="continue_user_activity", activityType="org.onesim.visible",
             attributes={"title": "Resume", "userInfo": {"greeting": "안녕"}})
        wait(lambda: "continued:Resume:안녕" in events() and "second-handler" in events())
        version = tree["version"]
        send(type="continue_user_activity", activityType="org.onesim.unmatched", attributes={"title": "Skip"})
        wait(lambda: tree["version"] > version)
        assert events().count("second-handler") == 1, events()

        click("Refresh from environment")
        wait(lambda: events().count("refresh-start") == 1)
        assert not refresh()["refreshing"], refresh()
        wait(lambda: events().count("refresh-end") == 1)
        action(refresh()["action"])
        wait(lambda: refresh()["refreshing"] and events().count("refresh-start") == 2)
        action(refresh()["action"])
        wait(lambda: not refresh()["refreshing"] and events().count("refresh-end") == 2)
        assert events().count("refresh-start") == 2, events()

        action(refresh()["action"])
        wait(lambda: refresh()["refreshing"] and events().count("refresh-start") == 3)
        click("Hide or show")
        wait(lambda: "refresh-cancel" in events() and f"cancel:{hi}" in events()
             and any(not a["active"] and a["activityType"] == "org.onesim.visible" for a in advertisements))
        click("Increment")
        version = tree["version"]
        wait(lambda: tree["version"] > version)
        send(type="continue_user_activity", activityType="org.onesim.visible", attributes={"title": "Hidden"})
        version = tree["version"]
        wait(lambda: tree["version"] > version)
        assert events().count("second-handler") == 1, events()
        click("Hide or show")
        wait(lambda: events().count("plain") == 2 and events().count(f"start:{hi}:low") == 2
             and "erased:live:4" in events())
        assert events().count("appeared") == 2, events()
        assert f"pair:{hi}:{hi}" in events(), events()
        assert "counter:4" not in events(), events()

        send(type="shutdown")
        assert p.wait(timeout=5) == 0
    finally:
        if p.poll() is None:
            p.kill()
            p.wait()


run(sys.argv[1])
print("SwiftUI async lifecycle wire tests passed")
