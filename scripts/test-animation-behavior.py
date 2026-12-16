#!/usr/bin/env python3
"""End-to-end deterministic animation & interactive behavior tests for real SwiftUI apps.

Builds examples/swiftui-{animation,gestures,showcase,tabs} against OneSim's SwiftUI module
and drives them over `onesim serve` (v1 JSON-lines with `tick`, `wait`, `send_drag_phase`,
`send_pointer_event`, `inspect_ui_tree`). No simulator required; runs in CI `check_swiftui`.
"""
import base64
import io
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from PIL import Image, ImageChops, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
TARGET_DIR = Path(os.environ.get("CARGO_TARGET_DIR") or (ROOT / "target"))
ONESIM = TARGET_DIR / "debug/onesim"


class OneSimClient:
    def __init__(self):
        env = dict(os.environ)
        env.setdefault("SIMCORE_RENDERER", "auto")
        self.proc = subprocess.Popen(
            [str(ONESIM), "serve"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
            env=env,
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
    print("  [1/8] swiftui-animation: matchedGeometryEffect, transition, contentTransition, interruption")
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
    print("  [2/8] swiftui-gestures: incremental drag (@GestureState live tracking) & double-tap")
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
    print("  [3/8] swiftui-showcase: half-sheet drag snap-back vs dismiss, modal hit-testing, scroll momentum")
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
    print("  [4/8] swiftui-tabs: tab switching preserves state & rapid taps")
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
    print("  [5/8] swiftui-motion-bench: bounce, mid-fling catch, sheet limits, nav swipe-back, spring retargeting")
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
    print("  [6/8] swiftui edge-cases: scrollDisabled(true) & unicode/RTL navigationTitle")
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
    print("  [7/8] swiftui-prism: Pulse PhaseAnimator orbs follow ScrollView drag & bounce")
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

    # Liquid Glass interactions in Prism: interactive Boost press shimmer/bounce, Glow Mode Toggle droplet, TabBar lens, Lab Slider droplet.
    def snap(name):
        p = str(Path(app_path).parent / f"prism-{name}.png")
        cli.call("capture_screenshot", {"session_id": sid, "path": p})
        return Path(p).read_bytes()

    # 1. Interactive glass Boost button down -> up visually animates and lands boost.
    boost = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("label") == "Boost")
    assert boost is not None
    bx, by = center(boost)
    png_before_boost = snap("before-boost")
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "down", "x": bx, "y": by}})
    cli.call("tick", {"session_id": sid, "dt_ms": 32.0})
    png_held_boost = snap("held-boost")
    assert png_held_boost != png_before_boost, "Boost .glassEffect(.interactive()) hold must visually bounce/shimmer"
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "up", "x": bx, "y": by}})
    cli.call("wait", {"session_id": sid, "ms": 400.0})

    # 2. Switch to Sparks tab (no background PhaseAnimator), verify tab-switch Liquid Glass lens animation & toggle droplet.
    sparks_tab = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("label") == "Sparks")
    lab_tab = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("label") == "Lab")
    assert sparks_tab is not None and lab_tab is not None
    sx, sy = center(sparks_tab)
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "click", "x": sx, "y": sy}})
    frames_tab = []
    for _ in range(10):
        r_tab = cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
        frames_tab.append(r_tab["animating"])
    assert any(frames_tab), "Prism tab switch must run Liquid Glass #tablens spring animation"
    r_sparks = cli.call("wait", {"session_id": sid, "ms": 450.0})
    assert not r_sparks["animating"], "Sparks tab has no repeating PhaseAnimator so tab switch must settle cleanly"

    # Toggle Glow Mode via Lab / Pulse after returning to Pulse, or test drag across TabBar Sparks -> Lab!
    lx, ly = center(lab_tab)
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": sx, "y": sy, "time_ms": 700.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": (sx + lx) * 0.5, "y": sy, "time_ms": 732.0})
    cli.call("tick", {"session_id": sid, "dt_ms": 32.0})
    png_tab_scrub = snap("tab-scrub")
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": lx, "y": ly, "time_ms": 764.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": lx, "y": ly, "time_ms": 800.0})
    cli.call("wait", {"session_id": sid, "ms": 450.0})
    lab_tree = cli.call("inspect_ui_tree", {"session_id": sid})["root"]
    assert find_node(lab_tree, lambda n: n.get("text") == "Corner Radius") is not None, "dragging TabBar to Lab must switch tab"
    assert png_tab_scrub != png_before_boost

    # 3. Toggle Liquid Glass Badge switch & drag Corner Radius slider in Lab.
    tgl = find_node(lab_tree, lambda n: n.get("role") == "toggle")
    assert tgl is not None
    v0 = tgl.get("value")
    tx, ty = center(tgl)
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "click", "x": tx, "y": ty}})
    png_toggle_t0 = snap("toggle-mid")
    cli.call("tick", {"session_id": sid, "dt_ms": 48.0})
    png_toggle_t1 = snap("toggle-mid2")
    cli.call("wait", {"session_id": sid, "ms": 450.0})
    tgl2 = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("role") == "toggle")
    assert tgl2 is not None and tgl2.get("value") != v0, "Prism Toggle must flip cleanly"
    assert png_toggle_t0 != png_toggle_t1, "Prism Toggle flip must animate knob droplet frame-by-frame"

    sl = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("role") == "slider")
    assert sl is not None
    slx = sl["frame"]["x"]
    sly = sl["frame"]["y"] + sl["frame"]["height"] * 0.5
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": slx + sl["frame"]["width"] * 0.3, "y": sly, "time_ms": 1400.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": slx + sl["frame"]["width"] * 0.85, "y": sly, "time_ms": 1448.0})
    cli.call("tick", {"session_id": sid, "dt_ms": 32.0})
    png_sl_drag = snap("slider-drag")
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": slx + sl["frame"]["width"] * 0.85, "y": sly, "time_ms": 1496.0})
    cli.call("wait", {"session_id": sid, "ms": 300.0})
    assert png_sl_drag != png_toggle_t1

    cli.call("stop_session", {"session_id": sid})


