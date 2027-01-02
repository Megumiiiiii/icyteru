#!/usr/bin/env python3
"""Offline Hermes gateway for driving Icyteru without a live one.

Run: python3 mock_gateway.py 9231   (needs aiohttp; login demo / smoke)

Prompts pick a scenario: "approve" asks for approval, "clarify" asks a
question, "vault" asks to save a login, "slow" runs until it is steered or
interrupted, "drop" cuts the socket mid-reply, "lose" cuts it before the
prompt is confirmed, "connect" opens a connections card, "remote" makes other
chats ask things, anything else streams Markdown with a tool call.
GET /log returns every RPC method received.
"""
import asyncio
import base64
import contextlib
import datetime
import hashlib
import json
import os
import pathlib
import struct
import sys
import time
import zlib

from aiohttp import web

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 9231
LOG = []
TICKETS = set()
ANSWERS = {}
# Per session: the running turn's steers, and prompts waiting for it to end.
STEERS = {}
QUEUES = {}
RUNNING = set()
SEEN_INPUTS = []
UPLOADS = []
MODEL = {"model": "opencode/deepseek-v4.1-flash", "provider": "opencode-go"}
EFFORT = {}
DROP_SUBMIT = {"armed": False}
# Prompts of other chats, as the icyteru-push plugin lists them.
APPROVALS = []
CLARIFIES = []
CARD = {}
# Work beside the turn: background commands and running subagents.
REPLIES = {}
TITLES = {}
PINS = set()
BOOT = {"epoch": "satu"}
READ = set()
PROCESSES = []
AGENTS = []
INVENTORY = {"asked": 0}
SOCKETS = []


def card(**changes):
    CARD.update(changes, seq=CARD.get("seq", 0) + 1)
    return dict(CARD)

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


MEDIA = [
    {"row_id": 9001, "role": "user", "timestamp": 1766750040, "content": "@file:/w/memory.txt\n\n@image:/w/kotak.png\n\n- itu file hasil seret\n\n--- Attached Context ---\n\n@file:/w/memory.txt (42 tokens)\n```\ncpu: 8.1 MB\n```"},
    {"row_id": 9002, "role": "assistant", "timestamp": 1766750100, "content": "Ini hasilnya, lanjutan dari @session:default/long.\n\nMEDIA:/w/setup.exe\n\nMEDIA:/w/hilang.png\n\nMEDIA:/w/clip.mp4\n\nMEDIA:/w/tone.mp3\n\nSelesai."},
]
STORE = {"jadwal": [{"row_id": 1, "role": "user", "content": "Laporan", "timestamp": 1}, {"row_id": 2, "role": "assistant", "content": "CI hijau semua.", "timestamp": 2}], "long": history(150), "short": history(1) + MEDIA}
if os.environ.get("MOCK_ROWS"):
    # Rows of a real chat, to look at.
    STORE["short"] = json.loads(pathlib.Path(os.environ["MOCK_ROWS"]).read_text())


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


async def older(request):
    if TITLES.get("x5") == "gagal":
        return web.json_response({"detail": "busy"}, status=503)
    assert "cron" in request.query["exclude_sources"].split(",")
    if request.query["profile"] != "default":
        return web.json_response({"sessions": []})
    row = {"id": "tua", "title": "Obrolan paling tua", "source": "discord", "last_active": 1, "message_count": 3}
    row.update(title=TITLES.get("tua", row["title"]), pinned="tua" in PINS)
    return web.json_response({"sessions": [row] if request.query["offset"] == "0" else []})


async def revision(request):
    return web.json_response({"exists": True, "runtime_revision": 4, "runtime_generation": 3})


async def rename(request):
    body = await request.json()
    assert (body["expected_revision"], body["expected_generation"]) == (4, 3) and body["request_id"]
    if body["title"] == "sibuk":
        return web.json_response({"detail": "session_busy"}, status=409)
    TITLES[request.match_info["id"]] = body["title"]
    return web.json_response({"ok": True})


EVENTS = [{"at": 1000.5, "title": "Icyteru", "body": "Kabar lama", "session_id": "short", "kind": "reply"}]


async def events(request):
    return web.json_response({"events": [e for e in EVENTS if e["at"] > float(request.query.get("since", 0))], "threads": SHARED["rev"]})


SHARED = {"rev": 1, "links": {"dari-server": "short"}, "requests": []}


# The Hermes Kanban plugin's boards, as the app reads them: several boards per
# server, one `current`, a board picked with `?board=<slug>`.
KANBAN = {
    "current": "default",
    "columns": ["triage", "todo", "ready", "in_progress", "review", "blocked", "done"],
    "boards": {
        "default": {
            "name": "Default",
            "tasks": [
                {"id": "k1", "title": "Pilih kata dengan tahan pesan di HP", "body": "Tahan lalu gosok jari untuk meluaskan sorotan.", "status": "done", "assignee": "rin", "priority": 1, "latest_summary": "Sudah terkirim di 0.0.1.65", "comment_count": 2},
                {"id": "k2", "title": "Papan Kanban di aplikasi native", "body": "Baca dan ubah tugas dari plugin Kanban Hermes.", "status": "in_progress", "assignee": "rin", "priority": 2, "latest_summary": "Kolom dan kartu sudah tampil; UI dirapikan.", "comment_count": 4},
                {"id": "k3", "title": "Sinkronkan model tiap agen", "body": "Model profil lain kosong dari discovery.", "status": "review", "assignee": "megumii", "priority": 1, "latest_summary": "Menunggu cek di HP", "comment_count": 1},
                {"id": "k4", "title": "Notifikasi lampiran baru", "body": "", "status": "todo", "assignee": "", "priority": 0, "latest_summary": "", "comment_count": 0},
                {"id": "k5", "title": "Warna tema sesuai wallpaper", "body": "Ambil aksen dari gambar latar.", "status": "ready", "assignee": "megumii", "priority": 1, "latest_summary": "", "comment_count": 0},
                {"id": "k6", "title": "Hapus APK lama sekali", "body": "Kunci tanda tangan baru.", "status": "done", "assignee": "rin", "priority": 0, "latest_summary": "Selesai", "comment_count": 3},
                {"id": "k7", "title": "Koneksi latar Android 15", "body": "Dilewati dulu.", "status": "blocked", "assignee": "", "priority": 2, "latest_summary": "Butuh izin khusus Android 15", "comment_count": 5},
                {"id": "k8", "title": "Suara ketikan lebih keras", "body": "Belum diputuskan.", "status": "triage", "assignee": "", "priority": 0, "latest_summary": "", "comment_count": 0},
                {"id": "k9", "title": "Pintasan Ctrl+L untuk kutip", "body": "Kutip teks yang dipilih.", "status": "done", "assignee": "rin", "priority": 0, "latest_summary": "Ada di desktop", "comment_count": 0},
                {"id": "k10", "title": "Eksperimen tema lama", "body": "Diganti tema baru.", "status": "archived", "assignee": "rin", "priority": 0, "latest_summary": "Diarsipkan", "comment_count": 0},
            ],
            "comments": {
                "k2": [
                    {"author": "rin", "body": "Kolom dan kartu sudah tampil dari API plugin.", "created_at": 1735660800},
                    {"author": "megumii", "body": "UI-nya masih kaku, tolong bagusin.", "created_at": 1735664400},
                ],
            },
        },
        "tugas-rumah": {
            "name": "Tugas Rumah",
            "tasks": [
                {"id": "r1", "title": "Beli sayur", "body": "Pasar pagi.", "status": "todo", "assignee": "megumii", "priority": 1, "latest_summary": "", "comment_count": 0},
                {"id": "r2", "title": "Cuci motor", "body": "", "status": "done", "assignee": "", "priority": 0, "latest_summary": "Selesai", "comment_count": 0},
            ],
            "comments": {},
        },
    },
}


def _kb_pick(request):
    slug = request.query.get("board") or KANBAN["current"]
    board = KANBAN["boards"].get(slug)
    if board is None:
        return None, None
    return slug, board


def _kb_total(board):
    return sum(1 for t in board["tasks"] if t["status"] != "archived")


def _kb_task(board, task_id):
    for task in board["tasks"]:
        if task["id"] == task_id:
            return task
    return None


async def kanban_boards_get(_):
    boards = [
        {"slug": slug, "name": b["name"], "total": _kb_total(b), "is_current": slug == KANBAN["current"]}
        for slug, b in KANBAN["boards"].items()
    ]
    return web.json_response({"boards": boards, "current": KANBAN["current"]})


async def kanban_boards_create(request):
    body = await request.json()
    slug = body["slug"]
    if slug.lower() == "arsip":
        return web.json_response({"detail": "slug is reserved"}, status=400)
    if slug not in KANBAN["boards"]:
        KANBAN["boards"][slug] = {"name": body.get("name") or slug.replace("-", " ").title(), "tasks": [], "comments": {}}
    if body.get("switch"):
        KANBAN["current"] = slug
    return web.json_response({"board": {"slug": slug, "name": KANBAN["boards"][slug]["name"]}, "current": KANBAN["current"]}, status=201)


async def kanban_boards_switch(request):
    slug = request.match_info["slug"]
    if slug not in KANBAN["boards"]:
        return web.json_response({"detail": "not found"}, status=404)
    KANBAN["current"] = slug
    return web.json_response({"current": slug})


