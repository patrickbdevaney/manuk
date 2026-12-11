const N=50; const t0=performance.now();
for(let i=0;i<N;i++){ const w=new Worker('postMessage(1)',{type:'string'}); w.getMessage(); w.terminate(); }
print("RESULT "+JSON.stringify({ms:(performance.now()-t0)/N}));
