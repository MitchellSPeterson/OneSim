"""List row and section traits over the guest wire (ListRowLab.swift, protocol section T)."""
import json
import subprocess
import sys

p = subprocess.Popen([sys.argv[1]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)


def send(**m):
    p.stdin.write(json.dumps(m) + "\n")
    p.stdin.flush()


version = 0


def recv():
    global version
    while True:
        msg = json.loads(p.stdout.readline())
        if msg["type"] == "tree":
            version = msg["version"]
            return msg["root"]


def walk(n):
    yield n
    subs = list(n.get("children", []))
    for k in ("label", "child", "content"):
        if isinstance(n.get(k), dict):
            subs.append(n[k])
    for sec in n.get("sections", []):
        subs += sec["rows"]
        if "headerView" in sec:
            subs.append(sec["headerView"])
    for c in subs:
        yield from walk(c)


def texts(n): return [m["text"] for m in walk(n) if m.get("kind") == "text"]
def the_list(t): return next(m for m in walk(t) if m.get("kind") == "list")
def sections(t): return the_list(t)["sections"]
def section(t, header): return next(s for s in sections(t) if s.get("header") == header)
def lrow(n): return next((m["listRow"] for m in n.get("modifiers", []) if "listRow" in m), {})
def row(t, text): return next(r for s in sections(t) for r in s["rows"] if text in texts(r))
def button(t, label): return next(m for m in walk(t) if m.get("kind") == "button" and label in texts(m))


def act(action):
    send(type="action", id=action, version=version)
    return recv()


try:
    assert json.loads(p.stdout.readline())["type"] == "hello"
    recv()
    send(type="environment", appearance="light", viewport={"width": 402, "height": 874})
    t = recv()
    every = [m.get("_listTrait") for n in walk(t) for m in n.get("modifiers", [])]
    assert not any(every), "traits never leak onto the wire as modifiers"

    # List-wide environment: row spacing and a non-default minimum row height; reads see the override inside the list
    # and the default (52) outside it.
    assert the_list(t)["modifiers"] == [{"listLayout": {"rowSpacing": 4.0, "minRowHeight": 30.0}}], the_list(t).get("modifiers")
    assert "minh 30 inc" in texts(t) and "outer 52" in texts(t), texts(t)

    # Row traits: values, the innermost modifier wins (as on iOS), per-edge merges and resets.
    bg = lrow(row(t, "bg"))["background"]
    assert bg["kind"] == "color" and bg["id"].endswith("#rowbg"), bg
    assert lrow(row(t, "bg-reset"))["background"]["color"]["r"] > 0.9, "an outer nil does not reset an inner color"
    assert "background" not in lrow(row(t, "nil-inner")), "an inner nil wins over an outer color"
    assert lrow(row(t, "inner-wins"))["insets"] == {"top": 1.0, "leading": 2.0, "bottom": 3.0, "trailing": 4.0}
    assert lrow(row(t, "edges"))["insets"] == {"top": 5.0, "bottom": 5.0}, lrow(row(t, "edges"))
    assert lrow(row(t, "edges-fill"))["insets"] == {"top": 5.0, "leading": 6.0}, lrow(row(t, "edges-fill"))
    assert lrow(row(t, "insets-nil"))["insets"] == {"top": 7.0, "leading": 7.0, "bottom": 7.0, "trailing": 7.0}
    assert lrow(row(t, "insets-zero"))["insets"] == {"top": 0.0, "leading": 0.0, "bottom": 0.0, "trailing": 0.0}
    assert lrow(row(t, "sep"))["separator"] == {"top": "visible", "bottom": "hidden"}
    assert lrow(row(t, "sep-auto"))["separator"] == {"top": "hidden", "bottom": "hidden"}
    assert "separator" not in lrow(row(t, "auto-inner")), "an inner .automatic wins over an outer .hidden"
    tint = lrow(row(t, "tint"))["separatorTint"]
    assert sorted(tint) == ["bottom", "top"] and tint["top"]["r"] > 0.9 and tint["bottom"]["b"] > 0.9, tint
    assert all(lrow(row(t, g))["background"]["kind"] == "color" for g in ("g1", "g2")), "a Group's trait reaches each row"
    assert lrow(row(t, "deep"))["insets"]["leading"] == 0.0, "a trait survives an outer modifier"
    inner = row(t, "inner")
    assert inner["kind"] == "hstack" and not lrow(inner), "a trait inside a row's content is not the row's"

    # Section traits: a row's listSectionSeparator lands on its section; spacing, prominence and tints from the section.
    traits = section(t, "Traits")
    assert traits["separator"] == {"top": "hidden"} and "spacing" not in traits and "prominence" not in traits, traits
    spacing = section(t, "Spacing")
    assert spacing["spacing"] == "compact" and spacing["prominence"] == "increased" and spacing["separator"] == {"bottom": "visible"}, spacing
    assert lrow(spacing["rows"][0])["separatorTint"]["top"] == lrow(spacing["rows"][0])["separatorTint"]["bottom"], "Section tint reaches its rows"
    assert section(t, "Custom")["spacing"] == 12.5 and section(t, "Default")["spacing"] == "default"

    # sectionActions: action rows after the section's content; none while the section is collapsed.
    fold = next(s for s in sections(t) if "expanded" in s)
    assert [texts(r) for r in fold["rows"]] == [["x"], ["Act"]], fold["rows"]
    assert [texts(r) for r in section(t, "Many actions")["rows"]] == [["y"], ["Act2"], ["t2"]]
    t = act(button(t, "Act")["action"])
    assert "log act " in texts(t)
    t = act(button(t, "fold")["action"])
    assert next(s for s in sections(t) if "expanded" in s)["rows"] == []
    t = act(button(t, "fold")["action"])

    # deleteDisabled: no swipe-to-delete for Ben (an outer `.deleteDisabled(false)` on the ForEach wins elsewhere).
    edit = section(t, "Edit")
    assert lrow(row(t, "Anna"))["swipe"]["trailing"], "Anna can be swiped to delete"
    assert "swipe" not in lrow(row(t, "Ben")) and "gesture" not in lrow(row(t, "Ben")), lrow(row(t, "Ben"))
    # Edit mode: Ben has no delete control (and is not indented), Chloe has no reorder handle.
    t = act(button(t, "Edit")["action"])
    rows = section(t, "Edit")["rows"]
    minus = {texts(r)[0]: any(m.get("id", "").endswith("#minus") for m in walk(r)) for r in rows}
    reorder = {texts(r)[0]: "reorder" in lrow(r) for r in rows}
    handle = {texts(r)[0]: any(m.get("id", "").endswith("#handle") for m in walk(r)) for r in rows}
    assert minus == {"Anna": True, "Ben": False, "Chloe": True, "Dev": True}, minus
    assert reorder == {"Anna": True, "Ben": True, "Chloe": False, "Dev": True}, reorder
    assert handle == reorder, handle
    # Chloe's delete control still deletes Chloe.
    chloe = next(r for r in rows if texts(r)[0] == "Chloe")
    t = act(next(m for m in walk(chloe) if m.get("id", "").endswith("#minus"))["action"])
    sw = lrow(row(t, "Chloe"))["swipe"]
    t = act(sw["trailing"][0]["action"])
    assert [texts(r)[0] for r in section(t, "Edit")["rows"]] == ["Anna", "Ben", "Dev"] and "log act del " in texts(t), texts(t)
finally:
    p.kill()
    p.wait()
print("list rows: row and section traits, spacing, prominence, section actions, delete / move opt-outs ok")
