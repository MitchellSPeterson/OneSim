"""Capture the playback example after the SDK and host display the requested state."""

import base64
import json
import subprocess
import sys
import time
from pathlib import Path


def main():
    url, ios, device, output, screen, fit, appearance, action = sys.argv[1:]
    with subprocess.Popen(
        ["./target/debug/onesim", "serve"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
    ) as server:
        sequence = 0

        def call(method, **params):
            nonlocal sequence
            sequence += 1
            server.stdin.write(json.dumps({"id": sequence, "method": method, "params": params}) + "\n")
            server.stdin.flush()
            for line in server.stdout:
                reply = json.loads(line)
                if reply.get("id") != sequence:
                    continue
                if "error" in reply:
                    raise RuntimeError(f"{method}: {reply['error']}")
                return reply["result"]
            raise RuntimeError(f"OneSim exited while handling {method}")

        call("hello", protocol_version=1)
        session = call(
            "create_session", framework="react-native", metro_url=url, os_version=ios,
            device=device, appearance=appearance,
        )["session_id"]
        call("start_session", session_id=session)

        def tap(label):
            node = wait_text(label)
            frame = node["frame"]
            call("send_pointer_event", session_id=session, event={
                "kind": "click", "x": frame["x"] + frame["width"] / 2,
                "y": frame["y"] + frame["height"] / 2,
            })

        def shot():
            return call("capture_screenshot", session_id=session)["png_base64"]

        def find(node, label):
            if label in (node.get("label"), node.get("text")):
                return node
            for child in node.get("children", []):
                if match := find(child, label):
                    return match
            return None

        def until(read, description):
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline:
                if value := read():
                    return value
                time.sleep(0.05)
            status = call("get_errors", session_id=session)
            raise RuntimeError(f"Timed out waiting for {description}: {status['errors']}")

        def wait_text(label):
            return until(lambda: find(call("inspect_ui_tree", session_id=session)["root"], label), label)

        if screen == "Audio":
            wait_text("Ready · 0.0 / 4.0 s")
            if action == "seek":
                tap("Seek 1 s")
                wait_text("Ready · 1.0 / 4.0 s")
            image = shot()
        else:
            tap("Video")
            wait_text("Frame ready · contain")
            if fit != "contain":
                tap(fit.title())
                wait_text("Frame ready · " + fit)
            if action == "seek":
                first = shot()
                tap("Seek 2 s")
                image = until(lambda: frame if (frame := shot()) != first else None, "the video frame after Seek 2 s")
            else:
                image = shot()
        Path(output).write_bytes(base64.b64decode(image))
        call("shutdown")
        server.stdin.close()


if __name__ == "__main__":
    main()
