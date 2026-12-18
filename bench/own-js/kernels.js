// FL.J1 cold kernels: identical source under every engine. Pure ES5 subset, no host APIs. Each returns a checksum.
function fib(n){return n<2?n:fib(n-1)+fib(n-2)}
function prop(n){var o={a:1,b:2,c:3};var s=0;for(var i=0;i<n;i++){o.a=o.a+1;s=s+o.b+o.c+o.a;}return s}
function strb(n){var s="";for(var i=0;i<n;i++){s+="k"+i+":"+(i*7919%1000);}return s.length}
function asum(n){var a=[];for(var i=0;i<n;i++)a.push(i*2);var s=0;for(var j=0;j<a.length;j++)s+=a[j];return s}
function clos(n){function mk(){var c=0;return function(){c=c+1;return c}}var f=mk(),g=mk();var s=0;for(var i=0;i<n;i++){s=s+f()+(i&1?g():0)}return s}
