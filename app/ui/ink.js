// Stroke geometry for the screen. Mirrors crates/coolmus-render (tessellate.rs,
// paper.rs) and coolmus-core (Pen::width_at, effective_color, hit testing) so
// what you see matches the PDF and PNG export.

export const PAPER_COLOR = '#fdfdfb';
const RULE_COLOR = '#c9d8ea';
const MARGIN_COLOR = '#f0b4b4';
const RULE_SPACING = 32;
const GRID_SPACING = 24;
export const DEFAULT_PAGE = { width: 794, height: 1123 };
/** Space between stacked sheets (coolmus-core SHEET_GAP). */
export const SHEET_GAP = 24;

/**
 * The sheets as { x, y, w, h } rectangles in page units (coolmus-core
 * Page::sheet_rect): page.width × page.height each, or for a page drawn on
 * another PDF, that PDF's pages at their own sizes.
 */
export function sheetRects(page) {
  const sizes = page.background?.sheets ?? Array.from({ length: Math.max(1, page.sheets ?? 1) }, () => ({ width: page.width, height: page.height }));
  let y = 0;
  return sizes.map((s) => {
    const r = { x: 0, y, w: s.width, h: s.height };
    y += s.height + SHEET_GAP;
    return r;
  });
}
export const sheetCount = (page) => sheetRects(page).length;
/** Top edge of sheet `i`. */
export const sheetTop = (page, i) => (i < sheetCount(page) ? sheetRects(page)[i].y : i * (page.height + SHEET_GAP));
/** Height of all sheets with the gaps between them. */
export const totalHeight = (page) => {
  const rects = sheetRects(page);
  const last = rects[rects.length - 1];
  return last.y + last.h;
};
/** True if (x, y) is on one of the sheets. */
export const onSheet = (page, x, y) => sheetRects(page).some((r) => x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h);

/**
 * How many times wider than its shown size a pen draws: the width control
 * shows a marker's width divided by this, so switching between pen and
 * marker keeps the number while the marker draws much wider.
 */
export const widthScale = (style) => (style === 'Highlighter' ? 8 : 1);

export function widthAt(pen, pressure) {
  if (!pen.pressure_sensitive || pen.style === 'Highlighter') return pen.width;
  const p = Math.min(1, Math.max(0, pressure));
  const min = pen.style === 'Pencil' ? 0.15 : 0.35;
  return pen.width * (min + (1 - min) * p);
}

/** Opacity the pen's ink is drawn with, 0–1. */
export function effectiveAlpha(pen) {
  let a = pen.color.a;
  if (pen.style === 'Highlighter') a = Math.min(a, 90);
  else if (pen.style === 'Pencil') a = Math.min(a, 200);
  return a / 255;
}

export function effectiveColor(pen) {
  const c = pen.color;
  return `rgba(${c.r},${c.g},${c.b},${effectiveAlpha(pen)})`;
}

/** Splits a stroke into pieces {pts: [[x,y]], radii: []} by pen style. */
export function pieces(stroke) {
  const pen = stroke.pen;
  const src = [];
  for (const [x, y, p] of stroke.points) {
    const last = src[src.length - 1];
    if (last && Math.hypot(last.x - x, last.y - y) < 0.01) continue;
    src.push({ x, y, r: widthAt(pen, p) * 0.5 });
  }
  if (!src.length) return [];
  if (pen.style === 'Dashed') return dash(src, pen.width * 3 + 6, pen.width * 2 + 5);
  if (pen.style === 'Dotted') return dots(src, pen.width * 2 + 3);
  return [{ pts: src.map((p) => [p.x, p.y]), radii: src.map((p) => p.r) }];
}

const lerp = (a, b, t) => [[a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t], a.r + (b.r - a.r) * t];

