// Capture the teacher console at a fixed size, for the README gallery.
//
// Why this exists: the console page is drawn by a browser engine, and the
// documentation needs a full-size, crisp PNG of each view. A headless browser
// started with `--screenshot` is unreliable on a machine that already runs Edge
// (the flag is handed to the running instance and no file appears), so this
// script drives the browser over the DevTools protocol instead: set the
// viewport, open `/?view=<name>`, wait for the live state to arrive over SSE,
// then capture.
//
// Usage (Edge must already be listening on the debugging port):
//   node tools/screenshot.mjs <url> <out.png> [width] [height] [waitMs]
//
// Start the browser with:
//   msedge --headless=new --remote-debugging-port=9222 --user-data-dir=<tmp>

import { writeFile } from 'node:fs/promises';

const [, , url, out, width = '1800', height = '1240', waitMs = '2600'] = process.argv;
if (!url || !out) {
  console.error('usage: node tools/screenshot.mjs <url> <out.png> [width] [height] [waitMs]');
  process.exit(2);
}
const endpoint = process.env.CDP_ENDPOINT || 'http://127.0.0.1:9222';

const list = await (await fetch(`${endpoint}/json/list`)).json();
const page = list.find((target) => target.type === 'page');
if (!page) {
  console.error('no page target on the debugging port');
  process.exit(3);
}

const socket = new WebSocket(page.webSocketDebuggerUrl);
let sequence = 1;
const pending = new Map();

socket.addEventListener('message', (event) => {
  const message = JSON.parse(event.data);
  const resolve = pending.get(message.id);
  if (resolve) {
    pending.delete(message.id);
    resolve(message);
  }
});

function send(method, params = {}) {
  return new Promise((resolve, reject) => {
    const id = sequence++;
    pending.set(id, (message) => {
      if (message.error) reject(new Error(`${method}: ${message.error.message}`));
      else resolve(message.result);
    });
    socket.send(JSON.stringify({ id, method, params }));
  });
}

await new Promise((resolve) => socket.addEventListener('open', resolve, { once: true }));

await send('Page.enable');
await send('Emulation.setDeviceMetricsOverride', {
  width: Number(width),
  height: Number(height),
  deviceScaleFactor: 1,
  mobile: false,
});
// A fresh profile has no saved theme, so the page opens its light sheet.
await send('Page.navigate', { url });
await new Promise((resolve) => setTimeout(resolve, Number(waitMs)));

const shot = await send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: false });
await writeFile(out, Buffer.from(shot.data, 'base64'));
socket.close();
console.log(`${out} ${width}x${height}`);
