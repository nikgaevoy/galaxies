// Smoke test of the WASM API from Node: node tools/wasm_smoke.js WASM
const fs = require('fs');
const bytes = fs.readFileSync(process.argv[2]);
WebAssembly.instantiate(bytes, {}).then(({ instance }) => {
  const ex = instance.exports;
  const call = (req) => {
    const data = new TextEncoder().encode(JSON.stringify(req));
    const ptr = ex.alloc(data.length);
    new Uint8Array(ex.memory.buffer, ptr, data.length).set(data);
    const out = ex.call(ptr, data.length);
    ex.dealloc(ptr, data.length);
    const len = new DataView(ex.memory.buffer).getUint32(out, true);
    return JSON.parse(new TextDecoder().decode(new Uint8Array(ex.memory.buffer, out + 4, len)));
  };
  let t = Date.now();
  const loaded = call({ cmd: 'load', input: 'cdcntdwd 5 5' });
  console.log('load', loaded.width, loaded.height, 'unique', loaded.unique, loaded.difficulty, Date.now() - t, 'ms');
  const h = call({ cmd: 'hint', marks: [] });
  console.log('hint', h.status, h.difficulty, 'edge', h.edge, 'kind', h.kind, 'steps', h.steps.length);
  const wrong = loaded.walls[1] ? [1, 2] : [1, 1];
  const c = call({ cmd: 'contradiction', marks: [wrong] });
  console.log('contradiction', c.status, c.marks, c.steps && c.steps.length);
  const big = fs.readFileSync(__dirname + '/../samples.txt', 'utf8').split('\n').find(l => l.startsWith('monthly'));
  t = Date.now();
  const m = call({ cmd: 'load', input: big });
  console.log('load 30x30', m.width, m.unique, m.difficulty, Date.now() - t, 'ms');
  t = Date.now();
  const h2 = call({ cmd: 'hint', marks: [] });
  console.log('hint 30x30', h2.status, h2.difficulty, h2.steps.length, 'steps', Date.now() - t, 'ms');
  t = Date.now();
  const g = call({ cmd: 'generate', width: 10, height: 10, difficulty: 'connectivity', seed: 7 });
  console.log('generate 10x10', g.width, g.unique, g.difficulty, g.code, Date.now() - t, 'ms');
  console.log('error case', JSON.stringify(call({ cmd: 'load', input: 'nonsense' })));
});
