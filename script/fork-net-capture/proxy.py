#!/usr/bin/env python3
"""Logging forward-proxy stub: records every destination, forwards nothing (replies 502)."""
import asyncio, json, sys, time
LOG = sys.argv[1]; PORT = int(sys.argv[2])
def log(rec):
    rec["t"] = round(time.time(), 2)
    with open(LOG, "a") as f: f.write(json.dumps(rec) + "\n")
async def handle(r, w):
    try:
        line = await r.readline()
        if not line: return
        method, target, _ = line.decode(errors="replace").split(" ", 2)
        hdrs = {}
        while True:
            h = await r.readline()
            if h in (b"\r\n", b"\n", b""): break
            k, _, v = h.decode(errors="replace").partition(":"); hdrs[k.strip().lower()] = v.strip()
        log({"method": method, "target": target, "ua": hdrs.get("user-agent", "")})
        w.write(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"); await w.drain()
    except Exception as e:
        log({"error": repr(e)})
    finally:
        w.close()
async def main():
    s = await asyncio.start_server(handle, "127.0.0.1", PORT)
    async with s: await s.serve_forever()
asyncio.run(main())
