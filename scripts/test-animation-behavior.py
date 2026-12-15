#!/usr/bin/env python3
"""End-to-end deterministic animation & interactive behavior tests for real SwiftUI apps.

Builds examples/swiftui-{animation,gestures,showcase,tabs} against OneSim's SwiftUI module
and drives them over `onesim serve` (v1 JSON-lines with `tick`, `wait`, `send_drag_phase`,
`send_pointer_event`, `inspect_ui_tree`). No simulator required; runs in CI `check_swiftui`.
"""
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ONESIM = ROOT / "target/debug/onesim"


class OneSimClient:
    def __init__(self):
        self.proc = subprocess.Popen(
            [str(ONESIM), "serve"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        self.seq = 0
        self.call("hello", {"protocol_version": 1})

    def call(self, method, params=None):
        self.seq += 1
        req = {"id": self.seq, "method": method}
        if params is not None:
            req["params"] = params
        assert self.proc.stdin and self.proc.stdout
        self.proc.stdin.write(json.dumps(req) + "\n")
        self.proc.stdin.flush()
        line = self.proc.stdout.readline()
        if not line:
            err = self.proc.stderr.read() if self.proc.stderr else ""
            raise RuntimeError(f"onesim serve exited unexpectedly on {method}: {err}")
        resp = json.loads(line)
        if not resp.get("ok"):
            raise RuntimeError(f"{method} failed: {resp.get('error')}")
        return resp["result"]

    def close(self):
        try:
            self.call("shutdown")
        except Exception:
            pass
        self.proc.wait(timeout=5)


def walk(node):
    yield node
    for c in node.get("children", []):
        yield from walk(c)


def find_node(root, pred):
    for n in walk(root):
        if pred(n):
            return n
    return None


def find_all(root, pred):
    return [n for n in walk(root) if pred(n)]


def center(node):
    f = node["frame"]
    return f["x"] + f["width"] / 2.0, f["y"] + f["height"] / 2.0


def click_label(cli, sid, label, *, kind="click"):
    tree = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    n = find_node(tree, lambda x: x.get("label") == label or x.get("text") == label)
    assert n is not None, f"node with label/text {label!r} not found"
    x, y = center(n)
    return cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": kind, "x": x, "y": y}})


def start_app(cli, app_path):
    sid = cli.call("create_session", {"framework": "swiftui", "app_path": str(app_path), "prebuilt": True})["session_id"]
    cli.call("start_session", {"session_id": sid})
    return sid


def test_swiftui_animation(cli, app_path):
    print("  [1/7] swiftui-animation: matchedGeometryEffect, transition, contentTransition, interruption")
    sid = start_app(cli, app_path)

    # 1. matchedGeometryEffect: Alpha -> Beta slides smoothly across ticks, not single-frame snap.
    tree0 = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    alpha = find_node(tree0, lambda n: n.get("text") == "Alpha")
    beta = find_node(tree0, lambda n: n.get("text") == "Beta")
    gamma = find_node(tree0, lambda n: n.get("text") == "Gamma")
    assert alpha and beta and gamma
    # Find the blue capsule (shape behind Alpha).
    pill_before = find_node(tree0, lambda n: n.get("kind") == "shape" and abs(n["frame"]["x"] - alpha["frame"]["x"]) < 25 and abs(n["frame"]["y"] - alpha["frame"]["y"]) < 20)
    assert pill_before is not None, "initial matchedGeometryEffect pill not found"
    x_alpha = pill_before["frame"]["x"]

    click_label(cli, sid, "Beta")
    xs = []
    for _ in range(25):
        r = cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
        tree = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
        # Find pill(s) near the tab bar y
        pills = find_all(tree, lambda n: n.get("kind") == "shape" and abs(n["frame"]["y"] - pill_before["frame"]["y"]) < 10 and n["frame"]["height"] < 45)
        if pills:
            xs.append(pills[-1]["frame"]["x"])
        if not r["animating"]:
            break
    assert len(xs) >= 5, f"expected smooth multi-frame pill slide, got {len(xs)} frames"
    x_beta = xs[-1]
    assert x_beta > x_alpha + 40.0, f"pill should move right from Alpha ({x_alpha:.1f}) to Beta ({x_beta:.1f})"
    assert any(x_alpha + 10.0 < x < x_beta - 10.0 for x in xs), f"pill must pass through intermediate positions: {xs[:10]}"
    # Regression test (discovered via iOS 27.2 filmstrip diff): matchedGeometryEffect pill must stay
    # opaque mid-flight rather than dipping to 75% alpha from double-crossfade.
    click_label(cli, sid, "Alpha")
    cli.call("tick", {"session_id": sid, "dt_ms": 112.0})
    tree_mg = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    pills_mg = find_all(tree_mg, lambda n: n.get("kind") == "shape" and abs(n["frame"]["y"] - pill_before["frame"]["y"]) < 10 and n["frame"]["height"] < 45)
    assert pills_mg and pills_mg[-1].get("opacity", 1.0) >= 0.99, f"matchedGeometryEffect pill must stay opaque mid-flight: {pills_mg}"
    cli.call("wait", {"session_id": sid, "ms": 600.0})
    click_label(cli, sid, "Beta")
    cli.call("wait", {"session_id": sid, "ms": 600.0})

    # Interruption mid-flight: Beta -> Gamma, then at t=112ms redirect to Alpha without teleporting.
    click_label(cli, sid, "Gamma")
    cli.call("wait", {"session_id": sid, "ms": 112.0})
    click_label(cli, sid, "Alpha")
    cli.call("wait", {"session_id": sid, "ms": 700.0})
    tree_settled = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    pills_end = find_all(tree_settled, lambda n: n.get("kind") == "shape" and abs(n["frame"]["y"] - pill_before["frame"]["y"]) < 10 and n["frame"]["height"] < 45)
    assert pills_end and abs(pills_end[-1]["frame"]["x"] - x_alpha) < 1.5, f"interrupted pill must settle back at Alpha ({x_alpha:.1f}), got {pills_end}"

    # 2. Asymmetric .transition(.move(edge: .bottom).combined(with: .opacity)) on Toggle Card.
    click_label(cli, sid, "Toggle Card")
    cli.call("tick", {"session_id": sid, "dt_ms": 80.0})
    tree_mid = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    card_mid = find_node(tree_mid, lambda n: n.get("text") == "Animated Card")
    assert card_mid is not None, "Animated Card should exist mid-insertion"
    mid_y = card_mid["frame"]["y"]
    mid_op = card_mid.get("opacity", 1.0)
    assert mid_op < 0.95, f"insertion transition should fade in mid-flight, got opacity={mid_op}"

    cli.call("wait", {"session_id": sid, "ms": 400.0})
    tree_end = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    card_end = find_node(tree_end, lambda n: n.get("text") == "Animated Card")
    assert card_end is not None
    # Regression test (discovered via iOS 27.2 filmstrip diff): .move(edge: .bottom) shifts by the card's
    # own height (~56pt), not the full 874pt screen height.
    dy = mid_y - card_end["frame"]["y"]
    assert 15.0 < dy < 80.0, f"card should enter from ~1 card-height below (not full screen): mid_y={mid_y:.1f}, end_y={card_end['frame']['y']:.1f}, dy={dy:.1f}"
    assert card_end.get("opacity", 1.0) >= 0.99

    # Removal transition settles cleanly.
    click_label(cli, sid, "Toggle Card")
    cli.call("wait", {"session_id": sid, "ms": 400.0})
    tree_gone = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    assert find_node(tree_gone, lambda n: n.get("text") == "Animated Card") is None, "card should be gone after removal settles"

    # 3. .contentTransition(.numericText()) on Increment: incoming node rolls up from below & fades in,
    # while outgoing ghost stays hidden from UI tree inspection.
    click_label(cli, sid, "Increment")
    cli.call("tick", {"session_id": sid, "dt_ms": 60.0})
    tree_ct = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    cnt1_mid = find_node(tree_ct, lambda n: n.get("text") == "Count: 1")
    assert cnt1_mid is not None, "Count: 1 should exist mid-transition"
    assert cnt1_mid.get("opacity", 1.0) < 0.95, f"Count: 1 should fade in mid-transition, got opacity={cnt1_mid.get('opacity')}"
    cli.call("wait", {"session_id": sid, "ms": 400.0})
    tree_ct_end = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    cnt1_end = find_node(tree_ct_end, lambda n: n.get("text") == "Count: 1")
    assert cnt1_end is not None
    assert cnt1_mid["frame"]["y"] > cnt1_end["frame"]["y"] + 1.0, (
        f"numericText should roll up from below: mid_y={cnt1_mid['frame']['y']:.2f}, end_y={cnt1_end['frame']['y']:.2f}"
    )
    assert cnt1_end.get("opacity", 1.0) >= 0.99

    cli.call("stop_session", {"session_id": sid})


def test_swiftui_gestures(cli, app_path):
    print("  [2/7] swiftui-gestures: incremental drag (@GestureState live tracking) & double-tap")
    sid = start_app(cli, app_path)
    tree0 = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    drag_node = find_node(tree0, lambda n: n.get("text") == "Drag me")
    assert drag_node is not None
    x0, y0 = center(drag_node)

    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": x0, "y": y0, "time_ms": 0.0})
    for step in range(1, 6):
        dx = step * 20.0
        cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": x0 + dx, "y": y0, "time_ms": step * 16.0})
        tree = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
        moved = find_node(tree, lambda n: n.get("text") == "Drag me")
        assert moved is not None
        mx, _ = center(moved)
        assert abs(mx - (x0 + dx)) < 2.0, f"step {step}: Drag me should track finger live ({x0 + dx:.1f}), got {mx:.1f}"
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": x0 + 100.0, "y": y0, "time_ms": 96.0})
    tree_end = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    assert find_node(tree_end, lambda n: n.get("text") == "Offset 100, 0") is not None, "committed drag offset missing"

    # Deliver both taps on one gesture timeline, independent of time between RPCs.
    click_label(cli, sid, "Double-tap", kind="double_click")
    tree_dt = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    assert find_node(tree_dt, lambda n: n.get("text") == "Double taps: 1") is not None

    cli.call("stop_session", {"session_id": sid})


def test_swiftui_showcase(cli, app_path):
    print("  [3/7] swiftui-showcase: half-sheet drag snap-back vs dismiss, modal hit-testing, scroll momentum")
    sid = start_app(cli, app_path)

    # Navigate to Controls and open half sheet.
    click_label(cli, sid, "Controls")
    cli.call("wait", {"session_id": sid, "ms": 450.0})
    tree_ctrl = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    more_btn = find_node(tree_ctrl, lambda n: n.get("label") == "More" or n.get("text") == "More")
    assert more_btn is not None
    more_x, more_y = center(more_btn)

    click_label(cli, sid, "Show half sheet")
    cli.call("wait", {"session_id": sid, "ms": 450.0})
    tree_sh = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    open_another = find_node(tree_sh, lambda n: n.get("label") == "Open another" or n.get("text") == "Open another")
    assert open_another is not None, "half sheet should be presented"

    # Underlying More button is blocked while sheet is open.
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "click", "x": more_x, "y": more_y}})
    tree_still = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    assert find_node(tree_still, lambda n: n.get("text") == "Volume: 4") is None

    # Small drag down on sheet (40pt) -> snaps back, sheet stays open.
    grab_y = open_another["frame"]["y"] - 40.0
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 200.0, "y": grab_y, "time_ms": 0.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": grab_y + 40.0, "time_ms": 32.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 200.0, "y": grab_y + 40.0, "time_ms": 200.0})
    tree_snap = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    assert find_node(tree_snap, lambda n: n.get("label") == "Open another" or n.get("text") == "Open another") is not None, "small drag must snap back"

    # Large drag down (320pt) -> dismisses sheet.
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 200.0, "y": grab_y, "time_ms": 300.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": grab_y + 160.0, "time_ms": 332.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": grab_y + 320.0, "time_ms": 364.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 200.0, "y": grab_y + 320.0, "time_ms": 396.0})
    tree_dismissed = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    assert find_node(tree_dismissed, lambda n: n.get("label") == "Open another") is None, "large drag down must dismiss sheet"

    # Underlying More button is hittable again!
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "click", "x": more_x, "y": more_y}})
    tree_after = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    assert find_node(tree_after, lambda n: n.get("text") == "4") is not None, "underlying More button must work after sheet dismisses"

    # Navigate back and test Long list fling momentum.
    back = find_node(tree_after, lambda n: n.get("id", "").endswith("#back"))
    assert back is not None
    bx, by = center(back)
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "click", "x": bx, "y": by}})
    cli.call("wait", {"session_id": sid, "ms": 450.0})
    click_label(cli, sid, "Long list")
    cli.call("wait", {"session_id": sid, "ms": 450.0})
    tree_ll = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    row1 = find_node(tree_ll, lambda n: n.get("text") == "Row 1")
    assert row1 is not None
    y_start = row1["frame"]["y"]

    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 200.0, "y": 550.0, "time_ms": 500.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": 490.0, "time_ms": 516.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": 430.0, "time_ms": 532.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": 370.0, "time_ms": 548.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 200.0, "y": 370.0, "time_ms": 556.0})
    y_rel = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Row 1")["frame"]["y"]
    assert y_rel < y_start - 100.0, f"drag should scroll Long list: {y_start:.1f} -> {y_rel:.1f}"

    coasted = False
    for _ in range(120):
        r = cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
        y_now = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Row 1")["frame"]["y"]
        if y_now < y_rel - 10.0:
            coasted = True
        if not r["animating"]:
            break
    assert coasted, "Long list fling must coast with momentum after release"

    cli.call("stop_session", {"session_id": sid})


