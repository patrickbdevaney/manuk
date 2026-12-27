#!/usr/bin/env python3
"""PQC.1: capture a TLS ClientHello on a local port and print JA4 + ordered supported_groups + key_share groups.
usage: ja4.py <port> [outfile]   (accepts ONE connection, reads the hello, closes)"""
import hashlib, socket, sys
GREASE = {(v << 8) | v for v in (0x0a,0x1a,0x2a,0x3a,0x4a,0x5a,0x6a,0x7a,0x8a,0x9a,0xaa,0xba,0xca,0xda,0xea,0xfa)}
def parse(b):
    p = 5 + 4 + 2 + 32; sid = b[p]; p += 1 + sid
    cl = int.from_bytes(b[p:p+2], 'big'); ciphers = [int.from_bytes(b[p+2+i:p+4+i], 'big') for i in range(0, cl, 2)]; p += 2 + cl
    p += 1 + b[p]; el = int.from_bytes(b[p:p+2], 'big'); p += 2; end = p + el; exts = []
    while p < end:
        t = int.from_bytes(b[p:p+2], 'big'); l = int.from_bytes(b[p+2:p+4], 'big'); exts.append((t, b[p+4:p+4+l])); p += 4 + l
    return ciphers, exts
def ja4(b):
    ciphers, exts = parse(b); ng = lambda xs: [x for x in xs if x not in GREASE]
    c = ng(ciphers); et = [t for t, _ in exts]; e = ng(et)
    d = dict(exts); ver = '13'
    sv = d.get(43)
    if sv:
        vs = [int.from_bytes(sv[1+i:3+i], 'big') for i in range(0, sv[0], 2)]
        vs = ng(vs); ver = {0x0304:'13',0x0303:'12'}.get(max(vs), '12')
    sni = 'd' if 0 in et else 'i'
    alpn = d.get(16); a = '00'
    if alpn and len(alpn) > 3:
        n = alpn[3:3+alpn[2]]; a = (chr(n[0]) + chr(n[-1])) if n else '00'
    A = f"t{ver}{sni}{len(c):02d}{len([t for t in e]):02d}{a}"
    B = hashlib.sha256(','.join(f'{x:04x}' for x in sorted(c)).encode()).hexdigest()[:12]
    sa = d.get(13); sig = []
    if sa: sig = [f'{int.from_bytes(sa[2+i:4+i],"big"):04x}' for i in range(0, len(sa)-2, 2)]
    ex = sorted(t for t in e if t not in (0, 16))
    C = hashlib.sha256((','.join(f'{x:04x}' for x in ex) + '_' + ','.join(sig)).encode()).hexdigest()[:12]
    return f"{A}_{B}_{C}"
def groups(b):
    _, exts = parse(b); d = dict(exts); sg = d[10]
    sgl = [int.from_bytes(sg[2+i:4+i], 'big') for i in range(0, len(sg)-2, 2)]
    ks = d[51]; p = 2; kl = []
    while p < len(ks):
        g = int.from_bytes(ks[p:p+2], 'big'); l = int.from_bytes(ks[p+2:p+4], 'big'); kl.append((g, l)); p += 4 + l
    return sgl, kl
if __name__ == '__main__':
    s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); s.bind(('127.0.0.1', int(sys.argv[1]))); s.listen(1)
    c, _ = s.accept(); b = b''
    while len(b) < 5 or len(b) < 5 + int.from_bytes(b[3:5], 'big'): b += c.recv(65536)
    c.close()
    sgl, kl = groups(b); nm = lambda g: f'{"GREASE" if g in GREASE else format(g,"#06x")}'
    out = f"ja4={ja4(b)}\nsupported_groups={[nm(g) for g in sgl]}\nkey_share={[(nm(g), l) for g, l in kl]}\n"
    print(out, end='')
    if len(sys.argv) > 2: open(sys.argv[2], 'w').write(out)