def snap_crop(cli, sid, box, *, pad=14.0, pad_y=None, scale=1.0):
    py = pad if pad_y is None else pad_y
    r = cli.call("capture_screenshot", {"session_id": sid, "scale": scale})
    img = Image.open(io.BytesIO(base64.b64decode(r["png_base64"]))).convert("RGB")
    x0 = max(0, int((box["x"] - pad) * scale))
    y0 = max(0, int((box["y"] - py) * scale))
    x1 = min(img.width, max(x0 + 1, int((box["x"] + box["width"] + pad) * scale)))
    y1 = min(img.height, max(y0 + 1, int((box["y"] + box["height"] + py) * scale)))
    return img.crop((x0, y0, x1, y1))


def crop_diff(a: Image.Image, b: Image.Image, thr: int = 16):
    d = ImageChops.difference(a, b).convert("L")
    h = d.histogram()
    tot = a.size[0] * a.size[1]
    return sum(h[thr:]) / tot * 100.0, sum(i * n for i, n in enumerate(h)) / tot


def crop_dark(img: Image.Image):
    g = img.convert("L")
    h = g.histogram()
    tot = img.size[0] * img.size[1]
    min_luma = next(i for i, n in enumerate(h) if n > 0)
    return sum(h[:45]) / tot * 100.0, sum(h[:80]) / tot * 100.0, min_luma


def assert_dark_halo_clean(name, frames, *, rest_start_ref=None, rest_end_ref=None):
    rest0 = crop_dark(rest_start_ref or frames[0])
    rest1 = crop_dark(rest_end_ref or frames[-1])
    max_d45 = max(rest0[0], rest1[0])
    min_rest = min(rest0[2], rest1[2])
    darks = [crop_dark(fr) for fr in frames]
    for fi, (d45, d80, min_l) in enumerate(darks):
        assert d45 <= max_d45 + 1.2, (
            f"{name}: dark<45% spiked at frame {fi} ({d45:.2f}% > {max_d45 + 1.2:.2f}%): "
            f"dark45={[round(x[0], 2) for x in darks]} min_luma={[x[2] for x in darks]}"
        )
        if min_rest >= 100:
            assert d80 <= 1.5 and min_l >= min_rest - 35, (
                f"{name}: light-control dark halo at frame {fi} (d80={d80:.2f}%, min_luma={min_l}, rest_min={min_rest}): "
                f"dark80={[round(x[1], 2) for x in darks]} min_luma={[x[2] for x in darks]}"
            )


