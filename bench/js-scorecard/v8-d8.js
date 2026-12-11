// W7.T1.a: d8 driver for the V8 arm. Run as: d8 v8-d8.js -- <mode> [kernel-path]
// modes: version | kernel | realms | empty. Output is one line: RESULT {json}.
const mode = arguments[0];
if (mode === 'version') {
  print('RESULT ' + JSON.stringify({ v8: version() }));
} else if (mode === 'kernel') {
  load(arguments[1]);
  print('RESULT ' + JSON.stringify(runKernel()));
} else if (mode === 'realms') {
  const N = 50, t0 = performance.now();
  for (let i = 0; i < N; i++) { const idx = Realm.create(); Realm.eval(idx, '1+1'); }
  print('RESULT ' + JSON.stringify({ realms: N, iframe_realms_ms: +(performance.now() - t0).toFixed(2) }));
} else if (mode === 'empty') {
  print('RESULT {}');
} else {
  throw new Error('unknown mode ' + mode);
}