function dash(src, on, off) {
  const out = [];
  let cur = { pts: [[src[0].x, src[0].y]], radii: [src[0].r] };
  let drawing = true;
  let remaining = on;
  for (let i = 0; i + 1 < src.length; i++) {
    const a = src[i], b = src[i + 1];
    const seg = Math.hypot(b.x - a.x, b.y - a.y);
    let pos = 0;
    while (seg - pos > remaining) {
      pos += remaining;
      const [p, r] = lerp(a, b, pos / seg);
      cur.pts.push(p);
      cur.radii.push(r);
      if (drawing) {
        out.push(cur);
        cur = { pts: [], radii: [] };
        remaining = off;
      } else {
        remaining = on;
      }
      drawing = !drawing;
    }
    remaining -= seg - pos;
    if (drawing) {
      cur.pts.push([b.x, b.y]);
      cur.radii.push(b.r);
    }
  }
  if (drawing && cur.pts.length) out.push(cur);
  return out;
}

function dots(src, spacing) {
  const out = [{ pts: [[src[0].x, src[0].y]], radii: [src[0].r] }];
  let remaining = spacing;
  for (let i = 0; i + 1 < src.length; i++) {
    const a = src[i], b = src[i + 1];
    const seg = Math.hypot(b.x - a.x, b.y - a.y);
    let pos = 0;
    while (seg - pos >= remaining) {
      pos += remaining;
      const [p, r] = lerp(a, b, pos / seg);
      out.push({ pts: [p], radii: [r] });
      remaining = spacing;
    }
    remaining -= seg - pos;
  }
  return out;
}

function normals(pts) {
  const n = pts.length;
  return pts.map((_, i) => {
    const a = pts[Math.max(0, i - 1)], b = pts[Math.min(n - 1, i + 1)];
    const dx = b[0] - a[0], dy = b[1] - a[1];
    const len = Math.hypot(dx, dy);
    return len < 1e-6 ? [0, 1] : [-dy / len, dx / len];
  });
}

/** Builds a fillable Path2D (page coordinates) for a stroke. */
export function strokePath(stroke) {
  const path = new Path2D();
  const roundCaps = stroke.pen.style !== 'Highlighter';
  for (const piece of pieces(stroke)) {
    const n = piece.pts.length;
    if (n === 1) {
      const [x, y] = piece.pts[0];
      path.moveTo(x + Math.max(piece.radii[0], 0.5), y);
      path.arc(x, y, Math.max(piece.radii[0], 0.5), 0, Math.PI * 2);
      path.closePath();
      continue;
    }
    const nm = normals(piece.pts);
    const P = piece.pts, R = piece.radii;
    path.moveTo(P[0][0] + nm[0][0] * R[0], P[0][1] + nm[0][1] * R[0]);
    for (let i = 1; i < n; i++) path.lineTo(P[i][0] + nm[i][0] * R[i], P[i][1] + nm[i][1] * R[i]);
    const e = n - 1;
    if (roundCaps) {
      const a = Math.atan2(nm[e][1], nm[e][0]);
      path.arc(P[e][0], P[e][1], R[e], a, a - Math.PI, true);
    }
    for (let i = e; i >= 0; i--) path.lineTo(P[i][0] - nm[i][0] * R[i], P[i][1] - nm[i][1] * R[i]);
    if (roundCaps) {
      const a = Math.atan2(-nm[0][1], -nm[0][0]);
      path.arc(P[0][0], P[0][1], R[0], a, a - Math.PI, true);
    }
    path.closePath();
  }
  return path;
}

export function bounds(stroke) {
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  for (const [x, y] of stroke.points) {
    if (x < minX) minX = x;
    if (y < minY) minY = y;
    if (x > maxX) maxX = x;
    if (y > maxY) maxY = y;
  }
  const m = stroke.pen.width * 0.5 + 1;
  return { minX: minX - m, minY: minY - m, maxX: maxX + m, maxY: maxY + m };
}

/**
 * Where the last line of a page's content starts, given its items' bounds:
 * the top of the lowest one. Of a tall one (a big picture) only the last
 * `most` is kept, and of a flat one (a dash, a dot) a line's height.
 */