def test_swiftui_tabs(cli, app_path):
    print("  [4/7] swiftui-tabs: tab switching preserves state & rapid taps")
    sid = start_app(cli, app_path)
    # Tab items on iPhone 18 Pro: Home 115,822, Counter 201,822, Settings 287,822
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "click", "x": 201.0, "y": 822.0}})
    for _ in range(3):
        click_label(cli, sid, "Increment")
    tree_c = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    assert find_node(tree_c, lambda n: n.get("text") == "Count: 3") is not None

    # Switch to Home and back to Counter -> state must be preserved.
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "click", "x": 115.0, "y": 822.0}})
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "click", "x": 201.0, "y": 822.0}})
    tree_back = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    assert find_node(tree_back, lambda n: n.get("text") == "Count: 3") is not None, "tab state must survive tab switch"

    cli.call("stop_session", {"session_id": sid})


def find_puck(tree):
    return find_node(
        tree,
        lambda n: n.get("kind") == "shape"
        and abs(n["frame"]["width"] - 44.0) < 2.0
        and abs(n["frame"]["height"] - 44.0) < 2.0,
    )


def test_swiftui_motion_bench(cli, app_path):
    print("  [5/7] swiftui-motion-bench: bounce, mid-fling catch, sheet limits, nav swipe-back, spring retargeting")
    sid = start_app(cli, app_path)

    # 1. Scroll bounce & mid-fling catch & .scrollBounceBehavior(.basedOnSize)
    row0 = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Scroll Row 0")
    assert row0 is not None
    y0 = row0["frame"]["y"]

    # Overscroll drag down from top, then release and verify bounce recovery to y0.
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 200.0, "y": 450.0, "time_ms": 0.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": 650.0, "time_ms": 200.0})
    y_over = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Scroll Row 0")["frame"]["y"]
    assert y_over > y0 + 50.0, f"expected overscroll down from {y0:.1f}, got {y_over:.1f}"
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 200.0, "y": 650.0, "time_ms": 400.0})
    cli.call("wait", {"session_id": sid, "ms": 700.0})
    y_back = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Scroll Row 0")["frame"]["y"]
    assert abs(y_back - y0) < 1.5, f"overscroll bounce must recover to {y0:.1f}, got {y_back:.1f}"

    # Fast upward flick, let momentum coast, then catch mid-fling and drag opposite direction smoothly.
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 200.0, "y": 600.0, "time_ms": 1000.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": 500.0, "time_ms": 1016.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": 400.0, "time_ms": 1032.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 200.0, "y": 400.0, "time_ms": 1040.0})
    for _ in range(4):
        r = cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
    assert r["animating"], "scroll fling should still be coasting"
    y_coast = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Scroll Row 0")["frame"]["y"]
    assert y_coast < y0 - 150.0, f"expected upward fling to scroll row0 far up, got {y_coast:.1f}"

    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 200.0, "y": 500.0, "time_ms": 1200.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": 560.0, "time_ms": 1250.0})
    y_caught = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Scroll Row 0")["frame"]["y"]
    assert y_caught > y_coast + 40.0, f"mid-fling catch + drag down must move row0 down from {y_coast:.1f}, got {y_caught:.1f}"
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 200.0, "y": 560.0, "time_ms": 1450.0})
    cli.call("wait", {"session_id": sid, "ms": 300.0})

    # Short non-overflowing ScrollView (.scrollBounceBehavior(.basedOnSize)): does not bounce.
    click_label(cli, sid, "Short")
    short_node = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Short Non-Overflowing Content")
    assert short_node is not None
    ys0 = short_node["frame"]["y"]
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 200.0, "y": 450.0, "time_ms": 1800.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": 650.0, "time_ms": 1900.0})
    ys1 = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Short Non-Overflowing Content")["frame"]["y"]
    assert abs(ys1 - ys0) < 1.0, f"non-overflowing basedOnSize ScrollView must not bounce: {ys0:.1f} -> {ys1:.1f}"
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 200.0, "y": 650.0, "time_ms": 2000.0})

    # 2. Modals tab: detent expand, bounded .large upward stretch, dismiss, locked sheet resistance
    click_label(cli, sid, "Modals")
    click_label(cli, sid, "Medium + Large Sheet")
    cli.call("wait", {"session_id": sid, "ms": 500.0})
    sh_tree = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    sh_node = find_node(sh_tree, lambda n: n.get("kind") == "sheet")
    assert sh_node is not None and sh_node["frame"]["y"] > 350.0, f"expected initial medium detent, got {sh_node}"

    # Expand medium -> large
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 200.0, "y": 500.0, "time_ms": 2100.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": 200.0, "time_ms": 2200.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 200.0, "y": 200.0, "time_ms": 2350.0})
    cli.call("wait", {"session_id": sid, "ms": 500.0})
    sh_large = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("kind") == "sheet")
    assert sh_large is not None and abs(sh_large["frame"]["y"] - 62.0) < 2.0, f"expected .large top ~62pt, got {sh_large}"

    # Upward drag past .large (-180pt) stays tightly bounded clear of Dynamic Island / status bar.
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 200.0, "y": 240.0, "time_ms": 2900.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": 60.0, "time_ms": 3000.0})
    sh_up = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("kind") == "sheet")
    assert sh_up is not None and 46.0 <= sh_up["frame"]["y"] < 62.0, (
        f".large upward rubber-band top must stay in [46, 62) clear of status bar, got {sh_up['frame']['y']:.1f}"
    )
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 200.0, "y": 60.0, "time_ms": 3150.0})
    cli.call("wait", {"session_id": sid, "ms": 500.0})

    # Fast swipe down dismisses detent sheet.
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 200.0, "y": 180.0, "time_ms": 3700.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": 420.0, "time_ms": 3748.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 200.0, "y": 640.0, "time_ms": 3796.0})
    cli.call("wait", {"session_id": sid, "ms": 500.0})
    assert find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Detent Sheet") is None

    # Locked sheet resists downward swipe and remains presented.
    click_label(cli, sid, "Locked Sheet (No Dismiss)")
    cli.call("wait", {"session_id": sid, "ms": 500.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 200.0, "y": 520.0, "time_ms": 4400.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": 740.0, "time_ms": 4500.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 200.0, "y": 740.0, "time_ms": 4700.0})
    cli.call("wait", {"session_id": sid, "ms": 500.0})
    assert find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Locked Sheet") is not None
    click_label(cli, sid, "Close Sheet")
    cli.call("wait", {"session_id": sid, "ms": 500.0})

    # 3. Controls tab: NavigationStack push + interactive left-edge swipe-back (cancel vs fast flick commit)
    click_label(cli, sid, "Controls")
    click_label(cli, sid, "Push Detail Screen")
    cli.call("wait", {"session_id": sid, "ms": 500.0})
    pushed0 = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Pushed Screen")
    assert pushed0 is not None
    px0 = pushed0["frame"]["x"]

    # Slow <50% drag cancels and snaps back to Detail View.
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 4.0, "y": 400.0, "time_ms": 5300.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 100.0, "y": 400.0, "time_ms": 5600.0})
    pushed_mid = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Pushed Screen")
    assert pushed_mid is not None and pushed_mid["frame"]["x"] > px0 + 80.0
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 100.0, "y": 400.0, "time_ms": 5800.0})
    cli.call("wait", {"session_id": sid, "ms": 500.0})
    pushed_rest = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Pushed Screen")
    assert pushed_rest is not None and abs(pushed_rest["frame"]["x"] - px0) < 1.5, "slow <50% swipe-back must snap back"

    # Fast edge flick commits pop back to Controls Bench.
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 4.0, "y": 400.0, "time_ms": 6400.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 80.0, "y": 400.0, "time_ms": 6416.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 160.0, "y": 400.0, "time_ms": 6432.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 220.0, "y": 400.0, "time_ms": 6448.0})
    cli.call("wait", {"session_id": sid, "ms": 500.0})
    assert find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Push Detail Screen") is not None

    # 4. Motion tab: rapid mid-flight spring interruption/retargeting continuity on Animate Puck.
    click_label(cli, sid, "Motion")
    puck0 = find_puck(cli.call("inspect_ui_tree", {"session_id": sid})["root"])
    assert puck0 is not None
    x_rest = puck0["frame"]["x"]
    click_label(cli, sid, "Animate Puck")
    cli.call("tick", {"session_id": sid, "dt_ms": 96.0})
    puck_mid = find_puck(cli.call("inspect_ui_tree", {"session_id": sid})["root"])
    assert puck_mid is not None
    x_mid = puck_mid["frame"]["x"]
    assert x_mid > x_rest + 20.0, f"puck should move right mid-spring: {x_rest:.1f} -> {x_mid:.1f}"
    # Retarget back to rest mid-flight -> position must remain continuous, then settle at x_rest.
    click_label(cli, sid, "Animate Puck")
    puck_join = find_puck(cli.call("inspect_ui_tree", {"session_id": sid})["root"])
    assert puck_join is not None and abs(puck_join["frame"]["x"] - x_mid) < 12.0, (
        f"mid-flight spring retargeting jumped: mid={x_mid:.1f} -> join={puck_join['frame']['x']:.1f}"
    )
    cli.call("wait", {"session_id": sid, "ms": 900.0})
    puck_end = find_puck(cli.call("inspect_ui_tree", {"session_id": sid})["root"])
    assert puck_end is not None and abs(puck_end["frame"]["x"] - x_rest) < 1.5, f"puck failed to return to {x_rest:.1f}: {puck_end['frame']['x']:.1f}"

    cli.call("stop_session", {"session_id": sid})


