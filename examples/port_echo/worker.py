"""The worker port_echo drives: one JSON value a line on standard input and output.

A request is {"id": n, "body": {"text": t}}; the reply is
{"id": n, "ok": {"echo": t, "length": len(t)}}, or {"id": n, "error": why} when the
body holds no text. Run it with -u, so each reply leaves at once.
"""
import json
import sys

sys.stdin.reconfigure(encoding="utf-8")

for line in sys.stdin:
    request = json.loads(line)
    body = request.get("body")
    if isinstance(body, dict) and isinstance(body.get("text"), str):
        text = body["text"]
        reply = {"id": request["id"], "ok": {"echo": text, "length": len(text)}}
    else:
        reply = {"id": request["id"], "error": "no text"}
    sys.stdout.write(json.dumps(reply) + "\n")