export function endOfContent(items, most, line = 40) {
  if (!items.length) return 0;
  const last = items.reduce((a, b) => (b.maxY > a.maxY ? b : a));
  return Math.max(0, last.maxY - Math.max(line, Math.min(most, last.maxY - last.minY)));
}

function distSqSeg(px, py, a, b) {
  const dx = b[0] - a[0], dy = b[1] - a[1];
  const len = dx * dx + dy * dy;
  const t = len < 1e-9 ? 0 : Math.min(1, Math.max(0, ((px - a[0]) * dx + (py - a[1]) * dy) / len));
  const cx = a[0] + t * dx, cy = a[1] + t * dy;
  return (px - cx) ** 2 + (py - cy) ** 2;
}

export function hit(stroke, x, y, radius) {
  const reach = radius + stroke.pen.width * 0.5;
  const r2 = reach * reach;
  const pts = stroke.points;
  if (pts.length === 1) return (pts[0][0] - x) ** 2 + (pts[0][1] - y) ** 2 <= r2;
  for (let i = 0; i + 1 < pts.length; i++) if (distSqSeg(x, y, pts[i], pts[i + 1]) <= r2) return true;
  return false;
}

/**
 * What is left of `stroke` after an eraser of radius `radius` at (cx, cy):
 * null if it doesn't touch the stroke, else the point lists of the pieces on
 * either side (empty if nothing is left). The stroke is cut where its center
 * line meets the eraser's reach (the radius plus half the pen width, as in
 * `hit`), so the ink inside the eraser goes.
 */