async def kanban_board(request):
    _, board = _kb_pick(request)
    if board is None:
        return web.json_response({"detail": "not found"}, status=404)
    names = list(KANBAN["columns"])
    if request.query.get("include_archived") in ("true", "1"):
        names.append("archived")
    cols = [{"name": name, "tasks": [dict(t) for t in board["tasks"] if t["status"] == name]} for name in names]
    return web.json_response({"columns": cols})


async def kanban_tasks(request):
    _, board = _kb_pick(request)
    if board is None:
        return web.json_response({"detail": "not found"}, status=404)
    body = await request.json()
    task = {"id": f"t{len(board['tasks']) + 1}", "title": body["title"], "body": body.get("body", ""), "status": "triage",
            "assignee": body.get("assignee", ""), "priority": body.get("priority", 0), "latest_summary": "", "comment_count": 0}
    board["tasks"].append(task)
    return web.json_response({"task": task}, status=201)


async def kanban_task_one(request):
    _, board = _kb_pick(request)
    if board is None:
        return web.json_response({"detail": "not found"}, status=404)
    task = _kb_task(board, request.match_info["id"])
    if task is None:
        return web.json_response({"detail": "not found"}, status=404)
    method = request.method
    if method == "GET":
        return web.json_response({"task": task, "comments": board["comments"].get(task["id"], [])})
    if method == "PATCH":
        body = await request.json()
        if "status" in body:
            task["status"] = body["status"]
        if "title" in body:
            task["title"] = body["title"]
        return web.json_response({"ok": True})
    if method == "DELETE":
        board["tasks"].remove(task)
        return web.json_response({"ok": True})
    return web.json_response({"detail": "bad"}, status=405)


async def kanban_comment(request):
    _, board = _kb_pick(request)
    if board is None:
        return web.json_response({"detail": "not found"}, status=404)
    task = _kb_task(board, request.match_info["id"])
    if task is None:
        return web.json_response({"detail": "not found"}, status=404)
    body = await request.json()
    board["comments"].setdefault(task["id"], []).append({"author": "megumii", "body": body["body"], "created_at": 1735668000})
    task["comment_count"] = task.get("comment_count", 0) + 1
    return web.json_response({"ok": True}, status=201)


async def shared(request):
    """The threads the server knows; `ask` stands in for the agent's tool."""
    action = request.match_info.get("action")
    if action is None:
        return web.json_response({**SHARED, "requests": [r for r in SHARED["requests"] if r["state"] == "waiting"]})
    body = await request.json()
    if action == "link":
        SHARED["links"].update(body["links"])
    elif action == "ask":
        SHARED["requests"].append({**body, "state": "waiting"})
    else:
        found = [r for r in SHARED["requests"] if r["id"] == body["id"] and r["state"] == ("waiting" if action == "take" else "taken")]
        if not found:
            return web.json_response({"detail": "gone"}, status=409)
        found[0].update(state="taken" if action == "take" else "done", **body)
        if body.get("thread"):
            SHARED["links"][body["thread"]] = found[0]["parent"]
    SHARED["rev"] += 1
    return web.json_response({"ok": True, "all": SHARED})


async def happen(request):
    """Lets a test make news: [[session, kind, body], ...]."""
    for session, kind, body in await request.json():
        title = "Icyteru" if kind == "reply" else "Approval needed"
        EVENTS.append({"at": EVENTS[-1]["at"] + 1, "title": title, "body": body, "session_id": session, "kind": kind})
    return web.json_response({"ok": True})


async def detail(request):
    known = {"long": ("default", "desktop", "Obrolan long"), "short": ("default", "local", "Obrolan short"), "anak": ("default", "subagent", "Subagent"), "rin1": ("rin", "telegram", "Chat Rin")}
    profile, source, title = known.get(request.match_info["id"], ("", "", ""))
    if profile != request.query.get("profile"):
        return web.json_response({"detail": "Session not found"}, status=404)
    return web.json_response({"id": request.match_info["id"], "source": source, "title": title, "message_count": 1234})


# Checked against the real gateway (gateway/session_*.py); anything else must fail here as it does there.
SERVED = set("""
approval.respond clarify.respond client.capabilities command.dispatch config.get config.set connection.respond
connectors.operation.status gateway.ping inbox.list inbox.read model.options onboarding.skip process.list
profiles.create profiles.configure profiles.get_asset profiles.set_asset profiles.list projects.create projects.list prompt.cancel prompt.receipt
prompt.replace_queued prompt.resume_queue prompt.steer_queued prompt.submit runtime.describe session.create
session.detach session.interrupt session.list session.mutate session.resume session.redirect session.steer slash.exec
pet.disable pet.gallery pet.info pet.info.meta pet.remove pet.scale pet.select pet.thumb
subagent.list image.attach_bytes file.attach session.context_breakdown
groups.list groups.capabilities groups.state groups.log groups.create groups.send groups.stop groups.disband
groups.rename groups.members.update groups.context groups.continue groups.approve groups.retry groups.discard groups.attachment.upload groups.attachment.download
""".split())

ROOMS = {}
GROUP_FIELDS = {
    "groups.capabilities": set(),
    "groups.list": {"limit", "offset"},
    "groups.state": {"room_id"},
    "groups.log": {"room_id", "since_seq", "limit"},
    "groups.create": {"room_id", "name", "members"},
    "groups.rename": {"room_id", "event_id", "name"},
    "groups.members.update": {"room_id", "event_id", "expected_revision", "members"},
    "groups.context": {"room_id", "event_id", "purpose", "notes", "routing", "lead_member_id"},
    "groups.disband": {"room_id", "cancel_id"},
    "groups.send": {"room_id", "event_id", "payload"},
    "groups.attachment.upload": {"room_id", "upload_id", "kind", "name", "mime", "data_base64"},
    "groups.attachment.download": {"room_id", "event_id", "attachment_id"},
    "groups.stop": {"room_id", "cancel_id"},
    "groups.continue": {"room_id", "discussion_event_id"},
    "groups.retry": {"room_id", "member_id", "task_id", "execution_generation"},
    "groups.discard": {"room_id", "member_id", "task_id", "execution_generation"},
    "groups.approve": {"room_id", "member_id", "task_id", "execution_generation", "request_id", "choice"},
}


def said(room, kind, actor, payload, event=None):
    log = ROOMS[room]["log"]
    log.append({"event_id": event or f"{room}-{len(log) + 1}", "seq": len(log) + 1, "kind": kind, "actor": actor, "payload": payload, "created_at": time.time()})
    ROOMS[room]["updated_at"] = time.time()


async def discuss(room, text, thread, talk):
    """Every member answers after the other, the way the real rooms do.

    "izin" asks for approval, "gagal" fails a turn and "batas" runs into the limit."""
    here = ROOMS[room]
    here["working"] = True
    gateway = {"kind": "gateway", "id": "g"}
    for member in list(here["members"]):
        name = member["member_id"]
        row = {"member_id": name, "status": "running", "round_index": 0, "thread_id": thread, "tool": "mcp__terminal"}
        here["activity"] = [row]
        await asyncio.sleep(1.2)
        action = {"member_id": name, "task_id": f"task-{name}", "execution_generation": 1}
        if "izin" in text and name != "default":
            ask = {"request_id": "ask-1", "command": "rm -rf build", "description": "Deletes the build folder", "choices": ["once", "deny"]}
            here["pending"] = [{**action, "kind": "approval", "request_id": "ask-1", "approval": ask}]
            while room in ROOMS and here["pending"] and here["working"]:
                await asyncio.sleep(0.1)
        if room not in ROOMS or not here["working"]:
            return
        if "gagal" in text and name != "default":
            here["pending"] = [{**action, "kind": "retry"}]
            said(room, "turn.failed", gateway, {"member_id": name, "reason_code": "rate_limited", "error": "x"})
            continue
        actor = {"kind": "member", "id": name}
        said(room, "message.member", actor, {"text": f"**{member['profile']}** di sini.\n\n- soal `{text}`\n- siap", "thread_id": thread})
    status = {"status": "bounded" if "batas" in text else "settled", "reason_code": "max_messages", "thread_id": thread, "discussion_event_id": talk}
    said(room, "room.activity", gateway, status)
    here["working"], here["activity"] = False, []


