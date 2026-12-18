// d8 driver: d8 d8.js -- <kernels.js>
load(arguments[0]);
var K=[["fib27","fib(27)"],["prop1m","prop(1000000)"],["strb20k","strb(20000)"],["asum200k","asum(200000)"],["clos1m","clos(1000000)"]];
for(var i=0;i<K.length;i++){var s=performance.now();var v=(0,eval)(K[i][1]);var ms=performance.now()-s;print('M '+K[i][0]+' '+ms.toFixed(3)+' C '+v);}
