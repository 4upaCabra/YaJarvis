import { CATS } from "./model.js";

export function panelCategories(custom = {}) {
  const extra = Object.entries(custom)
    .map(([id, label]) => ({ id, label, icon: "folder", custom: true }))
    .sort((a, b) => a.label.localeCompare(b.label, "ru"));
  return [...CATS, ...extra];
}

// Меняем раздел уже собранной карточки. Тип, главная сущность и команды не меняются.
export function groupCards(units, categories, assignments, isOn) {
  const groups = new Map(categories.map((c) => [c.id, { ...c, items: [], onCount: 0 }]));
  for (const unit of units) {
    const group = groups.get(assignments[unit.key]) || groups.get(unit.cat);
    group.items.push(unit);
    if (isOn(unit)) group.onCount++;
  }
  return [...groups.values()].filter((group) => group.items.length);
}
