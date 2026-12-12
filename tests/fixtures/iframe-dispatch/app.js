// A Speedometer-shaped child: its OWN script registers the listeners; the PARENT drives it.
var n = document.getElementById('n'), r = document.getElementById('r'), l = document.getElementById('l');
n.addEventListener('change', function () { r.textContent = 'changed'; });
n.addEventListener('keypress', function (e) { r.textContent += ' kp' + e.keyCode; });
l.addEventListener('click', function (e) { r.textContent += ' click:' + e.target.className; });
