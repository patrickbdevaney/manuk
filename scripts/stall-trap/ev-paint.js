var o=[];
function g(){var b=document.body,m=document.querySelector('main');return 'body='+getComputedStyle(b).opacity+' main='+(m&&getComputedStyle(m).opacity)}
try{o.push('before '+g());
 o.push('html='+[].map.call(document.documentElement.attributes,function(a){return a.name+'='+a.value.slice(0,30)}).join(';'));
 o.push('body='+[].map.call(document.body.attributes,function(a){return a.name+'='+a.value.slice(0,30)}).join(';'));
 var m=document.querySelector('main');o.push('main='+m.tagName+'.'+m.className+' parent='+m.parentNode.tagName+'.'+m.parentNode.className);
 document.body.setAttribute('data-probe','1');document.documentElement.setAttribute('data-probe','1');
 o.push('after-invalidate '+g());
}catch(e){o.push('ERR '+e)}
console.warn('EVALPAINT '+o.join(' ## '));
