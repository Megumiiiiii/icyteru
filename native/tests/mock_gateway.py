#!/usr/bin/env python3
"""Offline Hermes gateway for driving Icyteru Native without a live one.

Run: python3 mock_gateway.py 9231   (needs aiohttp; login demo / smoke)

Prompts pick a scenario: "approve" asks for approval, "clarify" asks a
question, "drop" cuts the socket mid-reply, anything else streams Markdown
with a tool call. GET /log returns every RPC method received.
"""
import asyncio
import json
import sys
import time

from aiohttp import web

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 9231
LOG = []
TICKETS = set()
ANSWERS = {}

REPLY = """## Hasil cek

Halo **sayang** (づ￣ ³￣)づ♡ ini `kode` dan [tautan](https://example.com) 💖

| Bagian | RAM |
|---|---|
| Halaman Icyteru | **124,9 MB** |
| Host Rust | 18,1 MB |

1. Satu
2. Dua
   - anak

> Kutipan pendek

```rust
fn main() { println!("halo"); }
```

```html-preview
<title>Kartu demo</title><h1>Hai</h1>
```
"""


def history(count):
    rows = []
    for index in range(count):
        rows.append({"row_id": index * 4, "role": "user", "content": f"Pertanyaan nomor {index}", "timestamp": index * 10})
        rows.append({"row_id": index * 4 + 1, "role": "assistant", "content": "", "timestamp": index * 10 + 1,
                     "tool_calls": [{"id": f"c{index}", "function": {"name": "terminal", "arguments": json.dumps({"command": f"ls -la /tmp/{index}"})}}]})
        rows.append({"row_id": index * 4 + 2, "role": "tool", "tool_call_id": f"c{index}", "content": "ok", "timestamp": index * 10 + 2})
        rows.append({"row_id": index * 4 + 3, "role": "assistant", "content": f"Jawaban {index}\n\n" + REPLY, "timestamp": index * 10 + 3})
    return rows


STORE = {"long": history(150), "short": history(1)}


def signed_in(request):
    return request.cookies.get("hermes_session_at") == "smoke"


async def status(_):
    return web.json_response({"version": "1.0.8-mock", "auth_required": True, "auth_providers": ["basic"]})


async def login(request):
    body = await request.json()
    LOG.append("login")
    if body == {"provider": "basic", "username": "demo", "password": "smoke"}:
        response = web.json_response({"ok": True})
        response.set_cookie("hermes_session_at", "smoke", httponly=True)
        return response
    return web.json_response({"detail": "no"}, status=401)


async def ticket(request):
    if not signed_in(request):
        return web.json_response({}, status=401)
    value = f"t{time.time_ns()}"
    TICKETS.add(value)
    return web.json_response({"ticket": value})


async def messages(request):
    if not signed_in(request):
        return web.json_response({}, status=401)
    rows = STORE.get(request.match_info["id"], [])
    limit, end = int(request.query["limit"]), len(rows)
    if "before_cursor" in request.query:
        end = int(request.query["before_cursor"])
    start = max(0, end - limit)
    return web.json_response({"messages": rows[start:end], "pagination": {"has_more": start > 0, "next_cursor": str(start) if start else None}})


