import { writeFileSync } from 'node:fs';
import { deflateSync } from 'node:zlib';

// EvolGit's default --accent in design/evolgit-desktop/01-workbench.html.
const accent = Buffer.from([0x89, 0xad, 0xd0, 0xff]);

function pngChunk(type, data) {
  const name = Buffer.from(type, 'ascii');
  let crc = 0xffffffff;
  for (const byte of Buffer.concat([name, data])) {
    crc ^= byte;
    for (let bit = 0; bit < 8; bit++) {
      crc = (crc >>> 1) ^ ((crc & 1) ? 0xedb88320 : 0);
    }
  }
  const header = Buffer.alloc(8);
  header.writeUInt32BE(data.length, 0);
  name.copy(header, 4);
  const checksum = Buffer.alloc(4);
  checksum.writeUInt32BE((~crc) >>> 0);
  return Buffer.concat([header, data, checksum]);
}

function squarePng(size) {
  const header = Buffer.alloc(13);
  header.writeUInt32BE(size, 0);
  header.writeUInt32BE(size, 4);
  header[8] = 8; // Eight bits per channel.
  header[9] = 6; // RGBA.
  const row = Buffer.alloc(1 + size * 4);
  row.fill(accent, 1); // The leading zero selects no PNG filter.
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    pngChunk('IHDR', header),
    pngChunk('IDAT', deflateSync(Buffer.concat(Array(size).fill(row)))),
    pngChunk('IEND', Buffer.alloc(0)),
  ]);
}

const small = squarePng(32);
const icoHeader = Buffer.alloc(22);
icoHeader.writeUInt16LE(1, 2); // ICO format.
icoHeader.writeUInt16LE(1, 4); // One image.
icoHeader[6] = icoHeader[7] = 32;
icoHeader.writeUInt16LE(1, 10); // One color plane.
icoHeader.writeUInt16LE(32, 12); // Bits per pixel.
icoHeader.writeUInt32LE(small.length, 14);
icoHeader.writeUInt32LE(icoHeader.length, 18);

writeFileSync(new URL('32x32.png', import.meta.url), small);
writeFileSync(new URL('icon.png', import.meta.url), squarePng(512));
writeFileSync(new URL('icon.ico', import.meta.url), Buffer.concat([icoHeader, small]));
