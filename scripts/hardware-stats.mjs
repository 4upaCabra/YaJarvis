// Distinct hardware estimates. The older stats release is never modified.
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { setTimeout as sleep } from 'node:timers/promises';

const TAG = 'stats-hardware';
const TOTAL = 896, CONTROLS = 24;
const name = (i) => 'b' + String(i).padStart(3, '0');
export const files = Array.from({length: TOTAL}, (_, i) => name(i));
// Interleave controls so that an incomplete sweep is more likely to be detected.
for (let i = 0; i < CONTROLS; i++) files.splice(Math.floor(i * (TOTAL + CONTROLS) / CONTROLS), 0, 'control-' + i);

// Keep the bucket probabilities in sync with hardware_bucket in counter.rs.
// Invert E[occupied] with two probabilities rather than treating collisions as installs.
export function estimate(occupied) {
  if (!Number.isInteger(occupied) || occupied < 0 || occupied >= TOTAL) return null;
  let lo = 0, hi = 100000;
  while (hi - lo > 0.01) {
    const n = (hi + lo) / 2;
    const expected = TOTAL - 768 * (799 / 800) ** n - 128 * (3199 / 3200) ** n;
    if (expected < occupied) lo = n;
    else hi = n;
  }
  return Math.round((hi + lo) / 2);
}

export function measure(assets, draft = false) {
  const values = new Map(assets.filter(a => a.state === 'uploaded').map(a => [a.name, a.download_count]));
  const ready = files.filter(f => Number.isSafeInteger(values.get(f)) && values.get(f) >= 0).length;
  const meta = {since: '0.11.0', ready, total_files: files.length, buckets: TOTAL};
  if (draft || ready !== files.length) return {...meta, state: 'preparing'};
  const controls = files.filter(f => f.startsWith('control')).map(f => values.get(f));
  const baseline = controls.sort((a,b) => a-b)[Math.floor(CONTROLS/2)];
  if (controls.filter(n => n !== baseline).length > 2 ||
      files.some(f => f.startsWith('b') && values.get(f) < baseline)) {
    return {...meta, state: 'inconsistent'};
  }
  const occupied = files.filter(f => f.startsWith('b') && values.get(f) > baseline).length;
  const count = estimate(occupied);
  if (count === null || occupied >= TOTAL - 5) return {...meta, state: 'saturated', occupied};
  return {...meta, state: 'ok', estimated_devices: count, occupied, baseline};
}

export function render(dir, result) {
  const updated = new Date().toISOString();
  const number = result.state === 'ok' ? '**≈ ' + result.estimated_devices.toLocaleString('ru-RU') + '**' :
    result.state === 'preparing' ? 'Готовим счётчик. Подготовлено файлов ' + result.ready + ' из ' + result.total_files + '.' :
    result.state === 'saturated' ? 'Почти все группы заняты. Для надёжной оценки нужно расширить счётчик.' :
    'Достоверной оценки сейчас нет. Дождитесь следующего обновления.';
  const lines = [
    '# Уникальные колонки с YaJarvis 0.11.0 и новее', '', number, '',
    'Обновлено ' + updated.slice(0,16).replace('T',' ') + ' UTC.', '',
    'Это приблизительное число разных колонок, хотя бы раз запустивших подходящую версию с включённым счётчиком. Оно не показывает, сколько устройств онлайн.',
    '', '## Как считаем', '',
    'Колонка сама выбирает одну из 896 общих групп и запрашивает её файл на GitHub. Серийный номер, MAC-адрес и хеш в запрос не попадают. Если стабильного идентификатора нет, запрос пропускается.',
    '', 'Повторные скачивания одной группы не увеличивают оценку. При неизменных аппаратных данных переустановка, сброс и обновление оставляют колонку в той же группе. Разные устройства могут попасть в одну группу. Формула учитывает такие совпадения, но погрешность остаётся.',
    '', 'Полные скачивания всех файлов зеркалами оцениваем по контрольным файлам. Выборочные скачивания и намеренная накрутка могут исказить результат. Не загружайте служебные файлы вручную.',
    '', 'Оба счётчика отключаются в **Настройки → Обновления → Счётчик установок**. Отключение останавливает будущие запросы.',
    '', '[Основная статистика и проект](https://github.com/newfpv/YaJarvis#readme) · [Данные JSON](hardware.json)', ''
  ];
  mkdirSync(dir, {recursive:true});
  writeFileSync(join(dir,'hardware.md'), lines.join('\n'));
  writeFileSync(join(dir,'hardware.json'), JSON.stringify({...result, updated}, null, 2) + '\n');
}