def group_call(method, params):
    assert set(params) - {"profile"} <= GROUP_FIELDS[method], (method, params)
    if method == "groups.capabilities":
        return {"driver": True, "seatable_profiles": ["default", "rin", "simpan"]}
    if method == "groups.list":
        shown = ("name", "members", "updated_at", "disbanded_at", "revision")
        return {"rooms": [{"room_id": key, **{k: room[k] for k in shown}} for key, room in ROOMS.items()], "next_offset": None}
    key = params["room_id"]
    if method == "groups.create":
        assert all(m["target"] == {"kind": "local", "profile": m["profile"]} for m in params["members"]) and len(params["members"]) >= 2
        about = {"purpose": "", "notes": "", "routing": "everyone", "lead_member_id": ""}
        ROOMS[key] = {"name": params["name"], "members": params["members"], "updated_at": time.time(), "disbanded_at": None, "revision": 1,
                      "log": [], "working": False, "activity": [], "pending": [], "files": {}, "about": about}
        said(key, "room.created", {"kind": "gateway", "id": "g"}, {})
        return {"room": {"room_id": key}}
    room = ROOMS[key]
    gateway = {"kind": "gateway", "id": "g"}
    if method == "groups.log":
        fresh = [e for e in room["log"] if e["seq"] > params["since_seq"]]
        # Short pages, so that reading on is tried as well.
        page = fresh[:3]
        return {"events": page, "cursor": page[-1]["seq"] if page else params["since_seq"], "has_more": len(fresh) > 3}
    if method == "groups.state":
        driver = {"running": True, "working": room["working"], "last_error": None, "member_activity": room["activity"], "pending_actions": room["pending"],
                  "max_rounds": 3, "max_continues": 5, "routing_modes": ["everyone", "lead", "auto"]}
        return {"room": {"room_id": key, "name": room["name"], "members": room["members"], "revision": room["revision"]}, "context": room["about"], "driver_status": driver}
    if method == "groups.send":
        payload = params["payload"]
        assert set(payload) <= {"text", "thread_id", "attachments"} and (payload["text"] or payload.get("attachments")), payload
        for file in payload.get("attachments", []):
            assert set(file) == {"attachment_id", "kind", "name", "mime", "size"} and file["attachment_id"] in room["files"], file
        said(key, "message.user", {"kind": "user", "id": "desktop"}, payload, params["event_id"])
        asyncio.get_running_loop().create_task(discuss(key, payload["text"], payload["thread_id"], params["event_id"]))
        return {"accepted": True}
    if method == "groups.stop":
        room["working"], room["activity"], room["pending"] = False, [], []
        said(key, "room.stop_requested", gateway, {"cancel_id": params["cancel_id"]})
        return {"cancelled": 1}
    if method in ("groups.approve", "groups.retry", "groups.discard"):
        kind = {"groups.approve": "approval", "groups.retry": "retry", "groups.discard": "discard"}[method]
        waiting = [a for a in room["pending"] if a["kind"] == kind and all(a[k] == params[k] for k in ("member_id", "task_id", "execution_generation"))]
        assert waiting, params
        if kind == "approval":
            assert params["request_id"] == waiting[0]["request_id"] and params["choice"] in ("once", "deny")
        room["pending"] = []
        return {"ok": True}
    if method == "groups.continue":
        talk = params["discussion_event_id"]
        assert any(e["event_id"] == talk and e["kind"] == "message.user" for e in room["log"]), talk
        said(key, "room.continued", gateway, {"discussion_event_id": talk, "thread_id": talk, "grant": 1})
        asyncio.get_running_loop().create_task(discuss(key, "lanjut", talk, talk))
        return {"continued": True}
    if method == "groups.members.update":
        assert params["expected_revision"] == room["revision"] and 2 <= len(params["members"]) <= 6
        room["members"] = params["members"]
        room["revision"] += 1
        said(key, "room.members_changed", gateway, {})
        return {"ok": True}
    if method == "groups.rename":
        room["name"] = params["name"]
        room["revision"] += 1
        said(key, "room.renamed", gateway, {})
        return {"room": {"room_id": key}}
    if method == "groups.context":
        assert params["routing"] != "lead" or any(m["member_id"] == params["lead_member_id"] for m in room["members"])
        room["about"] = {k: params[k] for k in ("purpose", "notes", "routing", "lead_member_id")}
        return {"ok": True}
    if method == "groups.attachment.upload":
        kept = {"attachment_id": f"f{len(room['files']) + 1}", "kind": params["kind"], "name": params["name"], "mime": params["mime"], "size": 1}
        room["files"][kept["attachment_id"]] = params["data_base64"]
        return {**kept, "room_id": key, "state": "staged"}
    if method == "groups.attachment.download":
        assert any(e["event_id"] == params["event_id"] for e in room["log"])
        return {"name": "x", "mime": "text/plain", "data_base64": room["files"][params["attachment_id"]]}
    del ROOMS[key]
    return {"ok": True}


PET = {"enabled": False, "slug": "", "scale": 0.33, "installed": {"dog"}}
if os.environ.get("ICYTERU_MOCK_PET"):
    PET.update(enabled=True, slug="linnea-2", installed={"dog", "linnea-2"})
PETS = {"boba": "Boba", "cat": "Boba Cat", "dog": "Dog", "linnea-2": "Linnea", **{f"pet-{i}": f"Pet {i}" for i in range(300)}}


def rgba(width, height, line):
    """A PNG with an alpha channel; `line` gives the bytes of a row."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = b"".join(b"\0" + line(y) for y in range(height))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)) \
        + chunk(b"IDAT", zlib.compress(rows, 1)) + chunk(b"IEND", b"")


def pet_sheet():
    """Six pictures in every one of the nine rows; ICYTERU_MOCK_PET names a real sheet."""
    if os.environ.get("ICYTERU_MOCK_PET"):
        return pathlib.Path(os.environ["ICYTERU_MOCK_PET"]).read_bytes()
    cells = [b"".join((b"\0" * 4 * 60 + bytes((row * 25, 120 + step * 20, 200, 255)) * 72 + b"\0" * 4 * 60) if step < 6 else b"\0" * 4 * 192
                      for step in range(8)) for row in range(9)]
    return rgba(1536, 1872, lambda y: cells[y // 208])


def pet_call(method, params):
    fields = {"pet.gallery": {"localOnly"}, "pet.select": {"slug"}, "pet.remove": {"slug"}, "pet.thumb": {"slug", "url"}, "pet.scale": {"scale"}}
    assert set(params) - {"profile"} <= fields.get(method, set()) and params["profile"], (method, params)
    if method == "pet.gallery":
        names = PET["installed"] if params.get("localOnly") else PETS
        pets = [{"slug": s, "displayName": PETS[s], "installed": s in PET["installed"], "spritesheetUrl": f"https://petdex.dev/{s}.webp"} for s in names]
        return {"enabled": PET["enabled"], "active": PET["slug"], "pets": pets}
    if method == "pet.thumb":
        return {"ok": True, "slug": params["slug"], "dataUri": "data:image/png;base64," + base64.b64encode(rgba(96, 104, lambda y: bytes((y, 120, 200, 255)) * 96)).decode()}
    if method == "pet.select":
        assert params["slug"] in PETS
        PET["installed"].add(params["slug"])
        PET.update(enabled=True, slug=params["slug"])
        return {"ok": True, "slug": params["slug"], "displayName": PETS[params["slug"]]}
    if method == "pet.remove":
        PET["installed"].discard(params["slug"])
        if PET["slug"] == params["slug"]:
            PET.update(enabled=False, slug="")
        return {"ok": True, "slug": params["slug"]}
    if method == "pet.disable":
        PET["enabled"] = False
        return {"ok": True}
    if method == "pet.scale":
        PET["scale"] = params["scale"]
        return {"ok": True, "scale": params["scale"]}
    if not PET["enabled"]:
        return {"enabled": False}
    meta = {"enabled": True, "slug": PET["slug"], "displayName": PETS[PET["slug"]], "scale": PET["scale"], "spritesheetRevision": PET["slug"]}
    if method == "pet.info":
        meta |= {"spritesheetBase64": base64.b64encode(pet_sheet()).decode(), "mime": "image/png",
                 "stateRows": ["idle", "running-right", "running-left", "waving", "jumping", "failed", "waiting", "running", "review"]}
    return meta


TEA = """Ini timernya:

```slint
// title: Tea Timer
import { Button, Slider } from "std-widgets.slint";

export component TeaTimer inherits Window {
    background: Look.background;
    property <int> total: 180;
    property <int> left: total;
    property <bool> running;

    function two(n: int) -> string { return n < 10 ? "0" + n : n; }

    Timer {
        interval: 1s;
        running: root.running;
        triggered => {
            root.left -= 1;
            if root.left <= 0 { root.running = false; }
        }
    }

    VerticalLayout {
        alignment: center;
        spacing: 18px;
        padding: 24px;
        Text { text: "Tea Timer"; color: Look.muted; font-size: 15px; horizontal-alignment: center; }
        Text {
            text: root.left <= 0 ? "Siap diminum" : two(floor(root.left / 60)) + ":" + two(mod(root.left, 60));
            color: root.left <= 0 ? Look.accent : Look.ink;
            font-size: 52px;
            font-weight: 700;
            horizontal-alignment: center;
        }
        Rectangle {
            height: 8px;
            border-radius: 4px;
            background: Look.line;
            Rectangle {
                x: 0px;
                width: parent.width * (1 - root.left / root.total);
                border-radius: 4px;
                background: Look.accent;
                animate width { duration: 300ms; }
            }
        }
        HorizontalLayout {
            alignment: center;
            spacing: 10px;
            for menit in [1, 3, 5]: Button { text: menit + " menit"; clicked => { root.running = false; root.total = menit * 60; root.left = menit * 60; } }
        }
        HorizontalLayout {
            alignment: center;
            spacing: 10px;
            Button { text: root.running ? "Jeda" : "Mulai"; primary: true; clicked => { root.running = !root.running; } }
            Button { text: "Ulang"; clicked => { root.running = false; root.left = root.total; } }
        }
    }
}
```

Klik **Mulai** ya.
"""

ARTIFACTS = """Ini alurnya:

```mermaid
---
title: Alur pesan
---
flowchart TD
  A[Pesan masuk] --> B{Ada HTML?}
  B -- ya --> C[Buka di browser]
  B -- tidak --> D[Gambar di panel]
  C --> E((Selesai))
  D --> E
```

```mermaid
ini bukan diagram
```

Gambarnya, dua kali:

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 120"><title>Matahari</title><rect width="200" height="120" fill="#203050"/><circle cx="100" cy="60" r="30" fill="#ffcc55"/></svg>
```

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 120"><title>Matahari</title><rect width="200" height="120" fill="#502030"/><circle cx="100" cy="60" r="45" fill="#ffcc55"/></svg>
```

