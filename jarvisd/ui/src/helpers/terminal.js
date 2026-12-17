// Лёгкий VT100 / xterm-256color терминал поверх HTML5 Canvas (совместим со строгим CSP).

const ANSI16 = [
  "#1c1d24", "#e06c75", "#7fd18b", "#e5c07b", "#61afef", "#c678dd", "#56b6c2", "#d8dce6",
  "#5c6370", "#f28b93", "#98e4a3", "#f4d799", "#82c4ff", "#da9af0", "#76d4df", "#ffffff",
];

const DEFAULT_FG = "#e8eaef";
const DEFAULT_BG = "#111217";
const CURSOR_BG = "#ff9944";
const CURSOR_FG = "#111217";
const SELECT_BG = "rgba(255, 153, 68, 0.28)";
const MAX_SCROLLBACK = 1500;

function color256(n) {
  if (n < 16) return ANSI16[n] || DEFAULT_FG;
  if (n < 232) {
    const c = n - 16;
    const steps = [0, 95, 135, 175, 215, 255];
    const r = steps[Math.floor(c / 36)];
    const g = steps[Math.floor((c % 36) / 6)];
    const b = steps[c % 6];
    return `rgb(${r},${g},${b})`;
  }
  const v = 8 + (n - 232) * 10;
  return `rgb(${v},${v},${v})`;
}

function emptyCell(attr) {
  return { ch: " ", fg: attr?.fg ?? null, bg: attr?.bg ?? null, bold: false, dim: false, italic: false, ul: false, inv: false };
}

function blankRow(cols, attr) {
  const row = new Array(cols);
  for (let i = 0; i < cols; i++) row[i] = { ch: " ", fg: null, bg: attr?.bg ?? null, bold: false, dim: false, italic: false, ul: false, inv: false };
  return row;
}

function cloneAttr(a) {
  return { fg: a.fg, bg: a.bg, bold: a.bold, dim: a.dim, italic: a.italic, ul: a.ul, inv: a.inv };
}

export function encodeKeyEvent(event, appCursor = false) {
  if (event.isComposing || event.key === "Process" || event.key === "Dead") return null;

  const k = event.key;
  const ctrl = event.ctrlKey;
  const alt = event.altKey;
  const shift = event.shiftKey;

  // Разрешаем Ctrl+V / Cmd+V (вставка), Cmd+C и системные шорткаты панели (Ctrl+K, F5, F11, F12).
  if ((ctrl || event.metaKey) && !alt && !shift && (k.toLowerCase() === "v" || k.toLowerCase() === "k")) return null;
  if (event.metaKey && !ctrl && !alt && k.toLowerCase() === "c") return null;

  const prefix = alt ? "\x1b" : "";
  switch (k) {
    case "Enter": return prefix + "\r";
    case "Backspace": return prefix + "\x7f";
    case "Tab": return shift ? "\x1b[Z" : prefix + "\t";
    case "Escape": return "\x1b";
    case "ArrowUp": return appCursor ? "\x1bOA" : "\x1b[A";
    case "ArrowDown": return appCursor ? "\x1bOB" : "\x1b[B";
    case "ArrowRight": return appCursor ? "\x1bOC" : "\x1b[C";
    case "ArrowLeft": return appCursor ? "\x1bOD" : "\x1b[D";
    case "Home": return appCursor ? "\x1bOH" : "\x1b[H";
    case "End": return appCursor ? "\x1bOF" : "\x1b[F";
    case "Insert": return "\x1b[2~";
    case "Delete": return "\x1b[3~";
    case "PageUp": return "\x1b[5~";
    case "PageDown": return "\x1b[6~";
    case "F1": return "\x1bOP";
    case "F2": return "\x1bOQ";
    case "F3": return "\x1bOR";
    case "F4": return "\x1bOS";
    case "F6": return "\x1b[17~";
    case "F7": return "\x1b[18~";
    case "F8": return "\x1b[19~";
    case "F9": return "\x1b[20~";
    case "F10": return "\x1b[21~";
    default: break;
  }

  if (ctrl && !alt && !shift && k.length === 1) {
    if (event.code === "KeyC") return "\x03";
    const u = k.toUpperCase().charCodeAt(0);
    if (u >= 64 && u <= 95) return String.fromCharCode(u - 64);
    if (k === " ") return "\x00";
  }

  if (alt && !ctrl && k.length === 1) {
    return "\x1b" + k;
  }

  return null;
}

