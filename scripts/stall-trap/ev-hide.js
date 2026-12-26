// USABLE.1.b.a.a.a.d.b.a.a: paint-time probe — body/main opacity, the clock, and every stylesheet's owner + size, so a
// blank run's sheet list can be diffed against a painted run's.
var b=document.body,m=document.querySelector('main');
console.warn('EVALHIDE0 body_op='+getComputedStyle(b).opacity+' main_op='+(m&&getComputedStyle(m).opacity)+' now='+Math.round(__now)+' sheets='+document.styleSheets.length);
var L=[];
for(var si=0;si<document.styleSheets.length;si++){try{var sh=document.styleSheets[si],n=sh.ownerNode;
 var t=n&&n.textContent||'';L.push(si+':'+(n?n.tagName+'#'+(n.id||'')+(n.getAttribute&&n.getAttribute('data-emotion')||''):'')+':'+(sh.href||'').slice(-40)+':'+t.length+':'+(/opacity:\s*0[;}.]/.test(t)?'OP0:':'')+t.replace(/\s+/g,' ').slice(0,60))}catch(e){L.push(si+':ERR '+e)}}
console.warn('EVALHIDE1 '+L.join(' || '));