Halamannya:

```html
<title>Tea Timer</title>
<button onclick="alert(1)">Mulai</button>
<script>
const menit = 3;
</script>
```

Dan rencananya:

````markdown
# Rencana

Panel samping dibuat **bertahap**.

- satu
- dua

## Tabel

| Tab | Isi |
|---|---|
| Files | folder |
| Changes | diff |
````
"""

MADE, FOLDERS, PINNED = [], set(), {}


async def mkdir(request):
    path = (await request.json())["path"]
    if path.startswith("/root"):
        return web.json_response({"detail": "Directory is not writable"}, status=403)
    FOLDERS.add(path)
    return web.json_response({"ok": True, "path": path})


AGENTS = []
PLACES = {"short": "/home/u/repo-lepas"}


def place(key):
    path = PLACES.get(key, "/home/u")
    name = path.rsplit("/", 1)[1]
    name = next((p["name"] for p in MADE if p["primary_path"] == path), name)
    known = name in ("kirame", "evmlp") or any(p["name"] == name for p in MADE)
    return {"cwd": path, "branch": "" if name == "u" else "main", "project": {"name": name, "primary_path": path} if known else None}


async def jobs(request):
    soon = datetime.datetime.now(datetime.timezone.utc) + datetime.timedelta(minutes=9)
    rows = [{"id": f"p{i}", "name": f"Lama {i}", "schedule_display": "every 30m", "enabled": False, "state": "paused"} for i in range(3)]
    rows += [{"id": "pagi", "name": "Laporan pagi", "schedule_display": "0 7 * * *", "enabled": True, "state": "scheduled",
              "next_run_at": (soon + datetime.timedelta(days=1)).isoformat(), "last_status": "error"},
             {"id": "cek", "name": "Cek pm2", "schedule_display": "every 10m", "enabled": True, "last_status": "ok",
              "state": "running" if "cek" in READ else "scheduled", "next_run_at": soon.isoformat()}]
    return web.json_response(rows)


async def wiki(request):
    # The profile of the plugin's host, and the one that is asked for.
    assert request.query["profile"] == "default"
    real = os.environ.get("MOCK_WIKI")
    if real:
        return web.json_response(json.loads(pathlib.Path(real).read_text()))
    if request.query["wiki_profile"] != "default":
        return web.json_response({"detail": "The session wiki for that profile has not been generated yet."}, status=404)
    return web.json_response({
        "generated": "2026-12-28T10:15:40",
        "titles": [{"title": "Obrolan short", "sessions": 1, "msgs": 3, "last": 5, "ids": ["short"]},
                   {"title": "Obrolan lama sekali", "sessions": 1, "msgs": 3, "last": 5, "ids": ["kuno"]}],
        "terms": [{"term": "rust", "sessions": 1, "hits": 2, "msgs": [{"t": "Obrolan short", "sid": "short", "x": "pakai rust aja"}]}],
        "days": [{"date": "2026-12-28", "count": 1, "sessions": ["Obrolan short"], "items": [{"sid": "short", "t": "Obrolan short", "ts": 1798390000, "x": "gas"}]}],
        "recent": [{"id": "short", "title": "Obrolan short", "source": "local", "model": "glm-5", "msgs": 3, "start": 1, "last": 1798390000}],
        "memory": {"MEMORY.md": "Disk **penuh** kalau target bengkak.\n§\nPakai `cargo clean`.", "USER.md": "Suka osu!"}})


async def roster(request):
    # As the real one: only here does every profile have its model.
    return web.json_response({"profiles": [{"name": "default", "model": "opencode/deepseek-v4.1-flash"}, {"name": "rin", "model": "refuseless/rin-model"}]})


async def soul(request):
    return web.json_response({"content": f"# {request.match_info['name']}\n\n- Ceria\n- Jujur", "exists": True})


async def skills(_):
    return web.json_response([
        {"name": f"skill-{i:02}", "description": f"Use when nomor {i} dibutuhkan.", "category": "software-development", "enabled": i != 3} for i in range(40)])


async def skill(request):
    name = request.query["name"]
    if name == "skill-05":
        return web.json_response({"detail": "Skill 'skill-05' has no SKILL.md."}, status=404)
    real = os.environ.get("MOCK_SKILL")
    if real:
        return web.json_response({"name": name, "path": real, "content": pathlib.Path(real).read_text()})
    return web.json_response({"name": name, "path": "/x", "content": f"---\nname: {name}\n---\n\n# Isi {name}\n\n1. Baca\n2. Kerjakan\n\n```bash\ncargo test\n```\n"})


async def trigger(request):
    READ.add(request.match_info["id"])
    return web.json_response({"ok": True})


async def pin(request):
    body = await request.json()
    (PINS.add if body["pinned"] else PINS.discard)(body["session_id"])
    return web.json_response({"ok": True})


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
        # The app may have left in the middle of a turn.
        with contextlib.suppress(ConnectionResetError):
            await ws.send_json({"jsonrpc": "2.0", "method": "event", "params": {
                "type": kind, "session_id": session, "execution_generation": 3, "payload": payload}})

    async def turn(session, text):
        rows = STORE.setdefault(session, [])
        rows.append({"role": "user", "content": text, "timestamp": time.time(),
                     "display_metadata": json.dumps({"reply_to": REPLIES.pop(session, None)})})
        RUNNING.add(session)
        STEERS[session] = asyncio.Queue()
        await event("session.info", {"running": True}, session)
        await event("thinking.delta", {"text": "(´_`) mulling..."}, session)
        await asyncio.sleep(0.5)
        if text == "approve":
            await event("approval.request", {"prompt_id": "p1", "command": "rm -rf /tmp/demo", "choices": ["once", "session", "deny"]}, session)
            ANSWERS["p1"] = asyncio.get_running_loop().create_future()
            # The gateway lists a chat's own prompt here as well.
            APPROVALS.append({"session_key": "agent:main:local:dm:x", "request_id": "p1", "command": "rm -rf /tmp/demo"})
            answer = "Pilihan: " + await ANSWERS["p1"]
        elif text == "clarify":
            await ws.send_json({"jsonrpc": "2.0", "id": "srv-1", "method": "clarify", "params": {
                "session_id": session, "questions": [{"qid": "q1", "question": "Mau yang mana?", "choices": ["Mawar", "Melati"]}]}})
            ANSWERS["srv-1"] = asyncio.get_running_loop().create_future()
            answer = "Jawaban: " + json.dumps(await ANSWERS["srv-1"])
        elif text == "vault":
            await ws.send_json({"jsonrpc": "2.0", "id": "srv-2", "method": "vault.save_login", "params": {"site": "contoh.id", "origin": "https://contoh.id"}})
            ANSWERS["srv-2"] = asyncio.get_running_loop().create_future()
            login = json.loads((await ANSWERS["srv-2"])["value"])
            answer = f"Tersimpan: {login['identifier']} ({len(login['password'])} huruf)"
        elif text == "connect":
            ANSWERS["card"] = asyncio.get_running_loop().create_future()
            await event("connection.request", card(op_id="op1", settled=False, targets=[
                {"name": "gmail", "kind": "connector", "action": "connect", "state": "pending", "connect_url": "https://example.com/oauth", "detail": "Baca dan kirim email"},
                {"name": "cuaca", "kind": "mcp", "action": "install", "state": "pending", "required_env": [{"name": "API_KEY", "prompt": "Kunci API", "secret": True}]},
            ]), session)
            answer = "Koneksi: " + await ANSWERS["card"]
        elif text == "remote":
            APPROVALS.append({"session_key": "agent:main:telegram:dm:1", "request_id": "r1", "command": "rm -rf /tmp/♡", "description": "Hapus folder", "allow_session": True, "allow_permanent": False, "smart_denied": False})
            CLARIFIES.append({"clarify_id": "c1", "session_key": "agent:main:discord:1", "question": "Warna apa?", "choices": ["Merah", "Biru"], "multi_select": False})
            answer = "Ada yang menunggu"
        elif text == "think":
            for step in range(3):
                thought = f"Langkah {step + 1}: aku cek dulu berkasnya, baru aku putuskan. " * 6
                for start in range(0, len(thought), 24):
                    await event("reasoning.delta", {"text": thought[start:start + 24], "offset": start}, session)
                    await asyncio.sleep(0.03)
                name, args, result = [
                    ("terminal", {"command": "ls -la ~/icyteru/native/src"}, {"output": "app.rs\nrows.rs", "exit_code": 0}),
                    ("read_file", {"path": "/w/native/src/rows.rs", "offset": 40}, {"content": "40|fn main() {}"}),
                    ("patch", {"path": "/w/native/src/rows.rs"}, {"success": True, "diff": "--- a\n+++ b\n@@ -1 +1,2 @@\n-lama\n+baru\n+lagi"}),
                ][step]
                await event("tool.start", {"tool_id": f"h{step}", "name": name, "args": args}, session)
                await asyncio.sleep(1.5)
                await event("tool.complete", {"tool_id": f"h{step}", "name": name, "result": json.dumps(result)}, session)
                rows.append({"role": "assistant", "content": "", "reasoning_content": thought.strip(), "timestamp": time.time() - 1.5,
                             "tool_calls": [{"id": f"h{step}", "function": {"name": name, "arguments": json.dumps(args)}}]})
                rows.append({"role": "tool", "tool_call_id": f"h{step}", "content": json.dumps(result), "timestamp": time.time()})
            answer = "Sudah selesai, semuanya aman."
        elif text.startswith("@session:default/") and "utas" in text:
            await asyncio.sleep(3)
            answer = "**Laporan:** utasnya beres.\n\n1. Satu\n2. Dua"
        elif text == "tugas":
            rows.append({"role": "user", "display_kind": "steer", "timestamp": time.time(), "content":
                         "[OUT-OF-BAND USER MESSAGE x]\n[IMPORTANT: Background process proc_1 completed normally (exit code 0).\n"
                         "Command: export A=1; npm test\nOutput:\nok\n]\n\n[INTERNAL NOTIFICATION — x]\n\nudah kah?\n[/OUT-OF-BAND USER MESSAGE]"})
            answer = "Udah."
        elif text == "preamble":
            # Claude's way: the words before a call come as a second thought.
            for step, said in enumerate(("Aku cek dulu berkasnya.", "Ketemu, sekarang aku perbaiki.")):
                first, second = f"I should look at file {step}.\n\nThen decide.\n\n", said + "\n\n"
                for part in (first, second):
                    await event("reasoning.delta", {"text": part}, session)
                call = {"id": f"p{step}", "function": {"name": "terminal", "arguments": json.dumps({"command": f"ls {step}"})}}
                await event("tool.start", {"tool_id": f"p{step}", "name": "terminal", "args": {"command": f"ls {step}"}}, session)
                rows.append({"role": "assistant", "content": "", "reasoning_content": "\n\n".join([first, second, first, second]),
                             "timestamp": time.time(), "tool_calls": [call]})
                await asyncio.sleep(2.5)
                await event("tool.complete", {"tool_id": f"p{step}", "name": "terminal", "result": "ok"}, session)
                rows.append({"role": "tool", "tool_call_id": f"p{step}", "content": "ok", "timestamp": time.time()})
            answer = "Beres semua."
        elif text in ("steps", "steps done"):
            for step in range(14):
                await event("reasoning.delta", {"text": f"Langkah {step + 1}: cek berkas berikutnya."}, session)
                command = f"cd ~/icyteru/native && cargo test --lib 2>&1 | grep -E 'ok|FAILED' # {step}\nfor i in 1 2 3; do echo \"$i\"; done"
                lines = "\n".join(f"test rows::tests::nomor_{n} ... {'ok' if n % 7 else 'FAILED'}" for n in range(step * 3 + 1))
                await event("tool.start", {"tool_id": f"s{step}", "name": "terminal", "args": {"command": command}}, session)
                await asyncio.sleep(0.05)
                await event("tool.complete", {"tool_id": f"s{step}", "name": "terminal", "result": json.dumps({"output": lines, "exit_code": step % 2})}, session)
                rows.append({"role": "assistant", "content": "", "reasoning_content": f"Langkah {step + 1}: cek berkas berikutnya.", "timestamp": time.time(),
                             "tool_calls": [{"id": f"s{step}", "function": {"name": "terminal", "arguments": json.dumps({"command": command})}}]})
                rows.append({"role": "tool", "tool_call_id": f"s{step}", "content": json.dumps({"output": lines, "exit_code": step % 2}), "timestamp": time.time()})
            if text == "steps":
                await event("tool.start", {"tool_id": "s99", "name": "terminal", "args": {"command": "sleep 20"}}, session)
                await asyncio.sleep(20)
                await event("tool.complete", {"tool_id": "s99", "name": "terminal", "result": "ok"}, session)
            answer = "Sudah selesai, semuanya aman."
        elif text == "kabar":
            await event("notification.show", {"text": "⚠ Low disk (9.4 GB free) · /autoprune on|off|later", "level": "warn", "kind": "sticky", "ttl_ms": None,
                                              "key": "sessions.auto_prune", "id": "sessions.auto_prune",
                                              "detail": "Low disk space: 9.4 GB free of 95.8 GB. Your session history (state.db) uses 1.1 GB.\nAuto-prune is off."}, session)
            answer = "Sudah dikabari."
        elif text == "pulih":
            await event("notification.clear", {"key": "sessions.auto_prune"}, session)
            answer = "Sudah pulih."
        elif text == "restart":
            BOOT["epoch"] = "dua"
            RUNNING.discard(session)
            await ws.close()
            return
        elif text == "tall":
            # A last row that is taller than the window, while the turn goes on.
            todos = [{"id": f"t{n}", "content": f"Langkah nomor {n}", "status": "completed" if n < 20 else "pending"} for n in range(34)]
            await event("tool.start", {"tool_id": "m0", "name": "todo_list", "args": {"todos": todos}}, session)
            await asyncio.sleep(0.1)
            await event("tool.complete", {"tool_id": "m0", "name": "todo_list", "result": json.dumps({"todos": todos})}, session)
            rows.append({"role": "assistant", "content": "", "timestamp": time.time(),
                         "tool_calls": [{"id": "m0", "function": {"name": "todo_list", "arguments": json.dumps({"todos": todos})}}]})
            rows.append({"role": "tool", "tool_call_id": "m0", "content": json.dumps({"todos": todos}), "timestamp": time.time()})
            await asyncio.sleep(25)
            answer = "Selesai."
        elif text == "team":
            todos = [{"id": "a", "content": "Cari penyebab scroll yang loncat", "status": "completed"},
                     {"id": "b", "content": "Benerin pil grup dan blok Input/Output", "status": "in_progress"},
                     {"id": "c", "content": "Build dan kirim installer", "status": "pending"},
                     {"id": "b1", "content": "Warna sintaks", "status": "completed", "parent": "b"},
                     {"id": "b2", "content": "Kartu subagent dan background task dengan judul yang cukup panjang sampai harus turun ke baris kedua supaya kelihatan rapi atau tidak", "status": "pending", "parent": "b"}]
            goals = ["Riset harga tiket Jakarta ke Tokyo bulan depan", "Cek log gateway"]
            call = {"tasks": [{"goal": goal} for goal in goals]}
            sent = {"status": "dispatched", "goals": goals, "subagent_ids": ["sa-0", "sa-1"]}
            AGENTS[:] = [{"subagent_id": "sa-0", "goal": goals[0], "status": "running", "last_tool": "web_search", "tool_count": 4, "model": "opencode/glm-5", "started_at": time.time()}]
            PROCESSES[:] = [{"session_id": "p1", "command": "cd ~/icyteru && cargo build --release 2>&1 | tail -3 && echo selesai semuanya", "status": "running", "pid": 4242, "started_epoch": time.time(), "output_preview": "Compiling slint\nCompiling icyteru"},
                            {"session_id": "p2", "command": "npm test", "status": "exited", "exit_code": 1, "started_epoch": time.time(), "output_preview": "2 failed"},
                            {"session_id": "p0", "command": "lama", "status": "exited", "exit_code": 0, "started_epoch": 5}]
            for step, (name, args, result) in enumerate([("todo_list", {"todos": todos[1:2], "merge": True}, {"todos": todos}), ("delegate_task", call, sent)]):
                await event("tool.start", {"tool_id": f"m{step}", "name": name, "args": args}, session)
                await asyncio.sleep(0.1)
                await event("tool.complete", {"tool_id": f"m{step}", "name": name, "result": json.dumps(result)}, session)
                rows.append({"role": "assistant", "content": "", "timestamp": time.time(),
                             "tool_calls": [{"id": f"m{step}", "function": {"name": name, "arguments": json.dumps(args)}}]})
                rows.append({"role": "tool", "tool_call_id": f"m{step}", "content": json.dumps(result), "timestamp": time.time()})
            await asyncio.sleep(3)
            answer = "Dua subagent lagi jalan.\n\n| Bulan | RAM | CPU |\n|---|---|---|\n| Jan | 120 | 40 |\n| Feb | 80 | 35 |\n| Mar | 38 | 12 |\n\nLihat https://slint.dev/docs?x=1 dan https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        elif text in ("slow", "stuck"):
            # Claude's calls are announced under another name; a retry can leave one that never runs.
            await event("tool.generating", {"name": "mcp__terminal"}, session)
            if text == "stuck":
                await event("tool.generating", {"name": "read_file"}, session)
            await event("tool.start", {"tool_id": "t0", "name": "terminal", "args": {"command": "sleep 60"}}, session)
            word = await STEERS[session].get()
            await asyncio.sleep(1.5)
            await event("tool.complete", {"tool_id": "t0", "name": "terminal", "result": "ok"}, session)
            if word not in ("berhenti", "diganti"):
                rows.append({"role": "user", "display_kind": "steer", "timestamp": time.time(),
                             "content": f"[OUT-OF-BAND USER MESSAGE x]\n{word}\n[/OUT-OF-BAND USER MESSAGE]"})
            if text == "stuck":
                await asyncio.sleep(6)
            answer = "Diarahkan: " + word
        else:
            await event("tool.start", {"tool_id": "t1", "name": "terminal", "args": {"command": "free -h"}}, session)
            await asyncio.sleep(0.4)
            await event("tool.complete", {"tool_id": "t1", "name": "terminal", "result": "ok"}, session)
            if text.startswith("buka "):
                await event("preview.open", {"url": text[5:], "label": ""}, session)
            answer = {"artefak": ARTIFACTS, "teh": TEA, "rusak": TEA.replace("font-weight", "font-berat")}.get(text, REPLY)
        offset = 0
        for start in range(0, len(answer), 12):
            chunk = answer[start:start + 12]
            await event("message.delta", {"text": chunk, "turn_id": "x", "segment": 0, "offset": offset}, session)
            offset += len(chunk.encode("utf-16-le")) // 2
            await asyncio.sleep(0.02)
            if text == "drop" and start > 120:
                await ws.close()
                RUNNING.discard(session)
                rows.append({"role": "assistant", "content": answer, "timestamp": time.time()})
                return
        rows.append({"role": "assistant", "content": answer, "timestamp": time.time()})
        await event("session.usage", {"usage": {"avg_tps": 41.6}}, session)
        await event("message.complete", {"text": answer}, session)
        if text == "kabar":
            await event("review.summary", {"text": "💾 Self-improvement review: Skill 'icyteru-app' updated: native build notes"}, session)
        RUNNING.discard(session)
        await event("session.info", {"running": False}, session)
        waiting = QUEUES.get(session, [])
        if waiting:
            entry = waiting.pop(0)
            asyncio.create_task(turn(session, entry["text"]))

    SOCKETS.append(event)
    await event("gateway.ready", {"replay_epoch": BOOT["epoch"]})
    async for message in ws:
        frame = json.loads(message.data)
        if "method" not in frame:
            ANSWERS[frame["id"]].set_result(frame["result"])
            continue
        method, params = frame["method"], frame.get("params", {})
        LOG.append(method)
        if method not in SERVED:
            message = f"unknown method: {method} — not available on this Hermes backend"
            await ws.send_json({"jsonrpc": "2.0", "id": frame["id"], "error": {"code": -32601, "message": message}})
            continue
        result = {}
        if method == "profiles.list":
            result = {"profiles": [{"name": "simpan", "display_name": "Simpanan", "ui_meta": {"hermes-bots": {"hidden": True}}}, {"name": "default", "display_name": "Ineffa", "model": "opencode/deepseek-v4.1-flash"}, {"name": "rin", "display_name": "Rin"}] + AGENTS}
        elif method == "profiles.create":
            assert set(params) == {"name", "description", "clone_from", "soul", "no_skills", "share_auth", "mirror_credentials"}, params
            assert params["clone_from"] or params["soul"].startswith("# "), params
            assert not (params["clone_from"] and params["no_skills"]), params
            AGENTS.append({"name": params["name"]})
            result = {"ok": True, "warnings": ["No key for the model yet."] if params["clone_from"] is None else []}
        elif method == "profiles.configure" and any(a["name"] == params["name"] for a in AGENTS):
            look = params["ui_meta"]["hermes-bots"]
            next(a for a in AGENTS if a["name"] == params["name"]).update(display_name=look["title"], ui_meta={"hermes-bots": look})
        elif method == "profiles.configure":
            assert set(params["ui_meta"]) == {"hermes-bots"}
            if "title" in params["ui_meta"]["hermes-bots"]:
                # Everything else that is stored has to come along.
                assert params["ui_meta"]["hermes-bots"].get("pinned") == PINNED.get(params["name"]), params
            PINNED[params["name"]] = params["ui_meta"]["hermes-bots"].get("pinned")
            if params["name"] == "simpan":
                assert params["ui_meta"]["hermes-bots"] == {"hidden": False}
        elif method == "profiles.set_asset":
            assert set(params) == {"name", "asset", "data"} or params == {"name": params["name"], "asset": "avatar", "clear": True}, set(params)
            if "data" in params:
                blob = base64.b64decode(params["data"].removeprefix("data:image/png;base64,"), validate=True)
                assert blob[:4] == b"\x89PNG" and len(blob) <= 2_000_000
            result = {"ok": True}
        elif method == "profiles.get_asset":
            found = params["name"] == "default"
            result = {"found": found, "data": "data:image/png;base64," + base64.b64encode(png(300, 200)).decode() if found else None}
        elif method == "inbox.list":
            result = {"items": [{"session_id": "jadwal", "job_id": "j", "job_name": "Laporan pagi", "delivered_at": time.time() - 7200,
                                 "preview": "Tiga PR menunggu,\nCI hijau semua.", "unread": "jadwal" not in READ, "running": False}]}
        elif method == "inbox.read":
            (READ.add if params["read"] else READ.discard)(params["session_id"])
        elif method == "runtime.describe":
            result = {"session_create": {"sources": ["gui", "tui"], "parameters": ["source", "request_id", "client", "cwd", "cwd_explicit", "model", "provider", "title"]}}
        elif method == "session.list":
            rows = [{"id": key, "title": f"Obrolan {key}", "source": "gui", "model": "opencode/deepseek-v4.1-flash",
                     "last_active": value[-1]["timestamp"] if value and key.startswith("new") else 100, "running": key in RUNNING, "message_count": len(value)} for key, value in STORE.items() if key != "jadwal"]
            rows += [{"id": f"x{n}", "title": f"Sesi lama {n}", "source": "telegram", "last_active": 90 - n, "message_count": 2} for n in range(80)]
            rows.append({"id": "jadwal", "title": "Laporan pagi", "source": "cron", "last_active": 200, "message_count": 5})
            for row in rows:
                row.update(title=TITLES.get(row["id"], row["title"]), pinned=row["id"] in PINS)
            result = {"sessions": rows if params.get("profile") == "default" else []}
        elif method.startswith("pet."):
            result = pet_call(method, params)
        elif method.startswith("groups."):
            if method == "groups.members.update" and params["expected_revision"] != ROOMS[params["room_id"]]["revision"]:
                await ws.send_json({"jsonrpc": "2.0", "id": frame["id"], "error": {"code": 4090, "message": "The group changed in the meantime"}})
                continue
            result = group_call(method, params)
        elif method == "session.context_breakdown":
            assert set(params) <= {"session_id", "profile"}
            result = {"context_used": 509518 + len(STORE.get(params["session_id"], [])), "context_max": 1000000, "context_percent": 51,
                      "context_estimated": True,
                      "categories": [
                          {"id": "system_prompt", "label": "System prompt", "tokens": 6600},
                          {"id": "tool_definitions", "label": "Tool definitions", "tokens": 28000},
                          {"id": "skills", "label": "Skills", "tokens": 2100},
                          {"id": "subagent_definitions", "label": "Subagent definitions", "tokens": 1300},
                          {"id": "conversation", "label": "Conversation", "tokens": 471000},
                      ],
                      "prompt_cache": {"guaranteed_until": time.time() + 290, "estimated_until": None}}
        elif method == "session.create":
            # A title would open the chat that has it, and a parent is refused.
            assert set(params) <= {"source", "request_id", "client", "cwd", "cwd_explicit", "model", "provider", "profile"}, params
            key = f"new{len(STORE)}"
            STORE[key] = []
            assert bool(params.get("cwd")) == bool(params.get("cwd_explicit"))
            PLACES[key] = params.get("cwd", "/home/u")
            result = {"session_id": key, "stored_session_id": key}
        elif method == "session.resume":
            result = {"session_id": params["session_id"], "subscription_id": "s", "running": params["session_id"] in RUNNING, "messages_omitted": True,
                      "execution_generation": 3, "revision": 1, "info": {**place(params["session_id"]), "model": "deepseek-v4.1-flash", "provider": "opencode"}}
        elif method == "projects.list":
            result = {"active_id": None, "projects": [
                {"id": f"p{n}", "name": name, "primary_path": f"/home/u/{name}", "archived": name == "lama", "agents": agents}
                for n, (name, agents) in enumerate([("kirame", ["default"]), ("evmlp", []), ("lama", []), ("rahasia", ["rin"])])] + MADE}
        elif method == "projects.create":
            path, = params["folders"]
            assert path in FOLDERS, "the folder comes first"
            if path == "/home/u/evmlp":
                await ws.send_json({"jsonrpc": "2.0", "id": frame["id"], "error": {"code": 5063, "message": "folder already belongs to project 'evmlp' (p1)"}})
                continue
            MADE.append({"id": "baru", "name": params["name"], "primary_path": path, "agents": [params["profile"]]})
            result = {"project": MADE[-1]}
        elif method == "session.mutate" and params["operation"] == "branch":
            assert params["expected_revision"] == 1 and params["expected_generation"] == 3 and params["payload"] == {}
            key = f"new{len(STORE)}"
            STORE[key] = list(STORE[params["session_id"]])
            TITLES[key] = "Cabang"
            result = {"branched_session_id": key, "copied_messages": len(STORE[key])}
        elif method == "session.mutate" and params["operation"] == "workspace":
            assert params["expected_revision"] == 1 and params["expected_generation"] == 3 and params["request_id"]
            PLACES[params["session_id"]] = params["payload"]["cwd"]
            result = {"status": "ok"}
            await event("session.info", place(params["session_id"]), params["session_id"])
        elif method == "approval.respond":
            assert params["execution_generation"] == 3 and "reason" not in params
            APPROVALS[:] = [a for a in APPROVALS if a["request_id"] != params["prompt_id"]]
            ANSWERS[params["prompt_id"]].set_result(params["choice"])
            await event("approval.settled", {"prompt_id": params["prompt_id"]}, params["session_id"])
        elif method == "connection.respond":
            assert params["op_id"] == "op1" and params["owner"]["type"] == "session"
            for change in params["result"]["targets"]:
                target = next(t for t in CARD["targets"] if t["name"] == change["name"])
                assert change["status"] == "skipped" or change["env"] == {"API_KEY": "kunci"}
                target.update(state="skipped" if change["status"] == "skipped" else "connected", resolved=True)
            await event("connection.update", card(), params["owner"]["session_id"])
            if params["result"]["settled_by"] == "continue":
                ANSWERS["card"].set_result(", ".join(t["state"] for t in CARD["targets"]))
        elif method == "connectors.operation.status":
            result = dict(CARD)
        elif method == "prompt.submit":
            session, text = params["session_id"], params["text"]
            REPLIES[session] = params.get("reply_to")
            if text == "lose" and not DROP_SUBMIT["armed"]:
                # The prompt was taken, but its confirmation never arrives.
                DROP_SUBMIT["armed"] = True
                SEEN_INPUTS.append(params["input_id"])
                await ws.close()
                continue
            repeated = params["input_id"] in SEEN_INPUTS
            SEEN_INPUTS.append(params["input_id"])
            if params.get("queued") and session in RUNNING:
                entry = {"id": f"q{len(SEEN_INPUTS)}", "text": text}
                QUEUES.setdefault(session, []).append(entry)
                result = {"status": "queued", "admission_id": entry["id"]}
            else:
                if params.get("interrupt_admission_id"):
                    STEERS[session].put_nowait("diganti")
                    await asyncio.sleep(0.3)
                if text == "lose":
                    text = "lose (dobel)" if not repeated else "sekali saja"
                asyncio.create_task(turn(session, text))
                result = {"status": "started", "admission_id": f"a{len(SEEN_INPUTS)}"}
        elif method in ("image.attach_bytes", "file.attach"):
            name = params.get("filename") or params["name"]
            UPLOADS.append(name)
            result = {"attached": True, "path": f"/w/{name}"} if "filename" in params else {"attached": True, "ref_text": f"@file:/w/{name}"}
        elif method in ("session.steer", "session.redirect"):
            if params["session_id"] not in RUNNING:
                result = {"status": "rejected"}
            elif params["execution_generation"] != 3:
                await ws.send_json({"jsonrpc": "2.0", "id": frame["id"], "error": {"code": 1, "message": "stale_generation"}})
                continue
            else:
                STEERS[params["session_id"]].put_nowait(params["text"])
                result = {"status": "queued"}
        elif method == "session.interrupt":
            if params["session_id"] in RUNNING:
                STEERS[params["session_id"]].put_nowait("berhenti")
        elif method in ("prompt.receipt", "prompt.cancel", "prompt.replace_queued", "prompt.steer_queued"):
            waiting = QUEUES.get(params["session_id"], [])
            entry = next((e for e in waiting if e["id"] == params["admission_id"]), None)
            if method == "prompt.receipt":
                result = {"status": "queued" if entry else "started"}
            elif entry is None:
                result = {"status": "started"}
            else:
                waiting.remove(entry)
                if method == "prompt.cancel":
                    result = {"status": "terminal", "outcome": "cancelled"}
                elif method == "prompt.steer_queued":
                    STEERS[params["session_id"]].put_nowait(entry["text"])
                    result = {"status": "queued"}
                else:
                    entry = {"id": entry["id"] + "e", "text": params["text"]}
                    waiting.append(entry)
                    result = {"status": "queued", "admission_id": entry["id"]}
        elif method == "session.mutate" and params["operation"] == "compress":
            STORE[params["session_id"]] = [{"role": "assistant", "content": "Ringkasan obrolan", "timestamp": 1}]
            result = {"summary": {"headline": "compressed 40 -> 1 messages"}}
        elif method == "session.mutate" and params["operation"] == "model":
            pick = params["payload"]
            if pick["model"] == "mahal" and pick.get("confirm") != "tok":
                result = {"status": "confirmation_required", "confirm": "tok", "confirm_message": "Model ini mahal."}
            elif pick["model"] == "wait" and pick.get("confirm") != "tok2":
                # A pick during a running turn is deferred; its boundary then asks for confirmation
                # as a session.updated event, not as the mutate reply.
                result = {"status": "deferred", "model": "wait", "session_id": params["session_id"],
                          "revision": 7, "execution_generation": 3}
                async def ask():
                    await asyncio.sleep(0.3)
                    await event("session.updated", {
                        "status": "confirmation_required", "confirm_required": True, "confirm": "tok2",
                        "confirm_message": "Model ini menunggu.", "target_model": "wait",
                        "target_provider": "anthropic", "warnings": [],
                        "payload": {"model": "wait", "provider": "anthropic"},
                        "committed_model": MODEL["model"], "committed_provider": MODEL["provider"]},
                        params["session_id"])
                asyncio.create_task(ask())
            else:
                MODEL.update(model=pick["model"], provider=pick["provider"])
                result = {"status": "ok", **MODEL}
        elif method == "process.list":
            result = {"processes": PROCESSES}
        elif method == "subagent.list":
            result = {"subagents": AGENTS}
        elif method == "model.options":
            result = {**MODEL, "providers": [
                {"name": "OpenCode Go", "slug": "opencode-go", "models": ["deepseek-v4.1-flash", "glm-5"]},
                {"name": "Anthropic", "slug": "anthropic", "models": [{"id": "claude-opus-5-6", "label": "Claude Opus 5.6"}, "mahal"]}]}
        elif method == "config.get":
            effort = EFFORT.get(params.get("session_id"))
            result = {"value": effort or "medium", "explicit": bool(effort), "global": "medium"}
        elif method == "config.set":
            if params["key"] != "show_reasoning":
                EFFORT[params["session_id"]] = params["value"]
            result = {"value": params["value"]}
        elif method == "slash.exec":
            assert set(params) == {"session_id", "command"}
            result = {"output": f"ran {params['command']}"}
        with contextlib.suppress(ConnectionResetError):
            await ws.send_json({"jsonrpc": "2.0", "id": frame["id"], "result": result})
    return ws


async def inventory(_):
    # Usage is read in the background: the first answers only say so.
    INVENTORY["asked"] += 1
    if INVENTORY["asked"] < 3:
        return web.json_response({**MODEL, "providers": [{"name": "OpenCode Go", "slug": "opencode-go", "models": ["glm-5"], "usage_pending": True}]})
    usage = {"windows": [{"used_percent": 27, "resets_at": "2999-01-01T00:00:00Z"}]}
    return web.json_response({**MODEL, "providers": [{"name": "OpenCode Go", "slug": "opencode-go", "models": ["deepseek-v4.1-flash", "glm-5"], "usage": usage}]})


def png(width, height):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    line = b"\0" + bytes(v for x in range(width) for v in (200, x * 255 // width, 160))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) \
        + chunk(b"IDAT", zlib.compress(line * height)) + chunk(b"IEND", b"")


async def media(request):
    if not signed_in(request):
        return web.json_response({}, status=401)
    path = request.query["path"]
    if "hilang" in path:
        return web.json_response({}, status=404)
    sample = pathlib.Path(__file__).parent / "media" / path.rsplit("/", 1)[-1]
    if sample.is_file():
        return web.Response(body=sample.read_bytes())
    return web.Response(body=png(640, 360) if path.endswith(".png") else b"isi berkas")


async def children(_):
    return web.json_response({"subagents": [
        {"id": "short", "title": "Subagent: Riset harga tiket Jakarta ke Tokyo bu…", "started_at": time.time()},
        {"id": "x1", "title": "Subagent: KONTEKS", "started_at": time.time()}]})


async def pending(request):
    return web.json_response({"pending": APPROVALS if request.path.endswith("approvals") else CLARIFIES})


async def answer_approval(request):
    body = await request.json()
    entry = next((a for a in APPROVALS if a["request_id"] == body["request_id"]), None)
    if entry is None:
        return web.json_response({"detail": "That approval is no longer pending."}, status=404)
    if body["choice"] != "deny" and body.get("command_digest") != hashlib.sha256(entry["command"].encode()).hexdigest():
        return web.json_response({"detail": "The command was not shown in full."}, status=409)
    APPROVALS.remove(entry)
    if entry["request_id"] in ANSWERS:
        ANSWERS[entry["request_id"]].set_result(f"{body['choice']} ({body.get('reason')})")
    LOG.append(f"approval {body['choice']}")
    return web.json_response({"ok": True})


async def test_approval(request):
    session = (await request.json())["session_id"]
    await SOCKETS[-1]("approval.request", {"prompt_id": "uji", "command": "echo 'Icyteru approval test'", "choices": ["once", "deny"], "test": True}, session)
    return web.json_response({"ok": True, "session_id": session})


async def answer_clarify(request):
    body = await request.json()
    CLARIFIES.clear()
    LOG.append(f"clarify {body['answer']}")
    return web.json_response({"ok": True})


async def log(_):
    return web.json_response(LOG)


HOST = {
    "/home/u": ["proyek/", "repo-lepas/", "catatan.txt"],
    "/home/u/proyek": ["kirame/", "panjang.py"],
    "/home/u/repo-lepas": ["src/", "foto.png", "README.md", "main.py"],
    "/home/u/repo-lepas/src": ["alat.rs"],
}
MAIN = "import os\n\n\ndef halo(nama):\n    # Sapa dulu\n    print(f\"Halo {nama}\")\n    return 42\n"
CHANGED = [
    {"path": "main.py", "added": 3, "removed": 1, "status": "M", "staged": False},
    {"path": "src/alat.rs", "added": 12, "removed": 0, "status": "A", "staged": True},
    {"path": "baru/", "added": 0, "removed": 0, "status": "?", "staged": False},
]
DIFF = """diff --git a/main.py b/main.py
--- a/main.py
+++ b/main.py
@@ -1,6 +1,8 @@ def halo
 import os
 
 
