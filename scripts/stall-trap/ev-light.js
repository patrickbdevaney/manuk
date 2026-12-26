// USABLE.1.b.a.a.a.d.b.a.a: paint-time probe that forces no reflow (getComputedStyle would, and gets preempted on a
// slow run): is BlueConic's cover <style> still in the DOM, and where is the virtual clock?
var bc=[].map.call(document.querySelectorAll('style[id^=bc_]'),function(x){return x.id+':'+(x.textContent||'').replace(/\s+/g,' ').slice(0,80)}).join(' ;; ');
console.warn('EVALLIGHT now='+Math.round(__now)+' budget='+Math.round(__timeBudget)+' tasks='+__tasks.length+' bc=['+bc+'] body_style='+document.body.getAttribute('style')+' body_cls='+document.body.className);
