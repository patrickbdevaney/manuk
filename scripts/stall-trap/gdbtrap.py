# USABLE.1.b.a.a.a.d.b: gdb side of the render stall trap (see trap.py). SIGWINCH from trap.py -> all-thread backtrace into $TRAP_OUT.
import gdb, os
out = os.environ["TRAP_OUT"]
gdb.execute("set pagination off"); gdb.execute("set confirm off")
gdb.execute("set debuginfod enabled off")
gdb.execute("set print thread-events off")
gdb.execute("handle all nostop noprint pass")
gdb.execute("handle SIGWINCH stop print nopass")
gdb.execute("handle SIGINT stop print nopass")
n = 0
gdb.execute("run")
while True:
    try:
        inf = gdb.selected_inferior()
        if inf.pid == 0: break
    except Exception: break
    n += 1
    with open(out, "a") as f:
        f.write(f"\n===== SAMPLE {n}\n")
        f.write(gdb.execute("thread apply all bt 40", to_string=True))
    try: gdb.execute("continue")
    except gdb.error: break
