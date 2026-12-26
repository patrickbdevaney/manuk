var o=[];
function T(f){try{o.push(f())}catch(e){o.push('ERR '+e)}}
function d(e){var c=getComputedStyle(e);return e.tagName+' cls='+e.className+' style='+e.getAttribute('style')+' op='+c.opacity+' vis='+c.visibility+' disp='+c.display+' ov='+c.overflow+' h='+c.height}
T(function(){return d(document.documentElement)});
T(function(){return d(document.body)});
T(function(){var m=document.querySelector('main')||document.body.firstElementChild;return 'first '+d(m)});
T(function(){return 'anims='+(document.getAnimations?document.getAnimations().length:'n/a')});
T(function(){return 'bc_pre_style='+!!document.querySelector('style[id^=bc_pre_]')});
console.warn('EVALDUMP '+o.join(' | '));