export function createTerminal(canvas, { onReply, onResize, onTitle } = {}) {
  const ctx = canvas.getContext("2d", { alpha: false });
  let utf8 = new TextDecoder("utf-8", { fatal: false });

  let cols = 100;
  let rows = 28;
  let scrollTop = 0;
  let scrollBottom = rows - 1;

  let attr = { fg: null, bg: null, bold: false, dim: false, italic: false, ul: false, inv: false };
  let curRow = 0;
  let curCol = 0;
  let pendingWrap = false;
  let cursorVisible = true;
  let appCursor = false;
  let focused = false;
  let blinkOn = true;

  let altActive = false;
  let savedMain = null;
  let savedCursor = { r: 0, c: 0, attr: cloneAttr(attr) };
  let scrollback = [];
  let lines = Array.from({ length: rows }, () => blankRow(cols));
  let scrollOffset = 0;

  let selection = null;
  let dragging = false;

  // Состояние конечного автомата парсера ANSI.
  let state = 0; // 0=normal, 1=ESC, 2=CSI, 3=OSC, 4=OSC_ESC, 5=CHARSET
  let csiPriv = "";
  let csiBuf = "";
  let oscBuf = "";

  // Метрики шрифта и размеры ячейки.
  const padX = 12;
  const padY = 10;
  const fontSize = 13.5;
  const fontFamily = 'ui-monospace, "Cascadia Mono", "JetBrains Mono", Menlo, Consolas, monospace';
  const baseFont = `${fontSize}px ${fontFamily}`;
  ctx.font = baseFont;
  let cellW = Math.max(7, Math.ceil(ctx.measureText("M").width * 10) / 10);
  let cellH = Math.round(fontSize * 1.42);

  let rafPending = false;
  let resizeTimer = 0;

  function scheduleDraw() {
    if (rafPending) return;
    rafPending = true;
    requestAnimationFrame(() => {
      rafPending = false;
      draw();
    });
  }

  function makeScreen(newCols, newRows, srcLines) {
    const out = Array.from({ length: newRows }, (_, r) => {
      const row = blankRow(newCols);
      const old = srcLines[r];
      if (old) {
        const copyLen = Math.min(newCols, old.length);
        for (let c = 0; c < copyLen; c++) row[c] = old[c];
      }
      return row;
    });
    return out;
  }

  function setDimensions(nextCols, nextRows, notify = true) {
    const c = Math.max(20, Math.min(300, nextCols));
    const r = Math.max(6, Math.min(120, nextRows));
    if (c === cols && r === rows) return;

    if (!altActive && r < rows) {
      // When the toolbar wraps after connecting, discard spare rows below the cursor first.
      const drop = Math.max(0, curRow + 1 - r);
      for (let i = 0; i < drop; i++) {
        scrollback.push(lines.shift());
        if (scrollback.length > MAX_SCROLLBACK) scrollback.shift();
        curRow = Math.max(0, curRow - 1);
      }
    }

    cols = c;
    rows = r;
    lines = makeScreen(cols, rows, lines);
    if (savedMain) {
      savedMain.lines = makeScreen(cols, rows, savedMain.lines);
      savedMain.curRow = Math.min(rows - 1, savedMain.curRow);
      savedMain.curCol = Math.min(cols - 1, savedMain.curCol);
    }
    curRow = Math.max(0, Math.min(rows - 1, curRow));
    curCol = Math.max(0, Math.min(cols - 1, curCol));
    scrollTop = 0;
    scrollBottom = rows - 1;
    pendingWrap = false;
    selection = null;
    scrollOffset = Math.min(scrollOffset, altActive ? 0 : scrollback.length);
    scheduleDraw();
    if (notify) onResize?.(cols, rows);
  }

  function scrollRegionUp(n = 1) {
    for (let i = 0; i < n; i++) {
      const topLine = lines[scrollTop];
      if (!altActive && scrollTop === 0 && scrollBottom === rows - 1 && topLine) {
        scrollback.push(topLine);
        if (scrollback.length > MAX_SCROLLBACK) scrollback.shift();
        if (scrollOffset > 0) scrollOffset = Math.min(scrollback.length, scrollOffset + 1);
      }
      for (let r = scrollTop; r < scrollBottom; r++) lines[r] = lines[r + 1];
      lines[scrollBottom] = blankRow(cols, attr);
    }
  }

  function scrollRegionDown(n = 1) {
    for (let i = 0; i < n; i++) {
      for (let r = scrollBottom; r > scrollTop; r--) lines[r] = lines[r - 1];
      lines[scrollTop] = blankRow(cols, attr);
    }
  }

  function lineFeed() {
    pendingWrap = false;
    if (curRow === scrollBottom) {
      scrollRegionUp(1);
    } else if (curRow < rows - 1) {
      curRow++;
    }
  }

  function reverseIndex() {
    pendingWrap = false;
    if (curRow === scrollTop) {
      scrollRegionDown(1);
    } else if (curRow > 0) {
      curRow--;
    }
  }

  function putChar(ch) {
    if (pendingWrap) {
      curCol = 0;
      lineFeed();
    }
    if (!lines[curRow]) lines[curRow] = blankRow(cols);
    lines[curRow][curCol] = {
      ch,
      fg: attr.fg,
      bg: attr.bg,
      bold: attr.bold,
      dim: attr.dim,
      italic: attr.italic,
      ul: attr.ul,
      inv: attr.inv,
    };
    if (curCol >= cols - 1) {
      pendingWrap = true;
    } else {
      curCol++;
    }
  }

  function enterAltScreen(saveCur) {
    if (saveCur) {
      savedCursor = { r: curRow, c: curCol, attr: cloneAttr(attr) };
    }
    if (altActive) return;
    altActive = true;
    savedMain = {
      lines,
      curRow,
      curCol,
      scrollTop,
      scrollBottom,
      pendingWrap,
    };
    lines = Array.from({ length: rows }, () => blankRow(cols));
    curRow = 0;
    curCol = 0;
    scrollTop = 0;
    scrollBottom = rows - 1;
    pendingWrap = false;
    scrollOffset = 0;
    selection = null;
  }

  function leaveAltScreen(restoreCur) {
    if (!altActive || !savedMain) return;
    altActive = false;
    lines = makeScreen(cols, rows, savedMain.lines);
    curRow = Math.min(rows - 1, savedMain.curRow);
    curCol = Math.min(cols - 1, savedMain.curCol);
    scrollTop = 0;
    scrollBottom = rows - 1;
    pendingWrap = false;
    savedMain = null;
    if (restoreCur) {
      curRow = Math.max(0, Math.min(rows - 1, savedCursor.r));
      curCol = Math.max(0, Math.min(cols - 1, savedCursor.c));
      attr = cloneAttr(savedCursor.attr);
    }
    selection = null;
  }

  function applySgr(nums) {
    const args = nums.length ? nums : [0];
    for (let i = 0; i < args.length; i++) {
      const p = args[i];
      if (p === 0) {
        attr = { fg: null, bg: null, bold: false, dim: false, italic: false, ul: false, inv: false };
      } else if (p === 1) attr.bold = true;
      else if (p === 2) attr.dim = true;
      else if (p === 3) attr.italic = true;
      else if (p === 4) attr.ul = true;
      else if (p === 7) attr.inv = true;
      else if (p === 22) { attr.bold = false; attr.dim = false; }
      else if (p === 23) attr.italic = false;
      else if (p === 24) attr.ul = false;
      else if (p === 27) attr.inv = false;
      else if (p >= 30 && p <= 37) attr.fg = ANSI16[p - 30];
      else if (p === 39) attr.fg = null;
      else if (p >= 40 && p <= 47) attr.bg = ANSI16[p - 40];
      else if (p === 49) attr.bg = null;
      else if (p >= 90 && p <= 97) attr.fg = ANSI16[8 + (p - 90)];
      else if (p >= 100 && p <= 107) attr.bg = ANSI16[8 + (p - 100)];
      else if (p === 38 || p === 48) {
        const isFg = p === 38;
        const mode = args[i + 1];
        if (mode === 5 && i + 2 < args.length) {
          const c = color256(Math.max(0, Math.min(255, args[i + 2])));
          if (isFg) attr.fg = c; else attr.bg = c;
          i += 2;
        } else if (mode === 2 && i + 4 < args.length) {
          const r = Math.max(0, Math.min(255, args[i + 2]));
          const g = Math.max(0, Math.min(255, args[i + 3]));
          const b = Math.max(0, Math.min(255, args[i + 4]));
          const c = `rgb(${r},${g},${b})`;
          if (isFg) attr.fg = c; else attr.bg = c;
          i += 4;
        }
      }
    }
  }

  function execCsi(finalChar) {
    const raw = csiBuf;
    const nums = raw === "" ? [] : raw.split(";").map((s) => (s === "" ? 0 : parseInt(s, 10) || 0));
    const n1 = (def = 1) => (!nums.length || nums[0] === 0 ? def : nums[0]);
    const n0 = (def = 0) => (!nums.length ? def : nums[0]);

    if (csiPriv === "?") {
      if (finalChar === "h" || finalChar === "l") {
        const enable = finalChar === "h";
        for (const m of nums) {
          if (m === 1) appCursor = enable;
          else if (m === 25) cursorVisible = enable;
          else if (m === 47 || m === 1047) {
            if (enable) enterAltScreen(false); else leaveAltScreen(false);
          } else if (m === 1049) {
            if (enable) enterAltScreen(true); else leaveAltScreen(true);
          }
        }
      }
      return;
    }
    if (csiPriv !== "") return;

    switch (finalChar) {
      case "A":
        pendingWrap = false;
        curRow = Math.max(scrollTop, curRow - n1(1));
        break;
      case "B":
        pendingWrap = false;
        curRow = Math.min(scrollBottom, curRow + n1(1));
        break;
      case "C":
        pendingWrap = false;
        curCol = Math.min(cols - 1, curCol + n1(1));
        break;
      case "D":
        pendingWrap = false;
        curCol = Math.max(0, curCol - n1(1));
        break;
      case "E":
        pendingWrap = false;
        curRow = Math.min(rows - 1, curRow + n1(1));
        curCol = 0;
        break;
      case "F":
        pendingWrap = false;
        curRow = Math.max(0, curRow - n1(1));
        curCol = 0;
        break;
      case "G":
      case "`":
        pendingWrap = false;
        curCol = Math.max(0, Math.min(cols - 1, n1(1) - 1));
        break;
      case "d":
        pendingWrap = false;
        curRow = Math.max(0, Math.min(rows - 1, n1(1) - 1));
        break;
      case "H":
      case "f": {
        pendingWrap = false;
        const r = Math.max(1, nums[0] || 1) - 1;
        const c = Math.max(1, nums[1] || 1) - 1;
        curRow = Math.min(rows - 1, r);
        curCol = Math.min(cols - 1, c);
        break;
      }
      case "J": {
        const m = n0(0);
        if (m === 0) {
          for (let c = curCol; c < cols; c++) lines[curRow][c] = emptyCell(attr);
          for (let r = curRow + 1; r < rows; r++) lines[r] = blankRow(cols, attr);
        } else if (m === 1) {
          for (let r = 0; r < curRow; r++) lines[r] = blankRow(cols, attr);
          for (let c = 0; c <= curCol; c++) lines[curRow][c] = emptyCell(attr);
        } else if (m === 2 || m === 3) {
          for (let r = 0; r < rows; r++) lines[r] = blankRow(cols, attr);
          if (m === 3) scrollback = [];
          scrollOffset = 0;
        }
        break;
      }
      case "K": {
        const m = n0(0);
        if (m === 0) {
          for (let c = curCol; c < cols; c++) lines[curRow][c] = emptyCell(attr);
        } else if (m === 1) {
          for (let c = 0; c <= curCol; c++) lines[curRow][c] = emptyCell(attr);
        } else if (m === 2) {
          lines[curRow] = blankRow(cols, attr);
        }
        break;
      }
      case "X": {
        const count = Math.min(cols - curCol, n1(1));
        for (let i = 0; i < count; i++) lines[curRow][curCol + i] = emptyCell(attr);
        break;
      }
      case "L": {
        const count = Math.min(scrollBottom - curRow + 1, n1(1));
        for (let i = 0; i < count; i++) {
          for (let r = scrollBottom; r > curRow; r--) lines[r] = lines[r - 1];
          lines[curRow] = blankRow(cols, attr);
        }
        pendingWrap = false;
        break;
      }
      case "M": {
        const count = Math.min(scrollBottom - curRow + 1, n1(1));
        for (let i = 0; i < count; i++) {
          for (let r = curRow; r < scrollBottom; r++) lines[r] = lines[r + 1];
          lines[scrollBottom] = blankRow(cols, attr);
        }
        pendingWrap = false;
        break;
      }
      case "@": {
        const count = Math.min(cols - curCol, n1(1));
        const row = lines[curRow];
        for (let c = cols - 1; c >= curCol + count; c--) row[c] = row[c - count];
        for (let c = curCol; c < curCol + count; c++) row[c] = emptyCell(attr);
        break;
      }
      case "P": {
        const count = Math.min(cols - curCol, n1(1));
        const row = lines[curRow];
        for (let c = curCol; c < cols - count; c++) row[c] = row[c + count];
        for (let c = cols - count; c < cols; c++) row[c] = emptyCell(attr);
        break;
      }
      case "S":
        scrollRegionUp(n1(1));
        break;
      case "T":
        scrollRegionDown(n1(1));
        break;
      case "r": {
        const top = Math.max(1, nums[0] || 1) - 1;
        const bot = Math.min(rows, nums[1] || rows) - 1;
        if (top < bot) {
          scrollTop = top;
          scrollBottom = bot;
        } else {
          scrollTop = 0;
          scrollBottom = rows - 1;
        }
        curRow = 0;
        curCol = 0;
        pendingWrap = false;
        break;
      }
      case "s":
        savedCursor = { r: curRow, c: curCol, attr: cloneAttr(attr) };
        break;
      case "u":
        curRow = Math.max(0, Math.min(rows - 1, savedCursor.r));
        curCol = Math.max(0, Math.min(cols - 1, savedCursor.c));
        attr = cloneAttr(savedCursor.attr);
        pendingWrap = false;
        break;
      case "m":
        applySgr(nums);
        break;
      case "n":
        if (n0(0) === 5) onReply?.("\x1b[0n");
        else if (n0(0) === 6) onReply?.(`\x1b[${curRow + 1};${curCol + 1}R`);
        break;
      case "c":
        if (n0(0) === 0) onReply?.("\x1b[?1;2c");
        break;
      default:
        break;
    }
  }

  function handleOsc(raw) {
    const idx = raw.indexOf(";");
    if (idx === -1) return;
    const code = raw.slice(0, idx);
    if (code === "0" || code === "2") {
      onTitle?.(raw.slice(idx + 1));
    }
  }

  function resetAll() {
    utf8 = new TextDecoder("utf-8", { fatal: false });
    attr = { fg: null, bg: null, bold: false, dim: false, italic: false, ul: false, inv: false };
    altActive = false;
    savedMain = null;
    scrollback = [];
    lines = Array.from({ length: rows }, () => blankRow(cols));
    curRow = 0;
    curCol = 0;
    scrollTop = 0;
    scrollBottom = rows - 1;
    pendingWrap = false;
    cursorVisible = true;
    appCursor = false;
    scrollOffset = 0;
    selection = null;
    state = 0;
    csiPriv = "";
    csiBuf = "";
    oscBuf = "";
    scheduleDraw();
  }

  function writeBytes(bytes) {
    const text = bytes instanceof Uint8Array ? utf8.decode(bytes, { stream: true }) : String(bytes);
    const wasAtBottom = scrollOffset === 0;
    for (let i = 0; i < text.length; i++) {
      const ch = text[i];
      const code = ch.charCodeAt(0);

      if (state === 5) {
        state = 0;
        continue;
      }
      if (state === 3) {
        if (code === 7) {
          handleOsc(oscBuf);
          oscBuf = "";
          state = 0;
        } else if (code === 27) {
          state = 4;
        } else if (oscBuf.length < 1024) {
          oscBuf += ch;
        }
        continue;
      }
      if (state === 4) {
        if (ch === "\\") {
          handleOsc(oscBuf);
          oscBuf = "";
          state = 0;
        } else {
          oscBuf += "\x1b" + ch;
          state = 3;
        }
        continue;
      }
      if (state === 1) {
        if (ch === "[") {
          state = 2;
          csiPriv = "";
          csiBuf = "";
        } else if (ch === "]") {
          state = 3;
          oscBuf = "";
        } else if (ch === "(" || ch === ")" || ch === "*" || ch === "+") {
          state = 5;
        } else if (ch === "7") {
          savedCursor = { r: curRow, c: curCol, attr: cloneAttr(attr) };
          state = 0;
        } else if (ch === "8") {
          curRow = Math.max(0, Math.min(rows - 1, savedCursor.r));
          curCol = Math.max(0, Math.min(cols - 1, savedCursor.c));
          attr = cloneAttr(savedCursor.attr);
          pendingWrap = false;
          state = 0;
        } else if (ch === "M") {
          reverseIndex();
          state = 0;
        } else if (ch === "D") {
          lineFeed();
          state = 0;
        } else if (ch === "E") {
          curCol = 0;
          lineFeed();
          state = 0;
        } else if (ch === "c") {
          resetAll();
        } else {
          state = 0;
        }
        continue;
      }
      if (state === 2) {
        if (code >= 0x30 && code <= 0x3b) {
          csiBuf += ch;
        } else if (code >= 0x3c && code <= 0x3f) {
          if (csiBuf === "" && csiPriv === "") csiPriv = ch;
        } else if (code >= 0x20 && code <= 0x2f) {
          // игнорируем промежуточные байты CSI
        } else if (code >= 0x40 && code <= 0x7e) {
          execCsi(ch);
          state = 0;
        } else if (code === 27) {
          state = 1;
        } else if (code < 0x20) {
          // управляющие символы внутри CSI игнорируем
        } else {
          state = 0;
        }
        continue;
      }

      if (code === 27) {
        state = 1;
      } else if (code === 13) {
        curCol = 0;
        pendingWrap = false;
      } else if (code === 10 || code === 11 || code === 12) {
        lineFeed();
      } else if (code === 8) {
        pendingWrap = false;
        if (curCol > 0) curCol--;
      } else if (code === 9) {
        pendingWrap = false;
        curCol = Math.min(cols - 1, (Math.floor(curCol / 8) + 1) * 8);
      } else if (code < 32 || code === 127) {
        // прочие C0 (BEL, NUL, DEL) пропускаем
      } else {
        putChar(ch);
      }
    }
    if (wasAtBottom && !altActive) scrollOffset = 0;
    scheduleDraw();
  }

  function combinedLines() {
    return altActive ? lines : [...scrollback, ...lines];
  }

  function visibleRowAt(visRow) {
    const all = combinedLines();
    const start = Math.max(0, all.length - rows - scrollOffset);
    return all[start + visRow] || null;
  }

  function normalizedSelection() {
    if (!selection) return null;
    const { sr, sc, er, ec, singleCell } = selection;
    if (sr === er && sc === ec && !singleCell) return null;
    if (sr < er || (sr === er && sc <= ec)) return { r0: sr, c0: sc, r1: er, c1: ec };
    return { r0: er, c0: ec, r1: sr, c1: sc };
  }

  function cellInSelection(absRow, col, sel) {
    if (!sel) return false;
    if (absRow < sel.r0 || absRow > sel.r1) return false;
    if (absRow === sel.r0 && absRow === sel.r1) return col >= sel.c0 && col <= sel.c1;
    if (absRow === sel.r0) return col >= sel.c0;
    if (absRow === sel.r1) return col <= sel.c1;
    return true;
  }

  function draw() {
    const rect = canvas.getBoundingClientRect();
    const cssW = Math.max(1, rect.width || canvas.clientWidth || 640);
    const cssH = Math.max(1, rect.height || canvas.clientHeight || 400);
    const dpr = Math.min(window.devicePixelRatio || 1, 2.5);
    const targetW = Math.max(1, Math.floor(cssW * dpr));
    const targetH = Math.max(1, Math.floor(cssH * dpr));
    if (canvas.width !== targetW || canvas.height !== targetH) {
      canvas.width = targetW;
      canvas.height = targetH;
    }

    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.fillStyle = DEFAULT_BG;
    ctx.fillRect(0, 0, cssW, cssH);

    const all = combinedLines();
    const startIdx = Math.max(0, all.length - rows - scrollOffset);
    const cursorAbsRow = altActive ? curRow : scrollback.length + curRow;
    const sel = normalizedSelection();

    ctx.textBaseline = "top";
    for (let vr = 0; vr < rows; vr++) {
      const absRow = startIdx + vr;
      const row = all[absRow];
      if (!row) continue;
      const y = padY + vr * cellH;
      for (let c = 0; c < cols; c++) {
        const cell = row[c];
        if (!cell) continue;
        const x = padX + c * cellW;
        const isCur = cursorVisible && scrollOffset === 0 && absRow === cursorAbsRow && c === curCol;
        const isSel = cellInSelection(absRow, c, sel);

        let fg = cell.inv ? (cell.bg || DEFAULT_BG) : (cell.fg || DEFAULT_FG);
        let bg = cell.inv ? (cell.fg || DEFAULT_FG) : cell.bg;

        if (isCur && focused && blinkOn) {
          bg = CURSOR_BG;
          fg = CURSOR_FG;
        }
        if (bg) {
          ctx.fillStyle = bg;
          ctx.fillRect(x, y, Math.ceil(cellW), cellH);
        }
        if (isCur && (!focused || !blinkOn)) {
          ctx.strokeStyle = CURSOR_BG;
          ctx.lineWidth = 1.5;
          ctx.strokeRect(x + 0.75, y + 0.75, Math.max(1, cellW - 1.5), Math.max(1, cellH - 1.5));
        }
        if (isSel) {
          ctx.fillStyle = SELECT_BG;
          ctx.fillRect(x, y, Math.ceil(cellW), cellH);
        }

        if (cell.ch !== " ") {
          ctx.font = `${cell.bold ? "700 " : ""}${cell.italic ? "italic " : ""}${baseFont}`;
          ctx.globalAlpha = cell.dim ? 0.62 : 1;
          ctx.fillStyle = fg;
          ctx.fillText(cell.ch, x, y + 2);
          ctx.globalAlpha = 1;
        }
        if (cell.ul) {
          ctx.fillStyle = fg;
          ctx.fillRect(x, y + cellH - 2, Math.ceil(cellW), 1);
        }
      }
    }
  }

  function pointToCell(clientX, clientY) {
    const rect = canvas.getBoundingClientRect();
    const c = Math.max(0, Math.min(cols - 1, Math.floor((clientX - rect.left - padX) / cellW)));
    const vr = Math.max(0, Math.min(rows - 1, Math.floor((clientY - rect.top - padY) / cellH)));
    const all = combinedLines();
    const start = Math.max(0, all.length - rows - scrollOffset);
    return { absRow: start + vr, col: c };
  }

  function onWheel(e) {
    if (altActive) return;
    e.preventDefault();
    const step = Math.sign(e.deltaY) * 3;
    scrollOffset = Math.max(0, Math.min(scrollback.length, scrollOffset - step));
    scheduleDraw();
  }

  function onPointerDown(e) {
    if (e.button !== 0) return;
    e.preventDefault();
    const p = pointToCell(e.clientX, e.clientY);
    selection = { sr: p.absRow, sc: p.col, er: p.absRow, ec: p.col, singleCell: false };
    dragging = true;
    scheduleDraw();
  }

  function onDblClick(e) {
    if (e.button !== 0) return;
    e.preventDefault();
    const p = pointToCell(e.clientX, e.clientY);
    const row = combinedLines()[p.absRow];
    let c0 = p.col;
    let c1 = p.col;
    if (row?.[p.col] && !/\s/.test(row[p.col].ch || " ")) {
      while (c0 > 0 && row[c0 - 1] && !/\s/.test(row[c0 - 1].ch || " ")) c0--;
      while (c1 < cols - 1 && row[c1 + 1] && !/\s/.test(row[c1 + 1].ch || " ")) c1++;
    }
    selection = { sr: p.absRow, sc: c0, er: p.absRow, ec: c1, singleCell: true };
    dragging = false;
    scheduleDraw();
  }

  function onCanvasClick(e) {
    if (e.button !== 0 || e.detail < 3) return;
    e.preventDefault();
    const p = pointToCell(e.clientX, e.clientY);
    selection = { sr: p.absRow, sc: 0, er: p.absRow, ec: cols - 1, singleCell: true };
    dragging = false;
    scheduleDraw();
  }

  function onPointerMove(e) {
    if (!dragging || !selection) return;
    const p = pointToCell(e.clientX, e.clientY);
    selection = { ...selection, er: p.absRow, ec: p.col };
    scheduleDraw();
  }

  function onPointerUp() {
    dragging = false;
  }

  let touchY = null;
  function onTouchStart(e) {
    if (e.touches.length === 1) touchY = e.touches[0].clientY;
  }
  function onTouchMove(e) {
    if (altActive || touchY === null || e.touches.length !== 1) return;
    const dy = e.touches[0].clientY - touchY;
    const rowsDelta = Math.trunc(dy / cellH);
    if (rowsDelta !== 0) {
      touchY += rowsDelta * cellH;
      scrollOffset = Math.max(0, Math.min(scrollback.length, scrollOffset + rowsDelta));
      scheduleDraw();
    }
  }
  function onTouchEnd() {
    touchY = null;
  }

  canvas.addEventListener("wheel", onWheel, { passive: false });
  canvas.addEventListener("pointerdown", onPointerDown);
  canvas.addEventListener("dblclick", onDblClick);
  canvas.addEventListener("click", onCanvasClick);
  addEventListener("pointermove", onPointerMove);
  addEventListener("pointerup", onPointerUp);
  addEventListener("pointercancel", onPointerUp);
  canvas.addEventListener("touchstart", onTouchStart, { passive: true });
  canvas.addEventListener("touchmove", onTouchMove, { passive: true });
  canvas.addEventListener("touchend", onTouchEnd, { passive: true });

  function measureAndFit(notify) {
    const rect = canvas.getBoundingClientRect();
    if (rect.width < 40 || rect.height < 40) return;
    const nextCols = Math.floor((rect.width - padX * 2) / cellW);
    const nextRows = Math.floor((rect.height - padY * 2) / cellH);
    setDimensions(nextCols, nextRows, notify);
    scheduleDraw();
  }

  const ro = new ResizeObserver(() => {
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => measureAndFit(true), 90);
  });
  ro.observe(canvas);
  measureAndFit(false);

  const blinkTimer = setInterval(() => {
    if (!focused) return;
    blinkOn = !blinkOn;
    scheduleDraw();
  }, 600);

  return {
    write: writeBytes,
    clear() {
      scrollback = [];
      lines = Array.from({ length: rows }, () => blankRow(cols));
      curRow = 0;
      curCol = 0;
      scrollOffset = 0;
      pendingWrap = false;
      selection = null;
      scheduleDraw();
    },
    reset: resetAll,
    getSize: () => ({ cols, rows }),
    fit: () => measureAndFit(true),
    isAppCursor: () => appCursor,
    hasSelection: () => normalizedSelection() !== null,
    clearSelection() {
      if (!selection) return;
      selection = null;
      scheduleDraw();
    },
    setFocused(v) {
      focused = Boolean(v);
      blinkOn = true;
      scheduleDraw();
    },
    getText() {
      const all = combinedLines();
      const sel = normalizedSelection();
      if (sel) {
        const out = [];
        for (let r = sel.r0; r <= sel.r1; r++) {
          const row = all[r];
          if (!row) continue;
          const from = r === sel.r0 ? sel.c0 : 0;
          const to = r === sel.r1 ? sel.c1 : cols - 1;
          out.push(row.slice(from, to + 1).map((c) => c.ch).join("").replace(/\s+$/, ""));
        }
        return out.join("\n").replace(/\n+$/, "");
      }
      const start = Math.max(0, all.length - rows - scrollOffset);
      return all.slice(start, start + rows)
        .map((row) => row.map((c) => c.ch).join("").replace(/\s+$/, ""))
        .join("\n")
        .replace(/\n+$/, "");
    },
    destroy() {
      clearTimeout(resizeTimer);
      clearInterval(blinkTimer);
      ro.disconnect();
      canvas.removeEventListener("wheel", onWheel);
      canvas.removeEventListener("pointerdown", onPointerDown);
      canvas.removeEventListener("dblclick", onDblClick);
      canvas.removeEventListener("click", onCanvasClick);
      removeEventListener("pointermove", onPointerMove);
      removeEventListener("pointerup", onPointerUp);
      removeEventListener("pointercancel", onPointerUp);
      canvas.removeEventListener("touchstart", onTouchStart);
      canvas.removeEventListener("touchmove", onTouchMove);
      canvas.removeEventListener("touchend", onTouchEnd);
    },
  };
}