async def socket(request):
    offered = request.headers.get("Sec-WebSocket-Protocol", "")
    used = next((t for t in TICKETS if f"hermes-gateway-ticket.{t}" in offered), None)
    if used is None:
        raise web.HTTPForbidden()
    TICKETS.discard(used)
    ws = web.WebSocketResponse(protocols=["hermes-gateway-v1"])
    await ws.prepare(request)

    async def event(kind, payload, session=""):
        await ws.send_json({"jsonrpc": "2.0", "method": "event", "params": {
            "type": kind, "session_id": session, "execution_generation": 3, "payload": payload}})

    async def turn(session, text):
        rows = STORE.setdefault(session, [])
        rows.append({"role": "user", "content": text, "timestamp": time.time()})
        await event("session.info", {"running": True}, session)
        await event("thinking.delta", {"text": "(´_`) mulling..."}, session)
        await asyncio.sleep(0.5)
        if text == "approve":
            await event("approval.request", {"prompt_id": "p1", "command": "rm -rf /tmp/demo", "choices": ["once", "session", "deny"]}, session)
            ANSWERS["p1"] = asyncio.get_running_loop().create_future()
            answer = "Pilihan: " + await ANSWERS["p1"]
        elif text == "clarify":
            await ws.send_json({"jsonrpc": "2.0", "id": "srv-1", "method": "clarify", "params": {
                "session_id": session, "questions": [{"qid": "q1", "question": "Mau yang mana?", "choices": ["Mawar", "Melati"]}]}})
            ANSWERS["srv-1"] = asyncio.get_running_loop().create_future()
            answer = "Jawaban: " + json.dumps(await ANSWERS["srv-1"])
        else:
            await event("tool.start", {"tool_id": "t1", "name": "terminal", "args": {"command": "free -h"}}, session)
            await asyncio.sleep(0.4)
            await event("tool.complete", {"tool_id": "t1", "name": "terminal", "result": "ok"}, session)
            answer = REPLY
        offset = 0
        for start in range(0, len(answer), 12):
            chunk = answer[start:start + 12]
            await event("message.delta", {"text": chunk, "turn_id": "x", "segment": 0, "offset": offset}, session)
            offset += len(chunk.encode("utf-16-le")) // 2
            await asyncio.sleep(0.02)
            if text == "drop" and start > 120:
                await ws.close()
                rows.append({"role": "assistant", "content": answer, "timestamp": time.time()})
                return
        rows.append({"role": "assistant", "content": answer, "timestamp": time.time()})
        await event("message.complete", {"text": answer}, session)
        await event("session.info", {"running": False}, session)

    await event("gateway.ready", {})
    async for message in ws:
        frame = json.loads(message.data)
        if "method" not in frame:
            ANSWERS[frame["id"]].set_result(frame["result"])
            continue
        method, params = frame["method"], frame.get("params", {})
        LOG.append(method)
        result = {}
        if method == "profiles.list":
            result = {"profiles": [{"name": "default", "display_name": "Ineffa", "model": "opencode/deepseek-v4.1-flash"}, {"name": "rin", "display_name": "Rin"}]}
        elif method == "runtime.describe":
            result = {"session_create": {"sources": ["gui", "tui"], "parameters": ["source", "request_id", "client"]}}
        elif method == "session.list":
            rows = [{"id": key, "title": f"Obrolan {key}", "source": "gui", "model": "opencode/deepseek-v4.1-flash",
                     "last_active": 100, "message_count": len(value)} for key, value in STORE.items()]
            rows += [{"id": f"x{n}", "title": f"Sesi lama {n}", "source": "telegram", "last_active": 90 - n, "message_count": 2} for n in range(80)]
            result = {"sessions": rows if params.get("profile") == "default" else []}
        elif method == "session.create":
            key = f"new{len(STORE)}"
            STORE[key] = []
            result = {"session_id": key, "stored_session_id": key}
        elif method == "session.resume":
            result = {"session_id": params["session_id"], "subscription_id": "s", "running": False, "messages_omitted": True}
        elif method == "approval.respond":
            assert params["execution_generation"] == 3
            ANSWERS[params["prompt_id"]].set_result(params["choice"])
            await event("approval.settled", {"prompt_id": params["prompt_id"]}, params["session_id"])
        elif method == "prompt.submit":
            asyncio.create_task(turn(params["session_id"], params["text"]))
        await ws.send_json({"jsonrpc": "2.0", "id": frame["id"], "result": result})
    return ws


async def log(_):
    return web.json_response(LOG)


app = web.Application()
app.router.add_get("/api/status", status)
app.router.add_post("/auth/password-login", login)
app.router.add_post("/api/auth/ws-ticket", ticket)
app.router.add_get("/api/sessions/{id}/messages", messages)
app.router.add_get("/api/ws", socket)
app.router.add_get("/log", log)
web.run_app(app, host="127.0.0.1", port=PORT, print=None)
