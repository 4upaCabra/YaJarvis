// Keep the scrollport native. Only a user gesture can reveal the overlay,
// so scroll anchoring and queue refreshes never flash a scrollbar.
const handled = new WeakSet();

export function scrollThumb(node, edge) {
  const thumb = document.createElement("div");
  thumb.className = "scroll-thumb";
  thumb.setAttribute("aria-hidden", "true");
  let timer, frame, drag;
  // On phones the player scrolls with the document. Listen for gestures
  // inside the player only, even when the document is the scrollport.
  let port = edge === "viewport" ? document.scrollingElement : node;
  const bounds = () => port === node ? node.getBoundingClientRect()
    : { top: 0, right: port.clientWidth, width: port.clientWidth };

  function paint() {
    frame = 0;
    const max = port.scrollHeight - port.clientHeight;
    const rect = bounds();
    if (!edge || max <= 0 || port.clientHeight <= 12 || !rect.width) return hide();
    // Keep the ruler stationary. The three highlighted ticks snap to the same grid.
    const length = port.clientHeight - 12;
    const size = Math.min(length, 28);
    const travel = Math.floor((length - size) / 7);
    const offset = Math.round(travel * Math.max(0, Math.min(1, port.scrollTop / max))) * 7;
    const x = edge === "left" ? rect.left : rect.right - 12;
    const y = rect.top + 6 + offset;
    thumb.style.setProperty("--ruler-top", -offset + "px");
    thumb.style.setProperty("--ruler-length", 7 * travel + size + "px");
    thumb.style.height = size + "px";
    thumb.style.transform = "translate3d(" + x + "px," + y + "px,0)";
    thumb.classList.add("shown");
  }

  function hide() {
    clearTimeout(timer);
    cancelAnimationFrame(frame);
    frame = 0;
    thumb.classList.remove("shown");
  }

  function reveal(event) {
    if (!edge || handled.has(event) || port.scrollHeight <= port.clientHeight || !port.clientHeight) return;
    if (port === node && !["auto", "scroll"].includes(getComputedStyle(node).overflowY)) return;
    if (event) handled.add(event);
    if (!thumb.isConnected) document.body.append(thumb);
    if (!frame) frame = requestAnimationFrame(paint);
    clearTimeout(timer);
    if (!drag) timer = setTimeout(hide, 850);
  }

  function scroll() {
    if (thumb.classList.contains("shown") && !frame) frame = requestAnimationFrame(paint);
  }

  function approach(e) {
    if (!edge || e.pointerType !== "mouse" || e.buttons) return;
    const box = bounds();
    if (Math.abs(e.clientX - (edge === "left" ? box.left : box.right)) < 12) reveal(e);
  }

  function key(e) {
    if (!e.defaultPrevented && ["ArrowUp","ArrowDown","PageUp","PageDown","Home","End"," "].includes(e.key)) reveal(e);
  }

  thumb.onpointerdown = e => {
    if (e.button || !e.isPrimary) return;
    e.preventDefault();
    thumb.setPointerCapture(e.pointerId);
    drag = { y: e.clientY, top: port.scrollTop };
    reveal();
  };
  thumb.onpointermove = e => {
    if (!drag) return reveal();
    const travel = Math.floor((port.clientHeight - 12 - thumb.offsetHeight) / 7) * 7;
    if (travel > 0) port.scrollTop = drag.top + (e.clientY - drag.y) * (port.scrollHeight - port.clientHeight) / travel;
  };
  thumb.onlostpointercapture = () => { drag = null; reveal(); };
  thumb.onwheel = e => {
    e.preventDefault();
    port.scrollTop += e.deltaY * (e.deltaMode === 1 ? 18 : e.deltaMode === 2 ? port.clientHeight : 1);
    reveal();
  };
  const handlers = { wheel: reveal, touchmove: reveal, keydown: key, pointermove: approach, scroll };
  for (const [type, fn] of Object.entries(handlers)) node.addEventListener(type, fn, { passive: true });
  const observer = new ResizeObserver(scroll);
  observer.observe(node);
  if (edge === "viewport") window.addEventListener("scroll", scroll);
  return {
    update(next) {
      if (edge === next) return;
      hide();
      drag = null;
      window.removeEventListener("scroll", scroll);
      edge = next;
      port = edge === "viewport" ? document.scrollingElement : node;
      if (edge === "viewport") window.addEventListener("scroll", scroll);
    },
    destroy() {
      hide();
      window.removeEventListener("scroll", scroll);
      observer.disconnect();
      thumb.remove();
      for (const [type, fn] of Object.entries(handlers)) node.removeEventListener(type, fn);
    },
  };
}
