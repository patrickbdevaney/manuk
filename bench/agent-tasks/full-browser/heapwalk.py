"""FL.A5.a: walk a glibc non-main arena heap read from /proc/<pid>/mem and histogram its in-use chunks by size.
walk(pid, lo, hi) -> {"start": offset, "inuse": {size: count}, "samples": {size: [bytes,...]}}   (heap_info 32 B + malloc_state, then chunks)"""
import struct

def walk(pid, lo, hi, nsamples=3):
    with open(f"/proc/{pid}/mem", "rb") as f:
        f.seek(lo); d = f.read(hi - lo)
    n = len(d)
    def chain(off, limit=400):
        c = 0
        while c < limit:
            if off + 16 > n: return c, off
            sz = struct.unpack_from("<Q", d, off + 8)[0] & ~7
            if sz < 32 or sz % 16 or off + sz > n: return c, off
            off += sz; c += 1
        return c, off
    start = next((o for o in range(32, 4096, 16) if chain(o)[0] >= 400), None)
    if start is None: return None
    inuse, samples = {}, {}
    off = start
    while off + 16 <= n:
        sz = struct.unpack_from("<Q", d, off + 8)[0] & ~7
        if sz < 32 or sz % 16 or off + sz > n: break
        nxt = off + sz
        if nxt + 16 <= n and struct.unpack_from("<Q", d, nxt + 8)[0] & 1:       # next chunk says prev in use
            inuse[sz] = inuse.get(sz, 0) + 1
            if len(samples.setdefault(sz, [])) < nsamples: samples[sz].append(d[off + 16: off + min(sz, 160)])
        off = nxt
    return {"start": start, "walked_to": off, "size": n, "inuse": inuse, "samples": samples}