def assert_temporal_clean(
    name,
    frames,
    *,
    rest_start_ref=None,
    rest_end_ref=None,
    check_dark_halo=True,
    min_active_frames=4,
    max_mean_spike=18.0,
    tail_pop_ratio=3.0,
    tail_pop_min_pct=1.8,
    max_rest_diff_pct=0.15,
):
    assert len(frames) >= 2, f"{name}: need >= 2 frames"
    diffs = [crop_diff(frames[i], frames[i - 1], 16) for i in range(1, len(frames))]
    pcts = [p for p, _ in diffs]
    means = [m for _, m in diffs]
    active = sum(1 for p, m in diffs if m >= 0.25 or p >= 0.2)

    def diag():
        darks = [crop_dark(fr) for fr in frames]
        return (
            f"deltas%={[round(p, 2) for p in pcts]} means={[round(m, 2) for m in means]} "
            f"dark45%={[round(d[0], 2) for d in darks]} min_luma={[d[2] for d in darks]}"
        )

    assert active >= min_active_frames, f"{name}: expected >= {min_active_frames} active frames, got {active}; {diag()}"
    assert max(means) <= max_mean_spike, f"{name}: single-frame mean spike {max(means):.2f} > {max_mean_spike}; {diag()}"

    peak_i = max(range(len(means)), key=lambda idx: means[idx])
    quiet_run = 0
    for i in range(peak_i + 1, len(diffs)):
        if pcts[i - 1] < 1.2:
            quiet_run += 1
        else:
            quiet_run = 0
        if quiet_run >= 2:
            ceiling = max(tail_pop_min_pct, tail_pop_ratio * max(pcts[i - 1], pcts[i - 2], 0.2))
            assert pcts[i] <= ceiling, f"{name}: late-tail pop at frame {i + 1} ({pcts[i]:.2f}% > {ceiling:.2f}%); {diag()}"

    if check_dark_halo:
        assert_dark_halo_clean(name, frames, rest_start_ref=rest_start_ref, rest_end_ref=rest_end_ref)

    if rest_end_ref is not None:
        rest_pct, rest_mean = crop_diff(frames[-1], rest_end_ref, 8)
        assert rest_pct <= max_rest_diff_pct, (
            f"{name}: settled frame diverges from cold rest ({rest_pct:.3f}% > {max_rest_diff_pct}%, mean={rest_mean:.2f}); {diag()}"
        )


def verify_temporal_detector_self_check():
    def synth(fn):
        out = []
        for i in range(18):
            im = Image.new("RGB", (80, 48), (225, 225, 230))
            draw = ImageDraw.Draw(im)
            fn(i, draw)
            out.append(im)
        return out

    clean = synth(lambda i, d: d.rounded_rectangle([6 + min(i, 12) * 3, 10, 34 + min(i, 12) * 3, 38], radius=12, fill=(255, 255, 255)))
    assert_temporal_clean("selfcheck-clean", clean, rest_end_ref=clean[-1])

    def expect_fail(label, frames, **kw):
        try:
            assert_temporal_clean(label, frames, **kw)
        except AssertionError:
            return
        raise AssertionError(f"temporal detector failed to catch {label}")

    # 1. Dark outline flash mid-motion
    dark_flash = synth(
        lambda i, d: d.rounded_rectangle(
            [6 + min(i, 12) * 3, 10, 34 + min(i, 12) * 3, 38],
            radius=12,
            fill=(255, 255, 255),
            outline=(15, 15, 15) if i == 4 else None,
            width=2,
        )
    )
    expect_fail("dark-outline-flash", dark_flash, rest_end_ref=clean[-1])

    # 2. Late-tail single-frame pop after quiet frames
    tail_pop = synth(
        lambda i, d: (
            d.rounded_rectangle([6 + min(i, 8) * 4, 10, 34 + min(i, 8) * 4, 38], radius=12, fill=(255, 255, 255)),
            i == 13 and d.rectangle([4, 4, 24, 44], fill=(170, 170, 175)),
        )
    )
    expect_fail("late-tail-pop", tail_pop, rest_end_ref=tail_pop[-1])

    # 3. Single-frame snap (only 1 changing frame)
    snap = synth(lambda i, d: d.rounded_rectangle([6 if i < 6 else 42, 10, 34 if i < 6 else 70, 38], radius=12, fill=(255, 255, 255)))
    expect_fail("single-frame-snap", snap, rest_end_ref=snap[-1])

    # 4. Leaked rest-state difference
    leaked = [im.copy() for im in clean]
    ImageDraw.Draw(leaked[-1]).rectangle([4, 4, 20, 20], fill=(140, 140, 140))
    expect_fail("leaked-rest-state", leaked, rest_end_ref=clean[-1])


