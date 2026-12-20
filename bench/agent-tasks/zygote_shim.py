#!/usr/bin/env python3 -I
"""FL.A5.d stdio bridge: one MCP stdio session = one connection to a PERSISTENT `manuk-mcp --zygote <sock>` pool.

  zygote_shim.py SOCKET

The zygote process (and every session child it forks) outlives the individual `claude -p` runs, so the 40-task
slice runs on one manuk-mcp process tree. This shim is what `claude` starts as its MCP server: it copies stdin to
the socket and the socket to stdout, and nothing else.

Environment (set per run by fl_a5d_run.py, in the MCP server's own env block):
  MANUK_A5D_ROOT       pid of the pool root (the zygote). SO_PEERCRED names the root, not the session child, so the
                       session child is the new child of the root that appears after connect(); it is logged as SESSION.
  MANUK_A5D_SHIM_LOG   file the shim appends to: "PEER <root pid>", "SESSION <child pid>", then one of
                       "CLEAN" (claude closed stdin, the session ended normally) or "EARLY_EOF" (the session
                       socket closed while claude still held stdin: the session child crashed or exited).
  MANUK_A5D_INJECT     control only: "crash:K" SIGKILLs the session child after K client lines;
                       "hang:K" SIGSTOPs it (the gate must count exactly one crash / one hang).
"""
import os
import signal
import socket
import struct
import sys
import threading
import time


def note(line):
    p = os.environ.get("MANUK_A5D_SHIM_LOG")
    if p:
        with open(p, "a") as f:
            f.write(line + "\n")


def children(pid):
    out = []
    for d in os.listdir("/proc"):
        if d.isdigit():
            try:
                with open(f"/proc/{d}/stat") as f:
                    st = f.read()
                if int(st[st.rindex(")") + 2:].split()[1]) == pid:
                    out.append(int(d))
            except (OSError, ValueError, IndexError):
                pass
    return out


def main():
    root = int(os.environ["MANUK_A5D_ROOT"])
    before = set(children(root))
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.connect(sys.argv[1])
    peer = struct.unpack("3i", s.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, struct.calcsize("3i")))[0]
    note(f"PEER {peer}")
    session = None
    for _ in range(200):  # the root forks the session child right after accept(); it appears within milliseconds
        new = [c for c in children(root) if c not in before]
        if new:
            session = new[0]
            break
        time.sleep(0.01)
    note(f"SESSION {session if session else 0}")
    kind, _, k = os.environ.get("MANUK_A5D_INJECT", "").partition(":")
    kill_at = int(k) if kind in ("crash", "hang") and k.isdigit() else -1
    stdin_closed = threading.Event()

    def pump_in():
        n = 0
        for line in sys.stdin.buffer:
            s.sendall(line)
            n += 1
            if n == kill_at and session:
                os.kill(session, signal.SIGKILL if kind == "crash" else signal.SIGSTOP)
        stdin_closed.set()
        try:
            s.shutdown(socket.SHUT_WR)
        except OSError:
            pass

    threading.Thread(target=pump_in, daemon=True).start()
    out = sys.stdout.buffer
    while True:
        data = s.recv(65536)
        if not data:
            break
        out.write(data)
        out.flush()
    note("CLEAN" if stdin_closed.is_set() else "EARLY_EOF")


if __name__ == "__main__":
    main()
