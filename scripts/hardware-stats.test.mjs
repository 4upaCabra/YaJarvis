import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { collect, estimate, files, measure } from './hardware-stats.mjs';

function slot(id) {
  const raw = createHash('sha256').update('yajarvis-bucket-v1:' + id).digest();
  const n = Number(raw.readBigUInt64BE() % 3200n);
  return n < 3072 ? Math.floor(n / 4) : n - 3072 + 768;
}
test('incomplete sets, resets, mirrors and saturation', () => {
  const assets = files.map(name=>({name, state:'uploaded', download_count:0}));
  assert.equal(new Set(files).size,920);
  assert.equal(measure(assets.slice(1)).state,'preparing');
  assert.equal(measure(assets,true).state,'preparing');
  assert.equal(measure(assets).estimated_devices,0);
  assets.find(a=>a.name==='b043').download_count=10000;
  assert.equal(measure(assets).estimated_devices,1);
  for (const a of assets) a.download_count+=3;
  assert.equal(measure(assets).estimated_devices,1);
  for (const a of assets) if (a.name.startsWith('b')) a.download_count++;
  assert.equal(measure(assets).state,'saturated');
  assert.equal(estimate(896),null);
  for (const a of assets.slice(0,480)) a.download_count++;
  assert.equal(measure(assets).state,'inconsistent');
});
test('reinstalling every simulated board does not change the estimate', () => {
  for (const boards of [100, 670, 1000, 3000, 5000]) {
    const errors=[];
    for (let k=0;k<100;k++) {
      const occupied = new Set();
      const ids = Array.from({length:boards},(_,i)=>slot('test-'+k+'-'+i));
      for (const id of ids) occupied.add(id);
      const n = estimate(occupied.size);
      for (const id of ids) occupied.add(id);
      assert.equal(estimate(occupied.size),n);
      errors.push(Math.abs(n-boards)/boards);
    }
    const p95=errors.sort((a,b)=>a-b)[94];
    console.log(boards,'boards; median error %',(errors[49]*100).toFixed(2),'p95 %',(p95*100).toFixed(2));
    assert.ok(p95 < (boards <= 1000 ? 0.1 : 0.25));
  }
});

const old = '2000-01-01T00:00:00Z';
const completeAssets = () => files.map((name,i)=>({
  id:i+1, name, state:'uploaded', size:3, download_count:0, created_at:old,
}));

function fakeGitHub(assets, draft=true) {
  const release = {id:42, tag_name:'stats-hardware', draft};
  const writes = [];
  let nextId = 10000;
  const request = async (url, {method, body}) => {
    const {hostname, pathname, searchParams} = new URL(url);
    const root = '/repos/test/project/releases';
    const reply = (data) => Response.json(data);
    if (method === 'POST') {
      assert.equal(hostname, 'uploads.github.com');
      assert.equal(pathname, root + '/42/assets');
      const name = searchParams.get('name');
      assert.ok(files.includes(name));
      assert.ok(!assets.some(a => a.name === name));
      assert.equal(body, 'ok\n');
      writes.push(['upload',name]);
      const asset = {id:nextId++, name, state:'uploaded', size:3, download_count:0, created_at:new Date().toISOString()};
      assets.push(asset);
      return reply(asset);
    }
    assert.equal(hostname, 'api.github.com');
    if (method === 'GET') {
      if (pathname === root + '/tags/stats-hardware') return release.draft ? new Response(null,{status:404}) : reply(release);
      if (pathname === root) return reply([release]);
      assert.equal(pathname, root + '/42/assets');
      const first = 100 * (Number(searchParams.get('page')) - 1);
      return reply(assets.slice(first, first+100));
    }
    if (method === 'DELETE') {
      const index = assets.findIndex(a => pathname === root + '/assets/' + a.id);
      assert.ok(index >= 0);
      writes.push(['delete',assets[index].name]);
      assets.splice(index,1);
      return new Response(null,{status:204});
    }
    assert.equal(method, 'PATCH');
    assert.equal(pathname, root + '/42');
    assert.deepEqual(JSON.parse(body),{draft:false, prerelease:true, make_latest:'false'});
    writes.push(['publish']);
    release.draft = false;
    return reply(release);
  };
  return {writes, run: () => collect({repo:'test/project',token:'fake',request,wait:async()=>{}})};
}

test('resume a draft with a stalled empty upload and keep completed assets intact', async () => {
  const assets = completeAssets();
  assets[10].download_count = 73;
  Object.assign(assets[909], {state:'starter',size:0});
  const name = assets[909].name;
  const gh = fakeGitHub(assets);
  assert.equal((await gh.run()).estimated_devices, 1);
  assert.deepEqual(gh.writes, [['delete',name], ['upload',name], ['publish']]);
  assert.equal((await gh.run()).estimated_devices, 1);
  assert.equal(gh.writes.length, 3);
});

test('never touch public, active, nonempty, counted or unrelated assets', async () => {
  const assets = completeAssets();
  const starter = {state:'starter',size:0};
  Object.assign(assets[0], starter, {created_at:new Date().toISOString()});
  Object.assign(assets[1], starter, {size:2});
  Object.assign(assets[2], starter, {download_count:2});
  Object.assign(assets[3], starter, {created_at:'unknown'});
  assets.push({...assets[4], ...starter, id:9999, name:'unrelated'});
  const gh = fakeGitHub(assets);
  assert.equal((await gh.run()).state,'preparing');
  assert.deepEqual(gh.writes, []);
  Object.assign(assets[5], starter);
  const published = fakeGitHub(assets, false);
  assert.equal((await published.run()).state,'preparing');
  assert.deepEqual(published.writes, []);
});

test('bootstrap in three batches without re-uploading files on an immediate retry', async () => {
  const assets = [];
  const gh = fakeGitHub(assets);
  for (const ready of [310, 620, 920]) {
    for (const a of assets) a.created_at = old;
    assert.equal((await gh.run()).ready,ready);
    assert.equal((await gh.run()).ready,ready);
  }
  assert.equal(gh.writes.length, files.length + 1);
  assert.deepEqual(gh.writes.at(-1), ['publish']);
});
