import subprocess,sys,json,os,threading,http.server,functools,socketserver
root="/home/patrickd/manuk/demo/www/pages"
class Q(http.server.SimpleHTTPRequestHandler):
    def log_message(self,*a):pass
srv=socketserver.ThreadingTCPServer(("127.0.0.1",0),functools.partial(Q,directory=root));port=srv.server_address[1]
threading.Thread(target=srv.serve_forever,daemon=True).start()
os.makedirs("/tmp/cpu4-cache",exist_ok=True)
env=dict(os.environ,MANUK_CACHE_DIR="/tmp/cpu4-cache")
p=subprocess.Popen(["/home/patrickd/manuk/target/release/manuk-mcp","--deterministic","--backend","engine"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,env=env)
n=[0]
def rpc(m,pr,notify=False):
    d={"jsonrpc":"2.0","method":m}
    if pr is not None:d["params"]=pr
    if not notify:n[0]+=1;d["id"]=n[0]
    p.stdin.write(json.dumps(d)+"\n");p.stdin.flush()
    if notify:return
    while True:
        r=json.loads(p.stdout.readline())
        if r.get("id")==n[0]:return r
rpc("initialize",{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"x","version":"0"}})
rpc("notifications/initialized",None,True)
def cpu():
    f=open(f"/proc/{p.pid}/stat").read().rsplit(")",1)[1].split()
    return (int(f[11])+int(f[12]))/os.sysconf("SC_CLK_TCK")
import time
c0=cpu();rpc("tools/call",{"name":"navigate","arguments":{"url":f"http://127.0.0.1:{port}/{sys.argv[1]}.html"}})
c1=cpu();time.sleep(float(os.environ.get("GAP","0")));c1b=cpu()
r=rpc("tools/call",{"name":"observe","arguments":{}})
c2=cpu();print("RES",sys.argv[1],"%.3f"%(c1-c0),"%.3f"%(c2-c1b))
import re;open(sys.argv[2],"w").write(re.sub(r"127\.0\.0\.1:[0-9]+","H:",re.sub(r"p[0-9a-f]{6}:","P:",r["result"]["content"][0]["text"])))
p.stdin.close();p.wait()