-def halo():
+def halo(nama):
+    # Sapa dulu
+    print(f"Halo {nama}")
     return 42
"""


async def folder(request):
    path = request.query["path"]
    if path == DIARY:
        if DIARY not in FOLDERS:
            return web.json_response({"entries": [], "error": "ENOENT"})
        return web.json_response({"entries": [{"name": p.split("/")[-1], "path": p, "isDirectory": False} for p in NOTES]})
    if path not in HOST:
        return web.json_response({"entries": [], "error": "ENOENT"})
    return web.json_response({"entries": [
        {"name": n.rstrip("/"), "path": f"{path}/{n.rstrip('/')}", "isDirectory": n.endswith("/")} for n in HOST[path]]})


DIARY = "~/.hermes/icyteru-diary"
NOTES = {}


async def write_text(request):
    body = await request.json()
    assert set(body) == {"path", "content"} and body["path"].startswith(DIARY + "/"), body
    # Hermes makes no folder for it.
    assert DIARY in FOLDERS, FOLDERS
    if "tolak" in body["content"]:
        return web.json_response({"detail": "Disk full"}, status=500)
    NOTES[body["path"]] = body["content"]
    return web.json_response({"ok": True})


async def page(request):
    return web.Response(text="<html><head><title>Slint &amp; Rust</title></head></html>", content_type="text/html")


async def file_text(request):
    path = request.query["path"]
    if path in NOTES:
        return web.json_response({"binary": False, "path": path, "text": NOTES[path], "truncated": False})
    text = MAIN if path.endswith("main.py") else "# Catatan\n\nIsi **dokumen**.\n" if path.endswith(".md") else "isi\n"
    if path.endswith("panjang.py"):
        text = "".join(f"    nilai_{n} = {n}  # {'kata ' * (n % 40)}\n" if n % 1100 else f"    Sasaran = {n}\n" for n in range(1, 3001))
    return web.json_response({"binary": False, "byteSize": len(text), "path": path, "text": text, "truncated": False})


async def git_root(request):
    path = request.query["path"]
    return web.json_response({"root": "/home/u/repo-lepas" if "repo-lepas" in path else None})


async def review(request):
    return web.json_response({"files": CHANGED if request.query["scope"] == "uncommitted" else CHANGED[:1], "base": None})


async def file_diff(request):
    return web.json_response({"diff": DIFF if request.query["file"] == "main.py" else ""})


TUNED = {
    "main": {"provider": "opencode-go", "model": "deepseek-v4.1-flash"},
    "effort": "high",
    "fallbacks": [{"provider": "custom:subq", "model": "subq-savant-1.5", "base_url": "http://subq"},
                  {"provider": "opencode-go", "model": "glm-5"}],
    "aux": {"vision": {"provider": "opencode-go", "model": "glm-5"}, "compression": {}, "approval": {}, "mcp": {},
            "title_generation": {}, "review": {}, "voice_chat": {}, "curator": {}},
}


async def config_get(_):
    return web.json_response({"model": TUNED["main"]["model"], "fallback_providers": TUNED["fallbacks"], "agent": {"reasoning_effort": TUNED["effort"]}})


async def config_put(request):
    config = (await request.json())["config"]
    TUNED["fallbacks"] = config.get("fallback_providers", TUNED["fallbacks"])
    TUNED["effort"] = config.get("agent", {}).get("reasoning_effort", TUNED["effort"])
    return web.json_response({"ok": True})


async def auxiliary(_):
    tasks = [{"task": k, "provider": v.get("provider", "auto"), "model": v.get("model", "")} for k, v in TUNED["aux"].items()]
    return web.json_response({"tasks": tasks, "main": TUNED["main"]})


async def model_set(request):
    body = await request.json()
    if body["model"] == "glm-5" and body["scope"] == "main" and not body["confirm_expensive_model"]:
        return web.json_response({"ok": False, "confirm_required": True, "confirm_message": "glm-5 costs more than usual."})
    route = {"provider": body["provider"], "model": body["model"]}
    if body["scope"] == "main":
        TUNED["main"] = route
    elif body["task"] in TUNED["aux"]:
        TUNED["aux"][body["task"]] = route
    else:
        return web.json_response({"detail": "unknown auxiliary task"}, status=400)
    return web.json_response({"ok": True})


async def insights(request):
    if request.query["days"] == "7":
        return web.json_response({"empty": True})
    return web.json_response({
        "overview": {"total_sessions": 36, "total_messages": 4470, "avg_messages_per_session": 12.4, "total_tool_calls": 911,
                     "total_tokens": 5039073, "total_input_tokens": 707065, "total_output_tokens": 49896,
                     "total_cache_read_tokens": 4282112, "total_hours": 43.7, "estimated_cost": 1.25, "actual_cost": 0},
        "models": [{"model": "deepseek-v4.1-flash", "total_tokens": 2699486}, {"model": "glm-5", "total_tokens": 1075198}],
        "platforms": [{"platform": "telegram", "messages": 371}, {"platform": "desktop", "messages": 1200}],
        "tools": [{"tool": "terminal", "count": 610}, {"tool": "read_file", "count": 205}],
        "skills": {"top_skills": [{"skill": "icyteru-app", "total_count": 16}]},
        "activity": {"by_day": [{"day": d, "count": n} for d, n in zip("Mon Tue Wed Thu Fri Sat Sun".split(), (24, 6, 9, 3, 12, 30, 18))],
                     "by_hour": [{"hour": h, "count": (h * 7) % 13} for h in range(24)]},
        "top_sessions": [{"label": "Most messages", "session_id": "x", "value": "57 msgs", "date": "Dec 08"}],
        "first_session_at": 1767000000,
    })


app = web.Application()
app.router.add_get("/api/plugins/icyteru-push/insights", insights)
app.router.add_get("/api/config", config_get)
app.router.add_put("/api/config", config_put)
app.router.add_get("/api/model/auxiliary", auxiliary)
app.router.add_post("/api/model/set", model_set)
app.router.add_get("/api/fs/list", folder)
app.router.add_get("/api/fs/read-text", file_text)
app.router.add_post("/api/fs/write-text", write_text)
app.router.add_get("/page", page)
app.router.add_get("/api/fs/git-root", git_root)
app.router.add_get("/api/fs/default-cwd", lambda _: asyncio.sleep(0, web.json_response({"cwd": "/home/u", "branch": ""})))
app.router.add_get("/api/git/review/list", review)
app.router.add_get("/api/git/review/diff", file_diff)
app.router.add_get("/api/git/file-diff", file_diff)
app.router.add_get("/api/status", status)
app.router.add_post("/auth/password-login", login)
app.router.add_post("/api/auth/ws-ticket", ticket)
app.router.add_get("/api/sessions/{id}/messages", messages)
app.router.add_get("/api/sessions", older)
app.router.add_get("/api/sessions/{id}/mutation-snapshot", revision)
app.router.add_patch("/api/sessions/{id}", rename)
app.router.add_post("/api/plugins/icyteru-push/session-pin", pin)
app.router.add_get("/api/cron/jobs", jobs)
app.router.add_get("/api/plugins/icyteru-push/memwiki", wiki)
app.router.add_get("/api/profiles", roster)
app.router.add_get("/api/profiles/{name}/soul", soul)
app.router.add_get("/api/plugins/kanban/boards", kanban_boards_get)
app.router.add_post("/api/plugins/kanban/boards", kanban_boards_create)
app.router.add_post("/api/plugins/kanban/boards/{slug}/switch", kanban_boards_switch)
app.router.add_get("/api/plugins/kanban/board", kanban_board)
app.router.add_post("/api/plugins/kanban/tasks", kanban_tasks)
app.router.add_get("/api/plugins/kanban/tasks/{id}", kanban_task_one)
app.router.add_patch("/api/plugins/kanban/tasks/{id}", kanban_task_one)
app.router.add_delete("/api/plugins/kanban/tasks/{id}", kanban_task_one)
app.router.add_post("/api/plugins/kanban/tasks/{id}/comments", kanban_comment)
app.router.add_get("/api/skills", skills)
app.router.add_get("/api/skills/content", skill)
app.router.add_get("/api/plugins/icyteru-push/events", events)
app.router.add_post("/happen", happen)
app.router.add_get("/api/plugins/icyteru-push/threads", shared)
app.router.add_post("/api/plugins/icyteru-push/threads/{action}", shared)
app.router.add_get("/api/sessions/{id}", detail)
app.router.add_post("/api/files/mkdir", mkdir)
app.router.add_post("/api/cron/jobs/{id}/trigger", trigger)
app.router.add_get("/api/ws", socket)
app.router.add_get("/api/model/options", inventory)
app.router.add_get("/api/plugins/icyteru-push/media", media)
app.router.add_get("/api/plugins/icyteru-push/pending-approvals", pending)
app.router.add_get("/api/plugins/icyteru-push/subagents", children)
app.router.add_get("/api/plugins/icyteru-push/pending-clarify", pending)
app.router.add_post("/api/plugins/icyteru-push/answer-approval", answer_approval)
app.router.add_post("/api/plugins/icyteru-push/answer-clarify", answer_clarify)
app.router.add_post("/api/plugins/icyteru-push/test-approval", test_approval)
app.router.add_get("/log", log)
web.run_app(app, host="127.0.0.1", port=PORT, print=None)
