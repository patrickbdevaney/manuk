// Shared kernel: identical source runs under SpiderMonkey (in a manuk page) and V8 (node). No DOM, no host APIs but performance.now.
function fib(n){return n<2?n:fib(n-1)+fib(n-2)}
function strs(n){var a=[];for(var i=0;i<n;i++)a.push("k"+i+":"+(i*7919%1000));return a.join(",").split(",").length}
function objs(n){var o={};for(var i=0;i<n;i++)o["p"+i]={a:i,b:[i,i+1]};return JSON.parse(JSON.stringify(o))["p"+(n-1)].a}
function t(f){var s=performance.now();f();return +(performance.now()-s).toFixed(2)}
function runKernel(){
  var r={};
  r.first_fib27=t(function(){fib(27)});          // first call of each kernel: cold code, no warmup
  r.first_strs20k=t(function(){strs(20000)});
  r.first_objs10k=t(function(){objs(10000)});
  r.long_fib34=t(function(){fib(34)});           // throughput row: JIT warms, we expect to lose
  r.long_strs1m=t(function(){strs(1000000)});
  return r;
}
