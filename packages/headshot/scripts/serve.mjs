// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// Serves the package folder for the demo.
//
//     node scripts/serve.mjs [port]

import { createReadStream, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { dirname, extname, join, normalize, sep } from 'node:path';
import { pipeline } from 'node:stream';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const port = Number(process.argv[2] ?? 8090);
const types = { '.html': 'text/html', '.css': 'text/css', '.js': 'text/javascript', '.mjs': 'text/javascript', '.wasm': 'application/wasm', '.onnx': 'application/octet-stream', '.json': 'application/json', '.md': 'text/plain; charset=utf-8', '.webp': 'image/webp', '.glb': 'model/gltf-binary' };

createServer((req, res) => {
  let url, pathname;
  try {
    url = new URL(req.url, 'http://x');
    pathname = decodeURIComponent(url.pathname);
  } catch {
    // (A URL or %-escape that does not parse: thrown here, it would end the server.)
    return res.writeHead(400).end();
  }
  const path = normalize(join(root, pathname));
  if (!path.startsWith(root + sep)) return res.writeHead(403).end();
  let file;
  try {
    const folder = statSync(path, { throwIfNoEntry: false })?.isDirectory();
    // (A folder's page loads its files relative to it, so /demo is sent on to /demo/: served as it is, ./app.js
    // was asked for at /app.js. The way on is relative, from ./ so that a colon in the name is no scheme, and
    // still %-escaped, so it can neither leave this server nor put a line break in the header.)
    if (folder && !url.pathname.endsWith('/')) return res.writeHead(301, { location: `./${url.pathname.split('/').pop()}/${url.search}` }).end();
    file = folder ? join(path, 'index.html') : path;
    if (!statSync(file, { throwIfNoEntry: false })?.isFile()) return res.writeHead(404).end();
  } catch (e) {
    // (A path the system will not look up, with a NUL in it or a name too long, or a file taken for a folder:
    // thrown here, it would end the server.)
    if (e.code === 'ENOTDIR') return res.writeHead(404).end();
    if (e.code === 'ERR_INVALID_ARG_VALUE' || e.code === 'ENAMETOOLONG') return res.writeHead(400).end();
    throw e;
  }
  // (no-cache: without it Safari keeps a module for hours on its file date alone, and runs an old build after a rebuild.)
  res.writeHead(200, { 'content-type': (file.endsWith(`${sep}LICENSE`) ? 'text/plain; charset=utf-8' : types[extname(file)]) ?? 'application/octet-stream', 'cache-control': 'no-cache' });
  // (pipeline closes the file when the client goes away part way, and ends the response if the read fails.)
  pipeline(createReadStream(file), res, (e) => {
    if (e && e.code !== 'ERR_STREAM_PREMATURE_CLOSE') console.error(`demo: ${file}: ${e.message}`);
  });
}).listen(port, '0.0.0.0', () => console.log(`demo at http://localhost:${port}/demo/`));