def test_swiftui_temporal_and_hostile_controls(cli, prism_path, showcase_path):
    t_suite = time.time()
    print("  [8/8] swiftui-temporal: 60fps glitch detection, full pointer lifecycles, and mid-flight interruptions")
    verify_temporal_detector_self_check()

    # Part A: Live SwiftUI Prism Lab controls (with concurrent background PhaseAnimator!)
    sid = start_app(cli, prism_path)
    lab_tab = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("label") == "Lab" and n["frame"]["y"] > 700)
    sparks_tab = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("label") == "Sparks" and n["frame"]["y"] > 700)
    pulse_tab = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("label") == "Pulse" and n["frame"]["y"] > 700)
    assert lab_tab and sparks_tab and pulse_tab
    tabbar_box = {
        "x": pulse_tab["frame"]["x"],
        "y": pulse_tab["frame"]["y"],
        "width": (lab_tab["frame"]["x"] + lab_tab["frame"]["width"]) - pulse_tab["frame"]["x"],
        "height": lab_tab["frame"]["height"],
    }

    lx, ly = center(lab_tab)
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "click", "x": lx, "y": ly}})
    cli.call("wait", {"session_id": sid, "ms": 480.0})
    tab_lab_ref = snap_crop(cli, sid, tabbar_box, pad=10.0)

    def run_down_hold_up_post_frames(
        box,
        pt_down,
        pt_up,
        *,
        hold_ticks=4,
        post_ticks=18,
        settle_ms=250.0,
        pad=12.0,
        pad_y=None,
        sample_every=1,
        sample_all_hold=False,
    ):
        pre = snap_crop(cli, sid, box, pad=pad, pad_y=pad_y)
        cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "down", "x": pt_down[0], "y": pt_down[1]}})
        hold_frames = [pre]
        for k in range(hold_ticks):
            cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
            if sample_all_hold or k == hold_ticks - 1:
                hold_frames.append(snap_crop(cli, sid, box, pad=pad, pad_y=pad_y))
        cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "up", "x": pt_up[0], "y": pt_up[1]}})
        post = [snap_crop(cli, sid, box, pad=pad, pad_y=pad_y)]
        for k in range(post_ticks):
            cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
            if (k + 1) % sample_every == 0:
                post.append(snap_crop(cli, sid, box, pad=pad, pad_y=pad_y))
        cli.call("wait", {"session_id": sid, "ms": settle_ms})
        post.append(snap_crop(cli, sid, box, pad=pad, pad_y=pad_y))
        return pre, hold_frames, post

    # 1. Toggle in Lab: down -> hold 64ms -> jitter up (ON->OFF then OFF->ON), drag commit, drag cancel, pointer cancel, mid-flight reversal.
    tgl = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("role") == "toggle")
    assert tgl is not None
    tgl_box = tgl["frame"]
    tx, ty = center(tgl)
    rest_on_ref = snap_crop(cli, sid, tgl_box, pad=12.0)

    pre_off, hold_off, post_off = run_down_hold_up_post_frames(tgl_box, (tx, ty), (tx + 2.0, ty + 1.0), sample_all_hold=True)
    assert_dark_halo_clean("prism-toggle-hold-off", hold_off, rest_start_ref=rest_on_ref)
    assert_temporal_clean("prism-toggle-on-to-off", post_off, rest_start_ref=pre_off)
    rest_off_ref = post_off[-1]
    assert find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("role") == "toggle").get("value") == "off"

    pre_on, hold_on, post_on = run_down_hold_up_post_frames(tgl_box, (tx, ty), (tx - 2.0, ty - 1.0))
    assert_dark_halo_clean("prism-toggle-hold-on", hold_on, rest_start_ref=rest_off_ref, rest_end_ref=rest_on_ref)
    assert_temporal_clean("prism-toggle-off-to-on", post_on, rest_start_ref=pre_on, rest_end_ref=rest_on_ref)
    assert find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("role") == "toggle").get("value") == "on"

    # Toggle drag commit ON -> OFF
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "down", "x": tx, "y": ty}})
    cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": tx, "y": ty, "time_ms": 100.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": tx - 18.0, "y": ty, "time_ms": 132.0})
    pre_drag_end = snap_crop(cli, sid, tgl_box, pad=12.0)
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": tx - 18.0, "y": ty, "time_ms": 164.0})
    drag_post = [pre_drag_end, snap_crop(cli, sid, tgl_box, pad=12.0)]
    for k in range(16):
        cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
        if (k + 1) % 2 == 0:
            drag_post.append(snap_crop(cli, sid, tgl_box, pad=12.0))
    cli.call("wait", {"session_id": sid, "ms": 200.0})
    drag_post.append(snap_crop(cli, sid, tgl_box, pad=12.0))
    assert find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("role") == "toggle").get("value") == "off"
    assert_temporal_clean("prism-toggle-drag-commit-off", drag_post, min_active_frames=2, rest_end_ref=rest_off_ref)

    # Toggle short drag snap-back + PointerKind::Cancel both leave Toggle OFF matching rest_off_ref
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": tx, "y": ty, "time_ms": 300.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": tx + 4.0, "y": ty, "time_ms": 332.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": tx + 4.0, "y": ty, "time_ms": 500.0})
    cli.call("wait", {"session_id": sid, "ms": 350.0})
    assert find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("role") == "toggle").get("value") == "off"
    assert crop_diff(snap_crop(cli, sid, tgl_box, pad=12.0), rest_off_ref, 8)[0] <= 0.15

    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "down", "x": tx, "y": ty}})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": tx, "y": ty, "time_ms": 600.0})
    cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": tx + 16.0, "y": ty, "time_ms": 632.0})
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "cancel", "x": tx + 16.0, "y": ty}})
    cli.call("wait", {"session_id": sid, "ms": 350.0})
    assert find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("role") == "toggle").get("value") == "off"
    assert crop_diff(snap_crop(cli, sid, tgl_box, pad=12.0), rest_off_ref, 8)[0] <= 0.15

    # Toggle mid-flight reversal at 80ms: OFF -> ON -> OFF
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "down", "x": tx, "y": ty}})
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "up", "x": tx, "y": ty}})
    rev_frames = [snap_crop(cli, sid, tgl_box, pad=12.0)]
    for _ in range(5):
        cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
    rev_frames.append(snap_crop(cli, sid, tgl_box, pad=12.0))
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "down", "x": tx, "y": ty}})
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "up", "x": tx, "y": ty}})
    for k in range(16):
        cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
        if (k + 1) % 2 == 0:
            rev_frames.append(snap_crop(cli, sid, tgl_box, pad=12.0))
    cli.call("wait", {"session_id": sid, "ms": 250.0})
    rev_frames.append(snap_crop(cli, sid, tgl_box, pad=12.0))
    assert find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("role") == "toggle").get("value") == "off"
    assert_dark_halo_clean("prism-toggle-reversal", rev_frames, rest_start_ref=rest_off_ref, rest_end_ref=rest_off_ref)
    assert crop_diff(rev_frames[-1], rest_off_ref, 8)[0] <= 0.15

    # Restore Toggle ON cleanly before continuing.
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "click", "x": tx, "y": ty}})
    cli.call("wait", {"session_id": sid, "ms": 400.0})

    # 2. Segmented Picker in Lab (located via kind == "segmented" so "Wave"/"Pulse" never collide elsewhere)
    seg = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("kind") == "segmented")
    assert seg is not None
    seg_wave = find_node(seg, lambda n: n.get("label") == "Wave")
    seg_orbit = find_node(seg, lambda n: n.get("label") == "Orbit")
    seg_pulse = find_node(seg, lambda n: n.get("label") == "Pulse")
    assert seg_wave and seg_orbit and seg_pulse
    seg_box = seg["frame"]
    seg_wave_ref = snap_crop(cli, sid, seg_box, pad=8.0)

    ox, oy = center(seg_orbit)
    pre_seg1, hold_seg1, post_seg1 = run_down_hold_up_post_frames(seg_box, (ox, oy), (ox, oy), hold_ticks=3, post_ticks=18, pad=8.0)
    assert_dark_halo_clean("prism-segmented-hold", hold_seg1, rest_start_ref=seg_wave_ref)
    assert_temporal_clean("prism-segmented-wave-to-orbit", post_seg1, rest_start_ref=pre_seg1, min_active_frames=3)

    wx, wy = center(seg_wave)
    pre_seg2, _, post_seg2 = run_down_hold_up_post_frames(seg_box, (wx, wy), (wx + 2.0, wy), hold_ticks=3, post_ticks=18, pad=8.0, sample_every=2)
    assert_temporal_clean("prism-segmented-orbit-to-wave", post_seg2, rest_start_ref=pre_seg2, rest_end_ref=seg_wave_ref, min_active_frames=2)

    # Segmented mid-flight redirect: Wave -> Pulse -> Orbit at 80ms
    px_s, py_s = center(seg_pulse)
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "click", "x": px_s, "y": py_s}})
    seg_rev = [snap_crop(cli, sid, seg_box, pad=8.0)]
    for _ in range(5):
        cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
    seg_rev.append(snap_crop(cli, sid, seg_box, pad=8.0))
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "click", "x": ox, "y": oy}})
    for k in range(16):
        cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
        if (k + 1) % 2 == 0:
            seg_rev.append(snap_crop(cli, sid, seg_box, pad=8.0))
    cli.call("wait", {"session_id": sid, "ms": 300.0})
    seg_rev.append(snap_crop(cli, sid, seg_box, pad=8.0))
    seg_end = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("kind") == "segmented")
    assert seg_end and seg_end.get("value") == "Orbit"
    assert_dark_halo_clean("prism-segmented-redirect", seg_rev, rest_start_ref=seg_wave_ref)

    # 3. Slider in Lab: Down -> hold 48ms -> Cancel (rest unchanged) and drag motion.
    sl = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("role") == "slider")
    assert sl is not None
    sl_box = sl["frame"]
    sl_val0 = sl.get("value")
    rest_sl_ref = snap_crop(cli, sid, sl_box, pad=10.0, pad_y=6.0)
    slx, sly = center(sl)
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "down", "x": slx, "y": sly}})
    sl_hold = [rest_sl_ref]
    for _ in range(3):
        cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
    sl_hold.append(snap_crop(cli, sid, sl_box, pad=10.0, pad_y=6.0))
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "cancel", "x": slx, "y": sly}})
    cli.call("wait", {"session_id": sid, "ms": 350.0})
    sl_after_cancel = find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("role") == "slider")
    assert sl_after_cancel and sl_after_cancel.get("value") == sl_val0
    sl_hold.append(snap_crop(cli, sid, sl_box, pad=10.0, pad_y=6.0))
    assert_dark_halo_clean("prism-slider-hold-cancel", sl_hold, rest_start_ref=rest_sl_ref, rest_end_ref=rest_sl_ref)
    assert crop_diff(sl_hold[-1], rest_sl_ref, 8)[0] <= 0.15

    cli.call("send_drag_phase", {"session_id": sid, "phase": "begin", "x": sl_box["x"] + sl_box["width"] * 0.4, "y": sly, "time_ms": 100.0})
    sl_drag = [snap_crop(cli, sid, sl_box, pad=10.0, pad_y=6.0)]
    for k in range(1, 5):
        cli.call("send_drag_phase", {"session_id": sid, "phase": "move", "x": sl_box["x"] + sl_box["width"] * (0.4 + 0.1 * k), "y": sly, "time_ms": 100.0 + k * 16.0})
        cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
        sl_drag.append(snap_crop(cli, sid, sl_box, pad=10.0, pad_y=6.0))
    cli.call("send_drag_phase", {"session_id": sid, "phase": "end", "x": sl_box["x"] + sl_box["width"] * 0.8, "y": sly, "time_ms": 200.0})
    for k in range(8):
        cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
        if (k + 1) % 2 == 0:
            sl_drag.append(snap_crop(cli, sid, sl_box, pad=10.0, pad_y=6.0))
    assert sum(1 for i in range(1, len(sl_drag)) if crop_diff(sl_drag[i], sl_drag[i - 1], 16)[0] >= 0.2) >= 3

    # 4. TabBar Lab -> Sparks -> Lab + mid-flight redirect Lab -> Pulse -> Sparks
    sx, sy = center(sparks_tab)
    pre_tab1, _, post_tab1 = run_down_hold_up_post_frames(tabbar_box, (sx, sy), (sx, sy), hold_ticks=3, post_ticks=18, pad=10.0)
    assert_temporal_clean("prism-tabbar-lab-to-sparks", post_tab1, rest_start_ref=pre_tab1)

    pre_tab2, _, post_tab2 = run_down_hold_up_post_frames(tabbar_box, (lx, ly), (lx, ly), hold_ticks=3, post_ticks=18, pad=10.0, sample_every=2)
    assert_temporal_clean("prism-tabbar-sparks-to-lab", post_tab2, rest_start_ref=pre_tab2, rest_end_ref=tab_lab_ref, min_active_frames=2)

    px, py = center(pulse_tab)
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "click", "x": px, "y": py}})
    tab_rev = [snap_crop(cli, sid, tabbar_box, pad=10.0)]
    for _ in range(5):
        cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
    tab_rev.append(snap_crop(cli, sid, tabbar_box, pad=10.0))
    cli.call("send_pointer_event", {"session_id": sid, "event": {"kind": "click", "x": sx, "y": sy}})
    for k in range(16):
        cli.call("tick", {"session_id": sid, "dt_ms": 16.0})
        if (k + 1) % 2 == 0:
            tab_rev.append(snap_crop(cli, sid, tabbar_box, pad=10.0))
    r_tab_end = cli.call("wait", {"session_id": sid, "ms": 350.0})
    tab_rev.append(snap_crop(cli, sid, tabbar_box, pad=10.0))
    assert not r_tab_end["animating"], "Sparks tab must settle after redirected tab switch"
    assert find_node(cli.call("inspect_ui_tree", {"session_id": sid})["root"], lambda n: n.get("text") == "Daily Creative Quests") is not None
    assert_dark_halo_clean("prism-tabbar-redirect", tab_rev, rest_start_ref=tab_lab_ref)

    cli.call("stop_session", {"session_id": sid})

    # Part B: swiftui-showcase Glass button interactive lifecycle ("Prominent")
    sid2 = start_app(cli, showcase_path)
    click_label(cli, sid2, "Glass")
    r_nav = cli.call("wait", {"session_id": sid2, "ms": 800.0})
    assert not r_nav["animating"], "NavigationStack push to Glass screen must settle before capturing rest reference"
    prom = find_node(cli.call("inspect_ui_tree", {"session_id": sid2})["root"], lambda n: n.get("label") == "Prominent")
    assert prom is not None
    prom_box = prom["frame"]
    gb_x, gb_y = center(prom)
    rest_btn_ref = snap_crop(cli, sid2, prom_box, pad=10.0)

    def run_btn_cycle(pt_down, pt_up, hold_ticks):
        cli.call("send_pointer_event", {"session_id": sid2, "event": {"kind": "down", "x": pt_down[0], "y": pt_down[1]}})
        hold_fr = [rest_btn_ref]
        for _ in range(hold_ticks):
            cli.call("tick", {"session_id": sid2, "dt_ms": 16.0})
            hold_fr.append(snap_crop(cli, sid2, prom_box, pad=10.0))
        cli.call("send_pointer_event", {"session_id": sid2, "event": {"kind": "up", "x": pt_up[0], "y": pt_up[1]}})
        post_fr = [snap_crop(cli, sid2, prom_box, pad=10.0)]
        for _ in range(18):
            r = cli.call("tick", {"session_id": sid2, "dt_ms": 16.0})
            post_fr.append(snap_crop(cli, sid2, prom_box, pad=10.0))
            if not r["animating"] and len(post_fr) >= 8:
                break
        cli.call("wait", {"session_id": sid2, "ms": 300.0})
        post_fr.append(snap_crop(cli, sid2, prom_box, pad=10.0))
        return hold_fr, post_fr

    hold_btn, post_btn = run_btn_cycle((gb_x, gb_y), (gb_x, gb_y), 5)
    assert_temporal_clean("showcase-glass-hold", hold_btn, rest_start_ref=rest_btn_ref, min_active_frames=3, check_dark_halo=False)
    assert_temporal_clean("showcase-glass-release", post_btn, rest_start_ref=rest_btn_ref, rest_end_ref=rest_btn_ref, min_active_frames=3, check_dark_halo=False)

    # Jitter release still fires button action (Glass 1 -> Glass 2) and returns smoothly to rest_btn_ref.
    cli.call("send_pointer_event", {"session_id": sid2, "event": {"kind": "down", "x": gb_x, "y": gb_y}})
    cli.call("tick", {"session_id": sid2, "dt_ms": 32.0})
    cli.call("send_pointer_event", {"session_id": sid2, "event": {"kind": "up", "x": gb_x + 3.0, "y": gb_y + 1.0}})
    r_jit = cli.call("wait", {"session_id": sid2, "ms": 450.0})
    assert not r_jit["animating"]
    assert find_node(cli.call("inspect_ui_tree", {"session_id": sid2})["root"], lambda n: n.get("label") == "Glass 2") is not None
    assert crop_diff(snap_crop(cli, sid2, prom_box, pad=10.0), rest_btn_ref, 8)[0] <= 0.15

    # Cancel during hold returns smoothly to exact cold button crop.
    cli.call("send_pointer_event", {"session_id": sid2, "event": {"kind": "down", "x": gb_x, "y": gb_y}})
    cli.call("tick", {"session_id": sid2, "dt_ms": 48.0})
    cli.call("send_pointer_event", {"session_id": sid2, "event": {"kind": "cancel", "x": gb_x, "y": gb_y}})
    r_bc = cli.call("wait", {"session_id": sid2, "ms": 450.0})
    assert not r_bc["animating"]
    assert crop_diff(snap_crop(cli, sid2, prom_box, pad=10.0), rest_btn_ref, 8)[0] <= 0.15

    # Double-tap mid-flight at 80ms settles cleanly back to rest_btn_ref.
    cli.call("send_pointer_event", {"session_id": sid2, "event": {"kind": "click", "x": gb_x, "y": gb_y}})
    cli.call("wait", {"session_id": sid2, "ms": 80.0})
    cli.call("send_pointer_event", {"session_id": sid2, "event": {"kind": "click", "x": gb_x, "y": gb_y}})
    r_dbl = cli.call("wait", {"session_id": sid2, "ms": 500.0})
    assert not r_dbl["animating"]
    assert crop_diff(snap_crop(cli, sid2, prom_box, pad=10.0), rest_btn_ref, 8)[0] <= 0.15

    cli.call("stop_session", {"session_id": sid2})
    print(f"    (temporal suite finished in {time.time() - t_suite:.2f}s)")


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
            test_swiftui_temporal_and_hostile_controls(cli, apps["prism"], apps["showcase"])
        finally:
            cli.close()
    print("All 8 SwiftUI animation & behavior suites passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
