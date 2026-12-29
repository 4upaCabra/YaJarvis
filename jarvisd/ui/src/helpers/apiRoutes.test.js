import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";

// Опечатка в адресе видна только на колонке: панель получает 404 и молча показывает пустоту.
const root = fileURLToPath(new URL("../../../../", import.meta.url));

const files = (dir, ext) => readdirSync(join(root, dir), { recursive: true })
  .map(String)
  .filter((name) => ext.some((e) => name.endsWith(e)) && !name.includes(".test."))
  .map((name) => readFileSync(join(root, dir, name), "utf8"));

const parts = (path) => path.split("?")[0].replace(/\/$/, "").split("/");

const routes = files("jarvis/core/src/web", [".rs"])
  .flatMap((source) => [...source.matchAll(/\.route\(\s*"(\/api\/[^"]+)"/g)].map((m) => parts(m[1])))
  // «/api/{*path}» — это сам ответ 404.
  .filter((route) => !route[2].startsWith("{*"));

const matches = (path, route) => {
  const rest = route.findIndex((p) => p.startsWith("{*"));
  if (rest < 0 ? path.length !== route.length : path.length < rest) return false;
  return route.every((part, i) => part.startsWith("{") || path[i] === part || path[i].includes("*"));
};

test("каждый адрес панели есть в ядре", () => {
  assert.ok(routes.length > 100, `маршрутов: ${routes.length}`);
  const missing = new Set();
  for (const source of files("jarvisd/ui/src", [".svelte", ".js"])) {
    for (const [, raw] of source.matchAll(/["'`](\/api\/[^"'`\s]*)["'`]/g)) {
      // «"/api/sounds/" + id»: недостающий кусок пути считаем любым.
      const path = parts(raw.replace(/\/$/, "/*").replace(/\$\{(?:[^{}]|\{[^{}]*\})*\}/g, "*"));
      if (path.join("/") === "/api/*") continue;
      if (!routes.some((route) => matches(path, route) || matches(path.slice(0, -1).concat(path.at(-1).replace(/\*$/, "")), route))) missing.add(raw);
    }
  }
  assert.deepEqual([...missing], []);
});