def test_swiftui_edge_app(cli, app_path):
    print("  [6/7] swiftui edge-cases: scrollDisabled(true) & unicode/RTL navigationTitle")
    sid = start_app(cli, app_path)
    tree0 = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    assert find_node(tree0, lambda n: n.get("text") == "الإعدادات ⚙️") is not None, "unicode/RTL navigationTitle missing"
    row0 = find_node(tree0, lambda n: n.get("text") == "Locked Row 0")
    assert row0 is not None
    y0 = row0["frame"]["y"]

    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 200.0, "y": 550.0, "time_ms": 0.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": 300.0, "time_ms": 48.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 200.0, "y": 300.0, "time_ms": 100.0})
    cli.call("wait", {"session_id": sid, "ms": 300.0})
    y_after = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Locked Row 0")["frame"]["y"]
    assert abs(y_after - y0) < 1.0, f"scrollDisabled(true) must prevent scrolling: {y0:.1f} -> {y_after:.1f}"

    cli.call("stop_session", {"session_id": sid})


def test_swiftui_prism_pulse_drag_follows_orbs(cli, app_path):
    print("  [7/7] swiftui-prism: Pulse PhaseAnimator orbs follow ScrollView drag & bounce")
    sid = start_app(cli, app_path)
    cli.call("wait", {"session_id": sid, "ms": 300.0})

    def read_pulse():
        tree = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
        card = find_node(tree, lambda n: n.get("id") == "0/t/0/0/0/0/0")
        c1 = find_node(tree, lambda n: n.get("id") == "0/t/0/0/0/0/1/0")
        c2 = find_node(tree, lambda n: n.get("id") == "0/t/0/0/0/0/1/1")
        assert card is not None and c1 is not None and c2 is not None, "Pulse hero card or circles missing"
        return card["frame"]["y"], c1["frame"]["y"], c2["frame"]["y"]

    y_card0, y_c1_0, y_c2_0 = read_pulse()
    rel1_0 = y_c1_0 - y_card0
    rel2_0 = y_c2_0 - y_card0

    # Drag ScrollView downward (rubber-band overscroll) and hold without lifting.
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": 200.0, "y": 300.0, "time_ms": 300.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": 200.0, "y": 460.0, "time_ms": 332.0})
    y_card_drag, y_c1_drag, y_c2_drag = read_pulse()
    assert y_card_drag >= y_card0 + 60.0, f"expected card to overscroll down >= 60pt: {y_card0:.1f} -> {y_card_drag:.1f}"
    assert abs((y_c1_drag - y_card_drag) - rel1_0) < 2.0, (
        f"circle 1 drifted from card during drag: rel {rel1_0:.1f} -> {y_c1_drag - y_card_drag:.1f}"
    )
    assert abs((y_c2_drag - y_card_drag) - rel2_0) < 2.0, (
        f"circle 2 drifted from card during drag: rel {rel2_0:.1f} -> {y_c2_drag - y_card_drag:.1f}"
    )

    # Wait 300ms while still held: circles continue animating locally relative to the held card.
    cli.call("wait", {"session_id": sid, "ms": 300.0})
    y_card_hold, y_c1_hold, y_c2_hold = read_pulse()
    assert abs(y_card_hold - y_card_drag) < 1.5, f"held card drifted: {y_card_drag:.1f} -> {y_card_hold:.1f}"
    assert abs((y_c1_hold - y_card_hold) - rel1_0) < 30.0, f"held circle 1 escaped card: {y_c1_hold - y_card_hold:.1f}"
    assert abs((y_c2_hold - y_card_hold) - rel2_0) < 30.0, f"held circle 2 escaped card: {y_c2_hold - y_card_hold:.1f}"

    # Release and let rubber-band bounce recover; circles return with the card.
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": 200.0, "y": 460.0, "time_ms": 650.0})
    cli.call("wait", {"session_id": sid, "ms": 600.0})
    y_card_back, y_c1_back, y_c2_back = read_pulse()
    assert abs(y_card_back - y_card0) < 1.5, f"card failed to bounce back to {y_card0:.1f}: {y_card_back:.1f}"
    assert abs((y_c1_back - y_card_back) - rel1_0) < 35.0
    assert abs((y_c2_back - y_card_back) - rel2_0) < 35.0

    cli.call("stop_session", {"session_id": sid})


