// Screenshot a page the way Edge/WebView2 draws it, and fail when the page
// logged an error. It drives the browser over the DevTools protocol, so it
// works with the headless browser started by tools/ui-shot.sh.
//
// node tools/screenshot.mjs --port 9222 --url <url> --out <png> [--eval <js>] [--wait 400]

import { writeFile } from 'node:fs/promises';

function argument(name, fallback) {
  const at = process.argv.indexOf(`--${name}`);
  return at === -1 ? fallback : process.argv[at + 1];
}

const port = Number(argument('port', '9222'));
const url = argument('url', '');
const out = argument('out', '.tmp/ui.png');
const out2 = argument('out2', '');
const evaluate = argument('eval', '');
const wait = Number(argument('wait', '500'));
const width = Number(argument('width', '1440'));
const height = Number(argument('height', '900'));
const scheme = argument('scheme', 'light');

if (!out) {
  console.error('usage: node tools/screenshot.mjs --port 9222 [--url <url>] --out <png> [--eval <js>]');
  process.exit(2);
}

const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const target = targets.find((item) => item.type === 'page');
if (!target) {
  console.error('no page target; is the browser running?');
  process.exit(2);
}

const socket = new WebSocket(target.webSocketDebuggerUrl);
const pending = new Map();
const errors = [];
let nextId = 1;

function send(method, params = {}) {
  const id = nextId++;
  socket.send(JSON.stringify({ id, method, params }));
  return new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
}

socket.addEventListener('message', (event) => {
  const message = JSON.parse(event.data);
  if (message.id && pending.has(message.id)) {
    const { resolve, reject } = pending.get(message.id);
    pending.delete(message.id);
    if (message.error) {
      reject(new Error(`${message.error.message}`));
    } else {
      resolve(message.result);
    }
    return;
  }
  if (message.method === 'Runtime.exceptionThrown') {
    errors.push(`exception: ${message.params.exceptionDetails?.exception?.description ?? 'unknown'}`);
  }
  if (message.method === 'Runtime.consoleAPICalled' && message.params.type === 'error') {
    errors.push(`console: ${message.params.args.map((arg) => arg.value ?? arg.description).join(' ')}`);
  }
  if (message.method === 'Log.entryAdded' && message.params.entry.level === 'error') {
    errors.push(`log: ${message.params.entry.text}`);
  }
});

await new Promise((resolve, reject) => {
  socket.addEventListener('open', resolve, { once: true });
  socket.addEventListener('error', () => reject(new Error('could not connect to the browser')), {
    once: true,
  });
});

const loaded = new Promise((resolve) => {
  const done = (event) => {
    if (JSON.parse(event.data).method === 'Page.loadEventFired') {
      socket.removeEventListener('message', done);
      resolve();
    }
  };
  socket.addEventListener('message', done);
  setTimeout(resolve, 15000);
});

await send('Page.enable');
await send('Runtime.enable');
await send('Log.enable');
await send('Emulation.setDeviceMetricsOverride', {
  width,
  height,
  deviceScaleFactor: 1,
  mobile: false,
});
await send('Emulation.setEmulatedMedia', {
  features: [{ name: 'prefers-color-scheme', value: scheme }],
});
if (url) {
  await send('Page.navigate', { url });
  await loaded;
}

async function capture(path) {
  const shot = await send('Page.captureScreenshot', { format: 'png', fromSurface: true });
  await writeFile(path, Buffer.from(shot.data, 'base64'));
  console.log(`wrote ${path}`);
}

await new Promise((resolve) => setTimeout(resolve, wait));
await capture(out);

if (evaluate) {
  const result = await send('Runtime.evaluate', { expression: evaluate, awaitPromise: true, returnByValue: true });
  if (result.exceptionDetails) {
    console.error(`eval failed: ${result.exceptionDetails.exception?.description ?? result.exceptionDetails.text}`);
    socket.close();
    process.exit(1);
  }
  if (result.result && result.result.value !== undefined) {
    console.log(`eval: ${JSON.stringify(result.result.value)}`);
  }
  await new Promise((resolve) => setTimeout(resolve, wait));
  await capture(out2 || out);
}


const title = await send('Runtime.evaluate', { expression: 'document.title', returnByValue: true });
console.log(`title: ${title.result.value}`);
if (errors.length > 0) {
  console.error(`page errors (${errors.length}):`);
  for (const error of errors) {
    console.error(`  ${error}`);
  }
  socket.close();
  process.exit(1);
}
console.log('page errors: 0');
socket.close();