export async function collect({repo, token, request = fetch, wait = sleep}) {
  if (!token || !/^[\w.-]+\/[\w.-]+$/.test(repo || '')) throw new Error('GH_TOKEN and REPO required');
  const root = 'https://api.github.com/repos/' + repo + '/releases';
  async function api(url, method='GET', data, allow404=false) {
    const binary = typeof data === 'string';
    const response = await request(url, {method, redirect:'error', signal:AbortSignal.timeout(30000),
      headers:{Accept:'application/vnd.github+json', Authorization:'Bearer ' + token,
        'Content-Type':binary?'application/octet-stream':'application/json'},
      body:binary?data:JSON.stringify(data)});
    if (allow404 && response.status === 404) return null;
    if (!response.ok) throw new Error('Hardware counter API HTTP ' + response.status);
    if (response.status === 204) return null;
    return response.json();
  }
  let release = await api(root + '/tags/' + TAG, 'GET', undefined, true);
  if (!release) {
    for(let page=1; ; page++) {
      const part = await api(root + '?per_page=30&page=' + page);
      release = part.find(r => r.tag_name === TAG);
      if (release || part.length < 30) break;
    }
  }
  if (!release) {
    release = await api(root, 'POST', {tag_name:TAG, name:'Оценка числа колонок (служебные файлы)',
      body:'Файлы для статистики с 0.11.0. Не скачивайте их вручную. [Результаты](https://github.com/' + repo + '/blob/stats-data/hardware.md)',
      draft:true, prerelease:true, make_latest:'false'});
    await wait(1400);
  }
  const assets = [];
  for(let page=1; ; page++) {
    const part = await api(root + '/' + release.id + '/assets?per_page=100&page=' + page);
    assets.push(...part);
    if (part.length < 100) break;
  }
  if (release.draft) {
    // Bootstrap in scheduled batches, keeping below GitHub content creation limits.
    // A failed upload can leave an empty "starter" reserving the name.
    // Retry only stale placeholders from this draft. Never replace a completed asset.
    const cutoff = Date.now() - 3600000;
    let budget = 310 - assets.filter(a => Date.parse(a.created_at) > cutoff).length;
    const existing = new Map(assets.map(a=>[a.name, a]));
    for (const f of files) {
      if (budget <= 0) break;
      const old = existing.get(f);
      if (old) {
        if (budget < 2 || old.state !== 'starter' || old.size !== 0 || old.download_count !== 0 ||
            !Number.isSafeInteger(old.id) || old.id <= 0 || !(Date.parse(old.created_at) <= cutoff)) continue;
        await api(root + '/assets/' + old.id, 'DELETE');
        budget--;
        await wait(1350);
      }
      const u = 'https://uploads.github.com/repos/' + repo + '/releases/' + release.id + '/assets?name=' + f;
      assets.push(await api(u, 'POST', 'ok\n'));
      budget--;
      await wait(1350);
    }
    if (measure(assets).state === 'ok') {
      release = await api(root + '/' + release.id, 'PATCH', {draft:false, prerelease:true, make_latest:'false'});
    }
  }
  return measure(assets, release.draft);
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const out = process.argv[2] || 'stats-out';
  try {
    const result = await collect({repo:process.env.REPO, token:process.env.GH_TOKEN});
    render(out, result);
    console.log('Hardware estimate', result);
  } catch (e) {
    console.error('::warning::',e.message);
    render(out,{state:'unavailable'});
  }
}
