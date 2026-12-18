// Position the guide outside the highlighted control, even on a narrow phone.
export function placement(rect, width, height, cardWidth) {
  const edge = 10, gap = 18;
  const left = Math.max(edge, width - edge - cardWidth);
  const above = Math.floor(rect.top - gap - edge);
  const below = Math.floor(height - rect.bottom - gap - edge);
  if (rect.right + gap <= left) return { left, bottom: edge, maxHeight: height - 2 * edge, arrow: "right" };
  if (rect.left >= edge + cardWidth + gap) return { left: edge, bottom: edge, maxHeight: height - 2 * edge, arrow: "left" };
  if (Math.max(above, below) < 144) return null;
  return above > below
    ? { left, bottom: height - rect.top + gap, maxHeight: above, arrow: "top" }
    : { left, bottom: edge, maxHeight: below, arrow: "bottom" };
}
