// A small PNG reader (greyscale or palette at 1, 2, 4 or 8 bits; RGB or RGBA at
// 8 bits; not interlaced), enough for the test suites' reference screenshots.
// Uses node:zlib.
import { inflateSync } from 'node:zlib';

export function readPng(buf) {
  if (buf.readUInt32BE(0) !== 0x89504e47) throw new Error('not a PNG');
  let pos = 8;
  let w = 0, h = 0, depth = 0, type = 0, interlace = 0;
  let palette = null;
  const idat = [];
  while (pos < buf.length) {
    const len = buf.readUInt32BE(pos);
    const kind = buf.toString('latin1', pos + 4, pos + 8);
    const data = buf.subarray(pos + 8, pos + 8 + len);
    if (kind === 'IHDR') {
      w = data.readUInt32BE(0);
      h = data.readUInt32BE(4);
      depth = data[8];
      type = data[9];
      interlace = data[12];
    } else if (kind === 'PLTE') palette = data;
    else if (kind === 'IDAT') idat.push(data);
    else if (kind === 'IEND') break;
    pos += 12 + len;
  }
  const channels = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 }[type];
  const packed = depth < 8 && (type === 0 || type === 3);
  if ((depth !== 8 && !packed) || interlace) throw new Error(`unsupported PNG (type ${type}, depth ${depth}, interlace ${interlace})`);
  const raw = inflateSync(Buffer.concat(idat));
  // Bytes per row, and the filter's byte step (1 for packed pixels).
  const stride = packed ? Math.ceil((w * depth) / 8) : w * channels;
  const bpp = packed ? 1 : channels;
  const px = Buffer.alloc(h * stride);
  for (let y = 0; y < h; y++) {
    const f = raw[y * (stride + 1)];
    for (let x = 0; x < stride; x++) {
      const cur = raw[y * (stride + 1) + 1 + x];
      const a = x >= bpp ? px[y * stride + x - bpp] : 0;
      const b = y > 0 ? px[(y - 1) * stride + x] : 0;
      const c = x >= bpp && y > 0 ? px[(y - 1) * stride + x - bpp] : 0;
      let v;
      if (f === 0) v = cur;
      else if (f === 1) v = cur + a;
      else if (f === 2) v = cur + b;
      else if (f === 3) v = cur + ((a + b) >> 1);
      else {
        const p = a + b - c;
        const pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
        v = cur + (pa <= pb && pa <= pc ? a : pb <= pc ? b : c);
      }
      px[y * stride + x] = v & 0xff;
    }
  }
  /** Brightness 0–255 of pixel (x, y). */
  const sample = (x, y) => {
    if (!packed) return px[y * stride + x * channels];
    const bit = x * depth;
    return (px[y * stride + (bit >> 3)] >> (8 - depth - (bit & 7))) & ((1 << depth) - 1);
  };
  const lum = (x, y) => {
    const i = y * stride + x * channels;
    let r, g, b;
    if (type === 3) {
      const p = sample(x, y);
      [r, g, b] = [palette[p * 3], palette[p * 3 + 1], palette[p * 3 + 2]];
    } else if (channels <= 2) r = g = b = packed ? (sample(x, y) * 255) / ((1 << depth) - 1) : px[i];
    else [r, g, b] = [px[i], px[i + 1], px[i + 2]];
    return 0.299 * r + 0.587 * g + 0.114 * b;
  };
  /** [r, g, b] of pixel (x, y). */
  const rgb = (x, y) => {
    const i = y * stride + x * channels;
    if (type === 3) {
      const p = sample(x, y);
      return [palette[p * 3], palette[p * 3 + 1], palette[p * 3 + 2]];
    }
    if (channels <= 2) {
      const v = packed ? (sample(x, y) * 255) / ((1 << depth) - 1) : px[i];
      return [v, v, v];
    }
    return [px[i], px[i + 1], px[i + 2]];
  };
  return { width: w, height: h, lum, rgb };
}

/** A screenshot of a 64×32 screen (any whole-number scale) as text, '#' lit. */
export function screenFromPng(buf) {
  const img = readPng(buf);
  const scale = img.width / 64;
  if (!Number.isInteger(scale) || img.height / 32 !== scale) throw new Error(`not a scaled 64×32 screen: ${img.width}×${img.height}`);
  const samples = [];
  for (let y = 0; y < 32; y++) for (let x = 0; x < 64; x++) samples.push(img.lum(Math.floor((x + 0.5) * scale), Math.floor((y + 0.5) * scale)));
  // Two colours: background and foreground. The background is the colour of most pixels.
  const lo = Math.min(...samples), hi = Math.max(...samples);
  const mid = (lo + hi) / 2;
  const dark = samples.filter((v) => v < mid).length;
  const bgIsDark = dark >= samples.length / 2;
  let out = '';
  samples.forEach((v, i) => {
    out += (bgIsDark ? v >= mid : v < mid) ? '#' : '.';
    if (i % 64 === 63) out += '\n';
  });
  return out;
}