export function cutStroke(stroke, cx, cy, radius) {
  if (!hit(stroke, cx, cy, radius)) return null;
  const reach = radius + stroke.pen.width * 0.5;
  const r2 = reach * reach;
  const pts = stroke.points;
  const isOut = (p) => (p[0] - cx) ** 2 + (p[1] - cy) ** 2 >= r2;
  const at = (a, b, t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
  const pieces = [];
  let out = isOut(pts[0]);
  let cur = out ? [pts[0]] : [];
  for (let i = 0; i + 1 < pts.length; i++) {
    const a = pts[i], b = pts[i + 1];
    // Where the segment crosses the eraser's edge: |a + t(b - a) - c| = reach.
    const dx = b[0] - a[0], dy = b[1] - a[1], fx = a[0] - cx, fy = a[1] - cy;
    const A = dx * dx + dy * dy, B = 2 * (fx * dx + fy * dy), C = fx * fx + fy * fy - r2;
    const disc = B * B - 4 * A * C;
    if (A > 1e-12 && disc > 0) {
      const sq = Math.sqrt(disc);
      for (const t of [(-B - sq) / (2 * A), (-B + sq) / (2 * A)]) {
        if (t <= 0 || t >= 1) continue;
        if (out) {
          cur.push(at(a, b, t)); // into the eraser: this piece ends here
          pieces.push(cur);
          cur = [];
        } else cur = [at(a, b, t)]; // out of it: a new piece starts
        out = !out;
      }
    }
    if (out) cur.push(b);
  }
  if (out) pieces.push(cur);
  // Crumbs too small to see are dropped.
  const length = (ps) => ps.reduce((sum, p, i) => (i ? sum + Math.hypot(p[0] - ps[i - 1][0], p[1] - ps[i - 1][1]) : 0), 0);
  return pieces.filter((ps) => ps.length > 1 && length(ps) > 0.5);
}

/**
 * Input smoothing for a stroke being drawn. Samples go through low-latency
 * exponential smoothing and a minimum-distance filter, then `points` holds
 * them evened out: each point is the Gaussian-weighted average of its
 * neighbours by arc length (sigma `sigma`), which irons out the digitizer
 * jitter a pen shows on a slow straight line. The window narrows towards the
 * ends so they stay put, and only the tail the newest sample reaches is redone:
 * `points` before index `settled` no longer change.
 *
 * With `inkWidth` (the pen's width) the pressure is also evened out to look
 * like a real pen: see EVENNESS and `finish`. That is stored in the points, so
 * pages already written keep their look.
 */
// Some pens report a light touch for the start of each stroke and a hard one
// until they lift, which draws faint starts and blunt ends. Ink from a good
// tablet has a full start, a steady body and a tapered end.
/** The least ink pressure, for the lightest touch; the rest follows the pen. */
const EVENNESS = 0.5;
/** Lengths, in pen widths, of the start brought up to the stroke's weight and of the tapered end. */
const START = 4, END = 5;

export class Smoother {
  constructor(strength, minDistance, sigma, inkWidth = 0) {
    this.inkWidth = inkWidth;
    this.a = 1 - Math.min(0.95, Math.max(0, strength));
    this.min = minDistance;
    this.sigma = sigma;
    this.raw = [];
    this.s = []; // arc length up to each raw point
    this.points = [];
    this.settled = 0;
  }
  push([x, y, p]) {
    const raw = this.raw, n = raw.length;
    if (this.inkWidth) p = EVENNESS + (1 - EVENNESS) * p;
    let q = [x, y, p];
    if (n) {
      const l = raw[n - 1];
      q = [l[0] + (x - l[0]) * this.a, l[1] + (y - l[1]) * this.a, l[2] + (p - l[2]) * this.a];
      if (Math.hypot(q[0] - l[0], q[1] - l[1]) < this.min) return;
    }
    this.s.push(n ? this.s[n - 1] + Math.hypot(q[0] - raw[n - 1][0], q[1] - raw[n - 1][1]) : 0);
    raw.push(q);
    const reach = 3 * this.sigma, end = this.s[n];
    let i = n;
    while (i > 0 && end - this.s[i - 1] < reach) i--;
    if (end < START * this.inkWidth) i = 0; // the start's weight isn't known yet
    this.points.length = this.settled;
    for (let k = this.settled; k <= n; k++) this.points.push(this.weighted(k));
    this.settled = i;
  }
  /** Point `k` evened out; near the start, as heavy as the stroke soon gets. */
  weighted(k) {
    const q = this.fair(k);
    const start = START * this.inkWidth;
    if (this.s[k] >= start) return q;
    let p = q[2];
    for (let j = k; j < this.raw.length && this.s[j] <= start; j++) p = Math.max(p, this.raw[j][2]);
    return [q[0], q[1], p];
  }
  /** The pen lifted: tapers the end, over at most a third of the stroke. */
  finish() {
    const { points, s } = this, n = points.length - 1;
    if (!this.inkWidth || n < 1) return;
    const len = Math.min(END * this.inkWidth, s[n] / 3);
    for (let k = n; k >= 0 && s[n] - s[k] < len; k--) {
      const [x, y, p] = points[k];
      points[k] = [x, y, (p * (s[n] - s[k])) / len];
    }
  }
  fair(k) {
    const { raw, s } = this;
    const w = Math.min(3 * this.sigma, s[k], s[s.length - 1] - s[k]);
    if (w <= 0) return raw[k];
    const d = 2 * (w / 3) ** 2;
    let x = 0, y = 0, p = 0, sum = 0;
    for (let j = k; j >= 0 && s[k] - s[j] <= w; j--) {
      const f = Math.exp(-((s[k] - s[j]) ** 2) / d);
      x += raw[j][0] * f; y += raw[j][1] * f; p += raw[j][2] * f; sum += f;
    }
    for (let j = k + 1; j < raw.length && s[j] - s[k] <= w; j++) {
      const f = Math.exp(-((s[j] - s[k]) ** 2) / d);
      x += raw[j][0] * f; y += raw[j][1] * f; p += raw[j][2] * f; sum += f;
    }
    return [x / sum, y / sum, p / sum];
  }
}

const LEVEL_SNAP = (3 * Math.PI) / 180; // lines this close to level or upright become exactly so

/**
 * The stroke as a straight line from its first point to `end`, if it is
 * nearly straight already (no point strays more than a tenth of its length
 * from that line) and at least `min` long; else null.
 */
export function straightLine(points, end, min) {
  const [x0, y0] = points[0];
  const len = Math.hypot(end[0] - x0, end[1] - y0);
  if (len < min) return null;
  const nx = -(end[1] - y0) / len, ny = (end[0] - x0) / len;
  if (points.some(([x, y]) => Math.abs((x - x0) * nx + (y - y0) * ny) > len * 0.1)) return null;
  const pressure = points.reduce((sum, q) => sum + q[2], 0) / points.length;
  return linePoints(points[0], end, pressure);
}

/** Points of an even line from `start` to `end` with one pressure, snapped level or upright when close. */
export function linePoints([x0, y0], [x1, y1], pressure) {
  const len = Math.hypot(x1 - x0, y1 - y0);
  const a = Math.atan2(y1 - y0, x1 - x0);
  const right = Math.round(a / (Math.PI / 2)) * (Math.PI / 2);
  if (Math.abs(a - right) < LEVEL_SNAP) [x1, y1] = [x0 + len * Math.cos(right), y0 + len * Math.sin(right)];
  // Many points, not two, so dashes, the eraser and cutting work as on any stroke.
  const n = Math.max(1, Math.ceil(len / 4));
  return Array.from({ length: n + 1 }, (_, i) => [x0 + ((x1 - x0) * i) / n, y0 + ((y1 - y0) * i) / n, pressure]);
}

/** Draws the paper pattern of every visible sheet (view in page coordinates). */
export function drawPaper(ctx, page, view, zoom) {
  if (page.background) return; // the PDF underneath is the paper
  for (const r of sheetRects(page)) {
    if (r.y > view.maxY || r.y + r.h < view.minY) continue;
    ctx.save();
    ctx.translate(0, r.y);
    sheetPaper(ctx, page, { ...view, minY: view.minY - r.y, maxY: view.maxY - r.y }, zoom);
    ctx.restore();
  }
}

/** The paper pattern of one sheet, in sheet coordinates. */
function sheetPaper(ctx, page, view, zoom) {
  const lw = Math.max(0.5, 1) / zoom;
  const { minX, minY, maxX, maxY } = view;
  const W = page.width;
  const H = page.height;
  ctx.lineWidth = lw;
  if (page.paper === 'Lined') {
    ctx.strokeStyle = RULE_COLOR;
    ctx.beginPath();
    for (let y = RULE_SPACING * 3; y < H; y += RULE_SPACING) {
      if (y < minY || y > maxY) continue;
      ctx.moveTo(0, y);
      ctx.lineTo(W, y);
    }
    ctx.stroke();
    ctx.strokeStyle = MARGIN_COLOR;
    ctx.beginPath();
    ctx.moveTo(80, 0);
    ctx.lineTo(80, H);
    ctx.stroke();
  } else if (page.paper === 'Grid') {
    ctx.strokeStyle = RULE_COLOR;
    ctx.beginPath();
    for (let y = GRID_SPACING; y < H; y += GRID_SPACING) {
      if (y < minY || y > maxY) continue;
      ctx.moveTo(0, y);
      ctx.lineTo(W, y);
    }
    for (let x = GRID_SPACING; x < W; x += GRID_SPACING) {
      if (x < minX || x > maxX) continue;
      ctx.moveTo(x, 0);
      ctx.lineTo(x, H);
    }
    ctx.stroke();
  } else if (page.paper === 'Dotted') {
    ctx.fillStyle = RULE_COLOR;
    const r = Math.max(1.2, 0.6 / zoom);
    ctx.beginPath();
    for (let y = GRID_SPACING; y < H; y += GRID_SPACING) {
      if (y < minY || y > maxY) continue;
      for (let x = GRID_SPACING; x < W; x += GRID_SPACING) {
        if (x < minX || x > maxX) continue;
        ctx.moveTo(x + r, y);
        ctx.arc(x, y, r, 0, Math.PI * 2);
      }
    }
    ctx.fill();
  }
}