EDGE_CASE_SWIFT = """import SwiftUI

@main
struct EdgeCaseApp: App {
    var body: some Scene {
        WindowGroup {
            NavigationStack {
                ScrollView {
                    VStack(spacing: 12) {
                        ForEach(0..<30, id: \\.self) { i in
                            Text("Locked Row \\(i)").frame(maxWidth: .infinity, alignment: .leading).padding(12)
                        }
                    }
                    .padding(16)
                }
                .scrollDisabled(true)
                .navigationTitle("الإعدادات ⚙️")
            }
        }
    }
}
"""


def main():
    subprocess.run(["cargo", "build", "-q", "-p", "onesim-cli"], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory(prefix="onesim-anim-behavior-") as tmp:
        tmp = Path(tmp)
        edge_src = tmp / "edge-src"
        edge_src.mkdir()
        (edge_src / "EdgeCaseApp.swift").write_text(EDGE_CASE_SWIFT)
        apps = {
            "animation": tmp / "animation",
            "gestures": tmp / "gestures",
            "showcase": tmp / "showcase",
            "tabs": tmp / "tabs",
            "motion-bench": tmp / "motion-bench",
            "prism": tmp / "prism",
        }
        for name, out in apps.items():
            subprocess.run(
                [str(ROOT / "scripts/build-swift-app.sh"), str(ROOT / f"examples/swiftui-{name}"), str(out)],
                cwd=ROOT,
                check=True,
                stdout=subprocess.DEVNULL,
            )
        apps["edge"] = tmp / "edge"
        subprocess.run(
            [str(ROOT / "scripts/build-swift-app.sh"), str(edge_src), str(apps["edge"])],
            cwd=ROOT,
            check=True,
            stdout=subprocess.DEVNULL,
        )
        print("Running SwiftUI animation & interactive behavior suite:")
        cli = OneSimClient()
        try:
            test_swiftui_animation(cli, apps["animation"])
            test_swiftui_gestures(cli, apps["gestures"])
            test_swiftui_showcase(cli, apps["showcase"])
            test_swiftui_tabs(cli, apps["tabs"])
            test_swiftui_motion_bench(cli, apps["motion-bench"])
            test_swiftui_edge_app(cli, apps["edge"])
            test_swiftui_prism_pulse_drag_follows_orbs(cli, apps["prism"])
        finally:
            cli.close()
    print("All 7 SwiftUI animation & behavior suites passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
