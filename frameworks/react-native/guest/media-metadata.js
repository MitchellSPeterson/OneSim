'use strict';

// Read ISO Base Media / QuickTime movie and track headers without decoding video frames.
// Box sizes include the header, with a 64-bit extended size and zero meaning "through the end".
module.exports = function movieMetadata(bytes) {
  const data = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  function* boxes(start, end) {
    for (let pos = start; pos + 8 <= end;) {
      const type = bytes.toString('latin1', pos + 4, pos + 8);
      let length = data.getUint32(pos);
      let header = 8;
      if (length === 1) {
        if (pos + 16 > end) return;
        length = Number(data.getBigUint64(pos + 8));
        header = 16;
      } else if (length === 0) length = end - pos;
      if (length < header || length > end - pos) return;
      yield { type, start: pos + header, end: pos + length };
      pos += length;
    }
  }
  const info = {};
  for (const movie of boxes(0, bytes.length)) {
    if (movie.type !== 'moov') continue;
    for (const part of boxes(movie.start, movie.end)) {
      if (part.type === 'mvhd' && part.end - part.start >= 20) {
        const long = data.getUint8(part.start) === 1;
        if (long && part.end - part.start < 32) continue;
        const offset = part.start + (long ? 20 : 12);
        const scale = data.getUint32(offset);
        const duration = long ? Number(data.getBigUint64(offset + 4)) : data.getUint32(offset + 4);
        if (scale) info.duration = duration / scale;
      }
      if (part.type !== 'trak') continue;
      for (const track of boxes(part.start, part.end)) {
        if (track.type !== 'tkhd' || track.start === track.end) continue;
        const matrix = track.start + (data.getUint8(track.start) === 1 ? 52 : 40);
        if (matrix + 44 > track.end) continue;
        const w = data.getUint32(matrix + 36) / 65536;
        const h = data.getUint32(matrix + 40) / 65536;
        if (!w || !h || info.width) continue; // skip sound tracks
        const a = data.getInt32(matrix) / 65536, b = data.getInt32(matrix + 4) / 65536;
        const c = data.getInt32(matrix + 12) / 65536, d = data.getInt32(matrix + 16) / 65536;
        info.width = Math.round(Math.abs(a * w) + Math.abs(c * h));
        info.height = Math.round(Math.abs(b * w) + Math.abs(d * h));
      }
    }
  }
  return info;
};
