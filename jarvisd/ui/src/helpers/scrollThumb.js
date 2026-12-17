// The edge fades follow overflow even when the gesture-only indicator is hidden.
const idleMs = 850 / 3;
const step = 8;

export function scrollThumb(node, section) {
  const thumb = document.createElement("div");
  thumb.className = "scroll-thumb";
  thumb.setAttribute("aria-hidden", "true");
  let timer, frame, drag, hover = false, visible = false;

  function layout() {
    const rect = node.getBoundingClientRect();
    const height = node.clientHeight;
    const total = node.scrollHeight;
    const max = total - height;
    if (max <= 1 || height < 48 || !node.clientWidth || !["auto", "scroll"].includes(getComputedStyle(node).overflowY)) return;
    const fraction = height / total;
    // Keep the ruler compact. More content adds ticks, the lit part is the visible fraction.
    const count = Math.max(3, Math.round(Math.min(320, height / 3) * (1 - fraction / 2) / step));
    const span = Math.max(2, Math.min(count - 1, Math.round(count * fraction)));
    const length = count * step;
    const top = rect.top + (height - length) / 2;
    const content = Array.from(node.children).find(el => el.offsetWidth && el.offsetHeight);
    const gap = content ? content.getBoundingClientRect().left - rect.left : 0;
    const left = rect.left + gap / 2 - 12;
    const pos = Math.max(0, Math.min(max, node.scrollTop));
    const start = Math.round((count - span) * pos / max);
    return { top, left, count, span, start, length, max, pos, height };
  }

  function clearEdges() {
    node.removeAttribute("data-scroll-fade");
    node.style.removeProperty("--fade-top");
    node.style.removeProperty("--fade-bottom");
  }

  function paint() {
    frame = 0;
    const box = section && layout();
    if (!box) {
      clearEdges();
      return hide();
    }
    const { top, left, count, span, start, length, max, pos, height } = box;
    const fade = Math.min(52, height * .08);
    node.toggleAttribute("data-scroll-fade", true);
    node.style.setProperty("--fade-top", Math.round(Math.min(fade, pos)) + "px");
    node.style.setProperty("--fade-bottom", Math.round(Math.min(fade, max - pos)) + "px");
    if (!visible) return;
    if (thumb.childElementCount !== count) {
      thumb.replaceChildren(...Array.from({ length: count }, () => document.createElement("i")));
    }
    for (let i = 0; i < count; i++) thumb.children[i].classList.toggle("current", i >= start && i < start + span);
    thumb.style.height = length + "px";
    thumb.style.transform = "translate3d(" + left + "px," + top + "px,0)";
    thumb.classList.add("shown");
  }

  function hide() {
    clearTimeout(timer);
    visible = false;
    thumb.classList.remove("shown");
  }

  function scheduleHide() {
    clearTimeout(timer);
    if (!drag && !hover) timer = setTimeout(hide, idleMs);
  }

  function reveal() {
    if (!section || node.scrollHeight <= node.clientHeight + 1) return;
    visible = true;
    if (!thumb.isConnected) document.body.append(thumb);
    scroll();
    scheduleHide();
  }

  function scroll() {
    if (section && !frame) frame = requestAnimationFrame(paint);
  }

  function approach(e) {
    if (!section || e.pointerType !== "mouse" || e.buttons || !node.hasAttribute("data-scroll-fade")) return;
    const box = layout();
    if (box && e.clientX >= box.left && e.clientX <= box.left + 24 && e.clientY >= box.top && e.clientY <= box.top + box.length) reveal();
  }

  function key(e) {
    if (!e.defaultPrevented && ["ArrowUp","ArrowDown","PageUp","PageDown","Home","End"," "].includes(e.key)) reveal();
  }

  function jump(y, box = layout()) {
    if (!box) return;
    const travel = box.length - box.span * step;
    node.scrollTop = Math.max(0, Math.min(1, (y - box.top - drag.offset) / travel)) * box.max;
  }
  thumb.onpointerdown = e => {
    if (e.button || !e.isPrimary) return;
    const box = layout();
    if (!box) return;
    e.preventDefault();
    thumb.setPointerCapture(e.pointerId);
    const y = e.clientY - box.top;
    const inside = y >= box.start * step && y < (box.start + box.span) * step;
    const offset = inside ? y - (box.count - box.span) * step * box.pos / box.max : box.span * step / 2;
    drag = { id: e.pointerId, offset };
    if (!inside) jump(e.clientY, box);
    reveal();
  };
  thumb.onpointermove = e => { if (drag?.id === e.pointerId) jump(e.clientY); };
  thumb.onpointerenter = e => { hover = e.pointerType === "mouse"; scheduleHide(); };
  thumb.onpointerleave = () => { hover = false; scheduleHide(); };
  thumb.onlostpointercapture = () => { drag = null; scheduleHide(); };
  thumb.onwheel = e => {
    e.preventDefault();
    node.scrollTop += e.deltaY * (e.deltaMode === 1 ? 18 : e.deltaMode === 2 ? node.clientHeight : 1);
    reveal();
  };
  const handlers = { wheel: reveal, touchmove: reveal, keydown: key, pointermove: approach, scroll };
  for (const [type, fn] of Object.entries(handlers)) node.addEventListener(type, fn, { passive: true });
  // The viewport can stay the same height when cards expand or a section changes.
  const sizes = new ResizeObserver(scroll);
  function observeCards() {
    sizes.disconnect();
    sizes.observe(node);
    for (const child of node.children) sizes.observe(child);
    scroll();
  }
  const children = new MutationObserver(observeCards);
  function watch() {
    if (!section) return;
    children.observe(node, { childList: true });
    observeCards();
  }
  function reset() {
    sizes.disconnect();
    children.disconnect();
    cancelAnimationFrame(frame);
    frame = 0;
    hide();
    thumb.remove();
    drag = null;
    hover = false;
    clearEdges();
  }
  watch();
  return {
    update(next) {
      if (section === next) return;
      reset();
      section = next;
      watch();
    },
    destroy() {
      reset();
      for (const [type, fn] of Object.entries(handlers)) node.removeEventListener(type, fn);
    },
  };
}
