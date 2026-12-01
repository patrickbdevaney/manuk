const vm=require('vm'),fs=require('fs');
const src=fs.readFileSync(__dirname+'/kernel.js','utf8');
const mode=process.argv[2];
if(mode==='kernel'){ (0,eval)(src); console.log('RESULT '+JSON.stringify(runKernel())); }
else if(mode==='realms'){ const N=50,t0=performance.now(); const cs=[]; for(let i=0;i<N;i++){const c=vm.createContext({});vm.runInContext('1+1',c);cs.push(c);} console.log('RESULT '+JSON.stringify({realms:N,iframe_realms_ms:+(performance.now()-t0).toFixed(2),rss:process.memoryUsage().rss})); }
