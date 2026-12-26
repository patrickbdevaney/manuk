// USABLE.1.b.a.a.a.d.b.a.a: paint-time probe (MANUK_RENDER_EVAL_PAINT): what hides body/main at paint, and where
// is the virtual clock relative to its budget (a clock left behind = timers never reached)?
var o=[];
try{
 var b=document.body,m=document.querySelector('main');
 o.push('body_op='+getComputedStyle(b).opacity+' main_op='+(m&&getComputedStyle(m).opacity));
 o.push('now='+Math.round(__now)+' budget='+Math.round(__timeBudget)+' tasks='+__tasks.length);
 o.push('due_in='+__tasks.map(function(t){return Math.round(t.w-__now)}).sort(function(a,b){return a-b}).slice(0,12).join(','));
 [].forEach.call(document.querySelectorAll('style'),function(s){var t=s.textContent||'';if(/opacity\s*:\s*0(\.0)?\s*[;}!]/.test(t)&&t.length<4000)o.push('STYLE#'+s.id+' '+t.replace(/\s+/g,' ').slice(0,200))});
 o.push('body_attrs='+[].map.call(b.attributes,function(a){return a.name+'='+a.value.slice(0,40)}).join(';'));
 o.push('html_attrs='+[].map.call(document.documentElement.attributes,function(a){return a.name+'='+a.value.slice(0,40)}).join(';'));
}catch(e){o.push('ERR '+e)}
console.warn('EVALTIMERS '+o.join(' | '));
